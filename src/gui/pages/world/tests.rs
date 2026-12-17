//! The World page's screenshots and interaction tests. Captures pair with the references by
//! name (`<scenario>__<step>__<w>x<h>`), in `artifacts/screenshots/gpui/`.
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use crate::fixtures::Seed;
use crate::gui::harness::{Query, Shell};
use crate::gui::theme::TypeFace;
use crate::{Page, world::page::View};
use gpui::{px, size};
use uuid::Uuid;

/// A World entry of `kind` at `path`, as the scenarios write one.
fn entry(shell: &mut Shell, path: &str, name: &str, kind: &str, fields: &str) -> Uuid {
    let id = splat::character::stable_id(path);
    let file = shell.campaign().path.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        file,
        splat::content::formats::fixture(
            "World.md",
            &format!(
                "splat_id: {id}\nsplat_kind: world\nsplat_name: {name}\nsplat_world:\n  type: {kind}\n{fields}"
            ),
            &format!("\n# {name}\n\nA note for tonight.\n"),
        )
        .unwrap(),
    )
    .unwrap();
    id
}

/// A World note in the flat form (`splat_type` and the other values at the top level).
fn flat_entry(shell: &mut Shell, path: &str, name: &str, fields: &str, body: &str) -> Uuid {
    let id = splat::character::stable_id(path);
    let file = shell.campaign().path.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        file,
        format!(
            "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: world\nsplat_name: {name}\n{fields}\n---\n\n# {name}\n\n{body}"
        ),
    )
    .unwrap();
    id
}

/// Open Lookup and search for `name`: it shows that note. The words go in as one input: Lookup
/// opened again on the same words keeps its result list.
fn look_up(shell: &mut Shell, name: &str) {
    shell.click("Lookup");
    shell.insert_text(name);
    let query = shell.read_app(|app| (app.lookup.open, app.lookup.query().to_owned()));
    assert_eq!(
        shell.lookup_entry_name().as_deref(),
        Some(name),
        "Lookup shows {name}: {query:?} {:?}",
        crate::gui::kit::probe::names()
    );
}

/// The id of the note named `name`.
fn note_id(shell: &mut Shell, name: &str) -> Uuid {
    shell.read_app(|app| {
        app.lookup
            .index()
            .and_then(|index| {
                index
                    .items
                    .iter()
                    .find(|item| item.entry.name == name)
                    .map(|item| item.entry.id)
            })
            .unwrap_or_else(|| panic!("the note {name}"))
    })
}

/// The World page, with its notes loaded.
fn world(name: &str, window: gpui::Size<gpui::Pixels>) -> Shell {
    world_over(name, Seed::World, window)
}

/// The World page over the fixture `seed`, with its notes loaded.
fn world_over(name: &str, seed: Seed, window: gpui::Size<gpui::Pixels>) -> Shell {
    let mut shell = Shell::with_size(name, seed, window);
    shell.show_page(Page::World);
    shell.expect_index();
    shell
}

fn default_size() -> gpui::Size<gpui::Pixels> {
    size(px(1200.0), px(800.0))
}

fn small_size() -> gpui::Size<gpui::Pixels> {
    size(px(960.0), px(640.0))
}

/// A save of one note is followed in the index (#1168), and the page follows it too: the work
/// on the page's own thread, from the save through the frames drawn after it lands, is the
/// same at 20 notes and at 200. The World checks are made with the index on its own thread.
#[test]
fn a_saved_note_costs_the_page_the_same_at_any_size() {
    let mut work = Vec::new();
    for count in [20, 200] {
        let mut shell = world(&format!("world-save-cost-{count}"), default_size());
        let crates: Vec<Uuid> = (0..count)
            .map(|at| {
                flat_entry(
                    &mut shell,
                    &format!("Crates/Crate {at}.md"),
                    &format!("Crate {at}"),
                    "splat_type: cargo",
                    "Salt, stacked high.\n",
                )
            })
            .collect();
        let first = crates[0];
        shell.reload_index(Some(first));
        shell.update_app(move |app| app.world_page.press_note(first));
        let counts = || {
            (
                super::list::ROWS_MADE.with(std::cell::Cell::get),
                crate::lookup::RANKED.with(std::cell::Cell::get),
                crate::world::checks::PAGES_CHECKED.with(std::cell::Cell::get),
            )
        };
        let before = counts();
        shell.type_in("Change Status", "full");
        shell.press("ctrl-s");
        shell.wait_until("the save lands in the index", move |root| {
            root.app.lookup.index().is_some_and(|index| {
                index.position(first).is_some_and(|at| {
                    format!("{:?}", index.items[at].entry.fields).contains("full")
                })
            })
        });
        shell.update(|_, window, _| window.refresh());
        let after = counts();
        work.push((after.0 - before.0, after.1 - before.1, after.2 - before.2));
        if count == 200 {
            tab_leaves_the_long_list(&mut shell);
        }
    }
    assert_eq!(
        work[0], work[1],
        "the page's work after a save is the same at 20 notes and at 200: (rows made, notes \
         ranked for the groups, pages checked) {work:?}"
    );
}

/// The notes list is a key list (`kit::key_list`): the arrows walk its rows, and Tab leaves it.
/// Its column makes only the rows in view, and Tab does not move it on to the rows out of
/// view (`Keys::measured`), so Tab and Shift+Tab through its one stop and its fold
/// heading leave the list where it is. A control with the keyboard is whole in the window; the
/// list's own stop draws its active row, not a ring, so it shows as no control.
fn tab_leaves_the_long_list(shell: &mut Shell) {
    let first = crate::gui::kit::probe::unique_name(|name| name.starts_with("Crate 0 · "))
        .expect("Crate 0's row");
    let row = shell.bounds(&first).expect("the row");
    let height = shell.size().height;
    for key in ["tab", "shift-tab"] {
        let mut heading = false;
        for _ in 0..12 {
            shell.press(key);
            let Some((bounds, _)) = crate::gui::kit::probe::focused() else {
                continue;
            };
            assert!(
                bounds.top() >= px(0.0) && bounds.bottom() <= height,
                "the control with the keyboard is in the window: {bounds:?}"
            );
            // The group's fold heading stands just above the first row.
            heading |= bounds.bottom() <= row.top() + px(1.0)
                && bounds.top() >= row.top() - px(40.0)
                && bounds.left() < row.right();
        }
        assert!(heading, "{key} passed the list's heading");
        assert_eq!(
            shell.bounds(&first),
            Some(row),
            "{key} leaves the key list where it is"
        );
    }
}

/// The list, New's menu, an NPC's form and the note it makes (scenario `world`).
#[test]
fn world_list_and_new_npc() {
    let mut shell = world("world", small_size());
    shell.capture("world__01-world-list__960x640");
    for (choice, kind, name, folder) in [
        (
            "Organization…",
            "organization",
            "The watch",
            "Organizations",
        ),
        ("Event…", "event", "The parade", "Events"),
    ] {
        shell.click_through(&["New ▾", choice]);
        shell.type_text(name);
        shell.expect_unclipped(&format!("Create {kind}"));
        shell.press("enter");
        let path = shell.campaign().path.join(format!("{folder}/{name}.md"));
        let source = std::fs::read_to_string(&path).unwrap();
        let expected = format!("splat_type: {kind}");
        assert!(source.lines().any(|line| line == expected));
        shell.reload_index(None);
        let id = note_id(&mut shell, name);
        assert_eq!(shell.selected_world_note(), Some(id));
        let summary = "The queen opened the gates.";
        shell.insert_text(summary);
        shell.press("ctrl-s");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            source.replacen("\n## ", &format!("\n{summary}\n\n## "), 1),
            "typing starts the summary above the first section"
        );
        shell.reload_index(Some(id));
        shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            assert_eq!(index.items[index.position(id).unwrap()].summary(), summary);
        });
    }
    let mut shell = world("world", default_size());
    shell.capture("world__01-world-list__1200x800");
    shell.click("New ▾");
    shell.capture("world__02-world-new-menu__1200x800");
    shell.click("NPC…");
    assert_eq!(shell.read_app(|app| app.world_page.new_kind()), Some("npc"));
    // The form opens with the keyboard in Name, and Escape there cancels it.
    shell.press("escape");
    assert!(
        shell.read_app(|app| app.world_page.new_kind().is_none()),
        "Escape in Name cancels the New form"
    );
    shell.click_through(&["New ▾", "NPC…"]);
    shell.type_text("Watchkeeper");
    assert_eq!(
        shell.read_app(|app| app.world_page.new_fields().0.to_owned()),
        "Watchkeeper"
    );
    shell.capture("world__03-world-new-npc-form__1200x800");
    shell.press("escape");
    shell.type_in("Search the world", "Qorvax Wharf");
    shell.click("Create “Qorvax Wharf”…");
    assert!(shell.read_app(|app| app.world_page.new_fields().0 == "Qorvax Wharf"));
    shell.click("Discard new note");
    shell.replace_in("Search the world", "type:Qorvax");
    shell.expect_no_target("Create “type:Qorvax”…", "a type is not a name");
    shell.press("ctrl-a backspace");
    shell.settle();
    assert!(shell.read_app(|app| app.world_page.search().is_empty()));
    assert!(shell.read_app(|app| app.world_page.new_kind().is_none()));
    shell.click_through(&["New ▾", "NPC…"]);
    assert!(shell.read_app(|app| app.world_page.new_fields().0 == "Watchkeeper"));
    shell.click("Discard new note");
    assert!(shell.read_app(|app| app.world_page.new_kind().is_none()));
    shell.click(&undo_words(
        crate::design::outcome::Verb::Discard,
        "Watchkeeper",
    ));
    assert!(shell.read_app(|app| app.world_page.new_fields().0 == "Watchkeeper"));
    shell.click_starting("Setting · ");
    shell.expect_bounds("Edit in Obsidian", "a note opens over an unfinished form");
    shell.click_through(&["New ▾", "NPC…"]);
    assert!(shell.read_app(|app| app.world_page.new_fields().0 == "Watchkeeper"));
    let name = shell.expect_unclipped("Name");
    let cancel = shell.expect_unclipped("Discard new note");
    let create = shell.expect_unclipped("Create NPC");
    let path = shell
        .text_bounds(|line| line == "Will create NPCs/Watchkeeper.md")
        .expect("the new NPC names its file before Create");
    assert!(
        path.bottom() <= cancel.top(),
        "the destination comes before Discard and Create"
    );
    assert!(name.bottom() < cancel.top() && cancel.right() < create.left());
    assert_eq!(
        cancel.center().y,
        create.center().y,
        "Create shares the line with Discard"
    );
    let suggestions = |shell: &mut Shell| {
        shell.read_app(|app| {
            app.world_page
                .checks()
                .map(crate::world::checks::Checks::problems)
        })
    };
    let before = suggestions(&mut shell);
    shell.click("Create NPC");
    let file = shell.campaign().path.join("NPCs/Watchkeeper.md");
    assert!(file.exists(), "Create NPC writes {file:?}");
    shell.reload_index(None);
    assert!(shell.read_app(|app| app.world_page.new_kind().is_none()));
    assert!(shell.read_app(|app| app.world_page.selected().is_some()));
    shell.capture("world__04-world-new-note-created__1200x800");
    assert_eq!(
        shell.expect_unclipped("Watchkeeper · alive").size.height,
        crate::gui::theme::Density::Read.row(),
        "a short status shares the name’s line"
    );
    assert!(
        shell.update(|root, window, cx| root.pages.world.jump.writing(window, cx).is_some()),
        "A new NPC opens with the caret in the body"
    );
    let undo = undo_words(crate::design::outcome::Verb::Create, "Watchkeeper");
    shell.expect_unclipped(&undo);
    // A note just made, with nothing written in it, waits to be written: no suggestion.
    assert_eq!(
        suggestions(&mut shell),
        before,
        "a new note raises no suggestion"
    );
    // A Status typed and not saved: the note's row and its title have the unsaved mark, also
    // while another note is open; Save status clears both.
    let watchkeeper = shell.selected_world_note().unwrap();
    let marked = |shell: &mut Shell| {
        let row =
            shell.expect_unclipped(&format!("id:world-note-{}", watchkeeper.as_u128() as u64));
        crate::gui::kit::probe::find_all("Unsaved")
            .iter()
            .any(|mark| row.contains(&mark.center()))
    };
    let title = |shell: &mut Shell| shell.bounds("id:world-title-unsaved").is_some();
    assert!(
        !marked(&mut shell) && !title(&mut shell),
        "a saved note has no mark"
    );
    let status = shell.expect_unclipped("Change Status");
    shell.click_at(status.center());
    assert!(
        shell.read_app(|app| app
            .world_page
            .reader
            .field_words(crate::world::InlineField::Status)
            == Some("alive")),
        "Clicking {status:?} should open Status. New bounds {:?}, targets {:?}",
        shell.bounds("Change Status"),
        crate::gui::kit::probe::names()
    );
    shell.type_text("missing");
    assert!(shell.read_app(|app| {
        app.world_page
            .reader
            .field_words(crate::world::InlineField::Status)
            == Some("missing")
    }));
    assert!(marked(&mut shell), "the row has the mark");
    assert!(title(&mut shell), "the title has the mark");
    shell.click_starting("Setting · ");
    assert!(
        marked(&mut shell),
        "the kept Status words keep the row's mark"
    );
    assert!(!title(&mut shell), "another note's title has none");
    shell.click_starting("Watchkeeper · ");
    assert!(title(&mut shell), "the title has the mark again");
    shell.click(&undo);
    assert!(file.exists() && title(&mut shell));
    assert!(shell.has_text(|text| text.contains("unsaved changes")));
    shell.click("Save status");
    shell.reload_index(None);
    assert!(!marked(&mut shell), "Save clears the row's mark");
    assert!(!title(&mut shell), "and the title's");
    shell.expect_no_target(&undo, "Save ended the creation result");
    for (window, label) in [
        (size(px(960.0), px(1080.0)), "960x1080"),
        (size(px(1920.0), px(1080.0)), "1920x1080"),
    ] {
        list_tools(world("world-list", window), label);
        let mut shell = world_over("world-first", Seed::Campaign, window);
        shell.expect_bounds(
            "id:world-empty-new-0",
            "the first action is beside the help",
        );
        shell.expect_no_target("id:world-new-0", "the header has no duplicate New menu");
        shell.click("New ▾");
        for choice in [
            "Note…",
            "NPC…",
            "Location…",
            "Organization…",
            "Event…",
            "Storyline…",
            "Generate NPC",
        ] {
            shell.expect_unclipped(choice);
        }
        shell.click("Note…");
        assert!(shell.has_text(|words| words.contains("New") && words.contains("Storyline")));
        assert!(shell.shows_text("No world notes yet."));
        shell.capture(&format!("world-first__01-note-type__{label}"));
        shell.type_text("The guild");
        shell.type_in("Type (optional)", "quest");
        let mut shell = shell.reopen("world-first");
        shell.show_page(Page::World);
        shell.expect_index();
        shell.click("Type (optional)");
        shell.press("escape");
        assert!(shell.read_app(|app| app.world_page.new_kind().is_none()));
        shell.click_through(&["New ▾", "Note…"]);
        assert!(shell.read_app(|app| app.world_page.new_fields() == ("The guild", "quest")));
        shell.click("Create note");
        shell.reload_index(None);
        let custom = note_id(&mut shell, "The guild");
        shell.expect_bounds(
            "id:world-new-0",
            "the header takes over after the first save",
        );
        shell.type_in("Search the world", "absent");
        assert!(shell.shows_text("No notes match. Try fewer words."));
        shell.expect_unclipped("Create “absent”…");
        shell.press("ctrl-n");
        assert!(shell.read_app(|app| app.world_page.new_fields() == ("absent", "")));
        shell.click("Discard new note");
        shell.replace_in("Search the world", "guild");
        shell.click_through(&["New ▾", "Storyline…"]);
        shell.type_text("The crossing");
        shell.click("Create storyline");
        shell.reload_index(None);
        let story = note_id(&mut shell, "The crossing");
        assert_eq!(shell.selected_world_note(), Some(story));
        shell.expect_bounds("Show in list", "the new story is outside the search");
        shell.capture(&format!("world-first__02-outside-search__{label}"));
        shell.click("Show in list");
        assert!(row_shown(&mut shell, "The crossing"));
        shell.press("alt-left");
        shell.settle();
        assert_eq!(shell.selected_world_note(), Some(story));
        assert!(shell.read_app(|app| app.world_page.search() == "guild"));
        shell.click("Storylines");
        shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            assert!(!crate::world::stories::is_story(
                &index.items[index.position(custom).unwrap()]
            ));
            assert!(crate::world::stories::is_story(
                &index.items[index.position(story).unwrap()]
            ));
        });
        assert!(!row_shown(&mut shell, "The guild"));
        assert!(row_shown(&mut shell, "The crossing"));
        // Undo in Lookup belongs to the first note. The second note and its
        // unsaved Log in World both stay, even across the index refresh.
        let campaign = shell.campaign();
        shell.update_app(|app| {
            app.world_page
                .reader
                .open_log(campaign.id, story, "The crossing", "Keep my line")
        });
        look_up(&mut shell, "The guild");
        let undo = undo_words(crate::design::outcome::Verb::Create, "The guild");
        shell.expect_unclipped(&undo);
        shell.capture(&format!("world-first__03-lookup-undo__{label}"));

        // A group inside an encounter and its separate loot list can both
        // have links that are absent from the encounter's notes on disk.
        use splat_encounters_ui::encounters::model::GroupAt;
        let file = shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            campaign
                .path
                .join(&index.items[index.position(custom).unwrap()].entry.path)
        });
        shell.update_app(|app| {
            app.encounters.new_encounter();
            app.encounters.new_owned_group();
            app.encounters.edit_group_at(GroupAt::Owned(0), |group| {
                group.notes("Wait for [[The guild]]")
            });
        });
        shell.click(&undo);
        shell.settle();
        assert!(
            file.exists(),
            "the owned group's link still needs this note"
        );
        shell.update_app(|app| {
            app.encounters
                .edit_group_at(GroupAt::Owned(0), |group| group.notes("Wait here"));
            app.encounters
                .edit_draft(|draft| draft.loot(vec!["A token of [[The guild]]".into()]));
        });
        shell.click(&undo);
        shell.settle();
        assert!(file.exists(), "the loot link still needs this note");
        shell.update_app(|app| app.encounters.edit_draft(|draft| draft.loot(Vec::new())));
        shell.click(&undo);
        shell.settle();
        shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            assert!(index.position(custom).is_none());
            assert!(index.position(story).is_some());
            assert!(app.world_page.reader.unsaved(story));
            assert_eq!(app.world_page.selected(), Some(story));
        });
        shell.click("Close Lookup");
        shell.click_through(&["New ▾", "Note…"]);
        shell.replace_in("Name", "The red sails");
        shell.choose_menu("Choose note type", "Storyline");
        shell.click("Create note");
        shell.reload_index(None);
        let named = note_id(&mut shell, "The red sails");
        assert!(
            shell.read_app(|app| {
                let index = app.lookup.index().unwrap();
                crate::world::stories::is_story(&index.items[index.position(named).unwrap()])
            }),
            "Type keeps the name for a storyline"
        );
        let faction = flat_entry(
            &mut shell,
            "Ferry.md",
            "Ferry",
            "splat_type: faction\nsplat_part_of: ['[[The red sails]]']\ntags: [river]\naliases: [Ferrymen]\nsplat_visibility: Known to party\nsplat_image: '![[Ferry.png]]'\nsplat_relationships: ['Owes [[The red sails]]']",
            "At the dock.",
        );
        shell.reload_index(Some(faction));
        shell.update_and_notify(|root| root.app.world_page.press_note(faction));
        for lookup in [false, true] {
            if lookup {
                shell.update_and_notify(|root| root.app.lookup.open_id(faction));
            }
            shell.expect_bounds(
                "Edit text fields",
                "the last optional value leaves batch editing available",
            );
            shell.capture(&format!("world-first__filled-{lookup}__{label}"));
            shell.click("Edit text fields");
            let aliases = if lookup {
                Query::under("lookup-panel", "Save aliases")
            } else {
                "Save aliases".into()
            };
            shell.expect_bounds(aliases, "batch editing opens the common fields");
        }
    }
}

/// Folding a location above the open note changes the note's row number. The
/// list stays at the fold button until the user moves the keyboard row.
#[test]
fn world_location_folds_keep_the_list_in_place() {
    let mut shell = Shell::with_size("world-location-folds", Seed::Campaign, default_size());
    for i in 0..20 {
        let town = format!("Town {i:02}");
        entry(
            &mut shell,
            &format!("Places/{town}.md"),
            &town,
            "location",
            "",
        );
        let keeper = format!("Keeper {i:02}");
        entry(
            &mut shell,
            &format!("NPCs/{keeper}.md"),
            &keeper,
            "npc",
            &format!("  in: '[[{town}]]'\n"),
        );
    }
    shell.show_page(Page::World);
    shell.reload_index(None);
    let at = shell.expect_unclipped("Collapse Town 02").center();
    let scroll = |shell: &mut Shell, delta| {
        for _ in 0..6 {
            shell.scroll(
                at,
                gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(delta))),
                gpui::Modifiers::default(),
            );
        }
    };
    scroll(&mut shell, -420.);
    shell.click_starting("Town 17 ·");
    let selected = note_id(&mut shell, "Town 17");
    scroll(&mut shell, 420.);
    assert_eq!(shell.expect_unclipped("Collapse Town 02").center(), at);
    assert!(!row_shown(&mut shell, "Town 17"));
    let work = || {
        (
            super::list::ROWS_MADE.with(std::cell::Cell::get),
            crate::gui::kit::key_list::ROWS_INDEXED.with(std::cell::Cell::get),
        )
    };
    let before = work();
    for button in ["Expand Town 02", "Collapse Town 02", "Expand Town 02"] {
        shell.click_at(at);
        assert_eq!(shell.selected_world_note(), Some(selected));
        assert_eq!(shell.expect_unclipped(button).center(), at);
    }

    assert_eq!(
        work(),
        before,
        "folds reuse the rows and the keyboard index"
    );

    // The open note is now one row earlier. Down must still move to its child.
    shell.click("Search the world");
    shell.press("down enter");
    let child = note_id(&mut shell, "Keeper 17");
    assert_eq!(shell.selected_world_note(), Some(child));
    shell.expect_unclipped(&format!("id:world-note-{}", child.as_u128() as u64));

    // In the list, move to the parent, fold it and re-enter the branch without opening a note.
    shell.click_starting("Keeper 17 ·");
    shell.press("left left");
    shell.expect_unclipped("Expand Town 17");
    assert!(!row_shown(&mut shell, "Keeper 17"));
    assert_eq!(shell.selected_world_note(), Some(child));
    shell.press("right right");
    let keeper = shell.target_starting("Keeper 17 ·");
    assert_eq!(
        shell.expect_unclipped("Keyboard row").center().y,
        shell.expect_unclipped(&keeper).center().y,
        "Right opens a closed branch, then moves to its first child"
    );
    shell.press("left enter");
    assert_eq!(shell.selected_world_note(), Some(selected));
    shell.expect_unclipped("Collapse Town 17");

    // A keyboard fold reveals its row even if the wheel moved it out of sight.
    scroll(&mut shell, 420.);
    assert!(!row_shown(&mut shell, "Town 17"));
    let before = work();
    shell.press("left");
    shell.expect_unclipped("Expand Town 17");
    assert_eq!(work(), before, "the keyboard uses the same fold path");
}

/// Whether the list shows the row of the note `name` (its target is `<name> · <second line>`).
fn row_shown(shell: &mut Shell, name: &str) -> bool {
    shell.settle();
    let prefix = format!("{name} · ");
    crate::gui::kit::probe::names()
        .iter()
        .any(|shown| shown.starts_with(&prefix))
}

/// A place includes the rooms inside it. Having a home there is a different fact.
#[test]
fn world_search_filters_layout() {
    let views = crate::gui::harness::layout(
        "world-search-filters",
        Seed::Campaign,
        |shell| {
            entry(shell, "Places/Ixdoash.md", "Ixdoash", "location", "");
            flat_entry(
                shell,
                "Places/Old Gate.md",
                "Old Gate",
                "splat_type: location\nsplat_in: '[[Ixdoash]]'",
                "The reliquary passed through this gate.\n",
            );
            for (name, place, words) in [
                (
                    "Serrin",
                    "splat_in: '[[Old Gate]]'",
                    "Guards the reliquary.",
                ),
                ("Taper", "splat_in: '[[Ixdoash]]'", "Lost the reliquary."),
                ("Rook", "splat_home: '[[Ixdoash]]'", "Sold the reliquary."),
                ("Nell", "splat_in: '[[Ixdoash]]'", "Sold the key."),
            ] {
                flat_entry(
                    shell,
                    &format!("NPCs/{name}.md"),
                    name,
                    &format!("splat_type: npc\n{place}"),
                    words,
                );
            }
            shell.show_page(Page::World);
            shell.reload_index(None);
            let taper = note_id(shell, "Taper");
            shell.update_app(|app| app.world_page.press_note(taper));
            shell.click("Search the world");
            shell.insert_text("in:Ixdoash type:npc reliquary");
        },
        |shell| {
            shell.settle();
            let count = |n| format!("Filter ({n}) {}", crate::gui::icons::DOWN);
            shell.expect_unclipped(&count(2));
            shell.expect_no_target(
                "Clear filters",
                "the two filters belong to the search field",
            );
            for row in ["Serrin · Old Gate", "Taper · Ixdoash"] {
                assert!(
                    crate::gui::kit::probe::names()
                        .iter()
                        .any(|name| name.starts_with(row)),
                    "Filtered Places keeps {row}"
                );
            }
            shell.click("Filter notes");
            shell.expect_unclipped("Remove filter in:Ixdoash");
            shell.expect_unclipped("Remove filter type:npc");
            shell.press("escape");
            let width = shell.expect_unclipped("Search the world").size.width;
            let height = shell.update(|root, _, _| {
                let id = root.app.world_page.selected().unwrap();
                root.pages.world.jump.scroll(id).bounds().size.height
            });
            assert!(
                row_shown(shell, "Serrin")
                    && row_shown(shell, "Taper")
                    && shell.whole_rows("world-note-") == 2,
                "only the two NPCs in Ixdoash with the word reliquary"
            );
            shell.click("Clear world search");
            shell.click("Filter notes");
            shell.expect_unclipped("In place…");
            let window = shell.size();
            let suffix = format!("{}x{}", f32::from(window.width), f32::from(window.height));
            shell.capture(&format!("world-search-filters__menu__{suffix}"));
            if window == small_size() {
                shell.click("In place…");
                shell.type_text("Old Gate");
                shell.press("enter");
                shell.insert_text("type:npc reliquary");
                assert!(
                    shell.read_app(
                        |app| app.world_page.search() == "in:\"Old Gate\" type:npc reliquary"
                    ) && row_shown(shell, "Serrin")
                        && !row_shown(shell, "Taper"),
                    "completing a place with spaces keeps the search ready for another term"
                );
                shell.click("Filter notes");
                shell.expect_unclipped("Remove filter in:Old Gate");
                shell.press("tab enter");
                assert!(
                    shell.read_app(|app| app.world_page.search() == "type:npc reliquary")
                        && row_shown(shell, "Rook"),
                    "removing Place keeps the type and words"
                );
                shell.settle();
                shell.expect_unclipped(&count(1));
                shell.click("Filter notes");
                shell.click(Query::child("world-filter", "fact:Type", "Type"));
                shell.click("Filter Type: NPC");
                shell.press("escape escape");
                shell.settle();
                shell.expect_unclipped(&count(2));
                shell.expect_no_target("Clear filters", "only one fact is selected");
                shell.click_through(&[
                    "Remove filter Type: NPC",
                    "Filter notes",
                    "Remove filter type:npc",
                ]);
                shell.settle();
                assert!(
                    shell.read_app(|app| app.world_page.search() == "reliquary"),
                    "clicking the typed filter keeps the search words"
                );
                shell.click_through(&["Clear world search", "Filter notes", "In place…"]);
                let at = shell.expect_unclipped("Old Gate · Places").center();
                shell.pointer_batch(vec![crate::gui::harness::pointer::hover(at)]);
                shell.mouse(
                    crate::gui::harness::MouseInput::Down,
                    at,
                    Default::default(),
                );
                shell.release(at);
                assert!(
                    shell.read_app(|app| app.world_page.search() == "in:\"Old Gate\" ")
                        && row_shown(shell, "Serrin")
                        && !row_shown(shell, "Taper"),
                    "clicking a place suggestion completes the filter and shows its notes"
                );
            }
            size(width, height)
        },
    );
    assert!(
        views.desktop.width > views.narrow.width
            && views.full_4k.width > views.tall.width
            && views.narrow.height > views.minimum.height
            && views.tall.height > views.desktop.height,
        "more search text and more space to read the filtered note: {views:?}"
    );
}

/// The list's tools (scenario `world-list`): a group folds and opens by a press and by its keys,
/// a filter by status keeps its notes, and a search's row shows the words around its match, as
/// Lookup's result does, reading only the rows it draws.
fn list_tools(mut shell: Shell, size: &str) {
    let mill = entry(
        &mut shell,
        "NPCs/Mill Keeper.md",
        "Mill Keeper",
        "npc",
        "  status: Missing\n",
    );
    flat_entry(
        &mut shell,
        "Places/Old Mill.md",
        "Old Mill",
        "splat_type: location\ntags: [smugglers, river]",
        "The smugglers hide crates under the floor.\n",
    );
    // A second note with Lookup's words, so its result list stays open.
    let ferry = flat_entry(
        &mut shell,
        "Places/Ferry.md",
        "Ferry",
        "splat_type: location",
        "The ferryman saw the smugglers hide a boat.\n",
    );
    // A note whose place is missing keeps its fault beside a match line; a note whose only
    // words are a comment shows none of it.
    let cellar = flat_entry(
        &mut shell,
        "Places/Cellar.md",
        "Cellar",
        "splat_type: location\nsplat_in: Nowhere",
        "Crates rot in the cellar.\n",
    );
    flat_entry(
        &mut shell,
        "Places/Vault.md",
        "Vault",
        "splat_type: location",
        "%% a private clue %%\n",
    );
    // More notes with the search's word than the list can show at once.
    for at in 0..60 {
        flat_entry(
            &mut shell,
            &format!("Crates/Crate {at}.md"),
            &format!("Crate {at}"),
            "splat_type: cargo",
            "Crates of salt, stacked high.\n",
        );
    }
    shell.reload_index(Some(mill));
    assert!(
        crate::gui::kit::probe::names()
            .iter()
            .any(|name| name.starts_with("No place ")),
        "the types without a place stay together"
    );
    shell.click("Types");
    let npcs = shell.target_starting(Query::from("NPCs ").role(gpui::Role::Button));
    assert!(row_shown(&mut shell, "Mill Keeper") && row_shown(&mut shell, "Old Mill"));
    // A fold makes no row and copies nothing on the next quiet frame; an open makes its own
    // group's rows only.
    let made = || super::list::ROWS_MADE.with(std::cell::Cell::get);
    let before = made();
    shell.click(Query::from(&npcs).role(gpui::Role::Button));
    assert!(
        !row_shown(&mut shell, "Mill Keeper"),
        "a press folds the group"
    );
    shell.update(|_, window, _| window.refresh());
    assert_eq!(made() - before, 0, "a fold makes no row");
    assert!(
        row_shown(&mut shell, "Old Mill"),
        "another group stays open"
    );
    shell.capture(&format!("world-list__01-npcs-folded__{size}"));
    for (key, open, what) in [
        ("right", true, "Right opens the group"),
        ("left", false, "Left folds it"),
        ("enter", true, "Enter opens it"),
        ("space", false, "Space folds it"),
        ("right", true, "Right opens it again"),
    ] {
        let before = made();
        shell.press(key);
        assert_eq!(row_shown(&mut shell, "Mill Keeper"), open, "{what}");
        assert_eq!(
            made() - before,
            usize::from(open),
            "{what}: only the group's one row is made"
        );
    }
    shell.click(&format!("id:world-note-{}", ferry.as_u128() as u64));
    // The filter: Status: Missing keeps the missing keeper only.
    let grouping = shell.expect_unclipped("Places").center();
    let checks = shell.target_starting("Things to check · ");
    let first_top = shell.expect_unclipped(&checks).top();
    shell.click("Filter notes");
    let filter = || Query::child("world-filter", "fact:Status", "Status");
    shell.click(filter());
    let status = shell.expect_bounds(filter(), "the open filter");
    let search = shell.expect_bounds("Search the world", "the World list");
    assert!(
        status.right() <= search.right() - crate::gui::theme::SCROLL_BAR_WIDTH,
        "the filter must stay clear of the list's scroll bar and splitter"
    );
    shell.capture(&format!("world-list__02-filter-menu__{size}"));
    shell.click("Filter Status: Missing");
    // Escape closes the open fact, then the menu.
    shell.press("escape escape");
    assert_eq!(
        shell.expect_unclipped("Places").center(),
        grouping,
        "Filter count keeps the grouping tabs in place"
    );
    assert_eq!(
        shell.expect_unclipped(&checks).top(),
        first_top,
        "One chip keeps the rows in place"
    );
    assert!(
        row_shown(&mut shell, "Mill Keeper") && !row_shown(&mut shell, "Old Mill"),
        "the filter keeps the notes with its status"
    );
    shell.expect_unclipped("Show in list");
    shell.capture(&format!("world-list__03-filtered__{size}"));
    shell.click("Remove filter Status: Missing");
    assert!(
        row_shown(&mut shell, "Old Mill"),
        "the chip's press ends it"
    );
    // The same with keys only (#1167): Tab from the search reaches the filter button and Enter
    // opens its menu, whose first fact takes the keyboard. Enter opens Type, Down reaches its first
    // value and Space chooses it; Escape closes the fact, then the menu, and the keyboard is back on
    // the button: Enter opens the menu again.
    let menu = crate::gui::kit::FilterBar::menu_id(&"world-filter".into());
    let menu_open = |shell: &mut Shell| {
        shell.read_window(|window, cx| crate::gui::kit::menu::is_open(&menu, window, cx))
    };
    let types = |shell: &mut Shell| {
        shell.read_app(|app| {
            app.world_page
                .filter()
                .chosen
                .get(&splat::content::creature_filter::Facet::WorldType)
                .map_or(0, std::collections::BTreeSet::len)
        })
    };
    shell.click("Search the world");
    shell.press("tab enter");
    assert!(menu_open(&mut shell), "Tab and Enter open the filter menu");
    shell.press("enter down space");
    assert_eq!(types(&mut shell), 1, "Enter, Down and Space choose a type");
    shell.press("escape");
    assert!(menu_open(&mut shell), "Escape closes the open fact first");
    // The value with the keyboard went with its fact: the keyboard is on the fact's heading, so
    // Enter opens Type again, and Down and Space take the type back.
    shell.press("enter down space");
    assert_eq!(
        types(&mut shell),
        0,
        "after Escape the keyboard is on Type: Enter opens it again"
    );
    shell.press("escape");
    assert!(menu_open(&mut shell), "Escape closes the open fact first");
    shell.press("escape");
    assert!(!menu_open(&mut shell), "then the menu");
    shell.press("enter");
    assert!(
        menu_open(&mut shell),
        "the keyboard went back to the filter button: Enter opens the menu again"
    );
    shell.press("escape");
    shell.update_and_notify(|root| root.app.world_page.set_filter(Default::default()));
    // A search: each row's second line holds the words around the match in its text, read for
    // the rows drawn only, and once.
    let read = || crate::lookup::MATCH_LINES.with(std::cell::Cell::get);
    let from = read();
    shell.click("Search the world");
    shell.insert_text("crates");
    shell.settle();
    let checks = shell.target_starting("Things to check · ");
    shell.expect_unclipped(&checks);
    assert_eq!(
        shell.expect_unclipped("Search the world").size.width,
        search.size.width,
        "typing leaves room for Clear"
    );
    assert!(
        crate::gui::kit::probe::names()
            .contains(&"Old Mill · The smugglers hide crates under the floor.".to_owned()),
        "the row shows the line that holds the match: {:?}",
        crate::gui::kit::probe::names()
    );
    let drawn = read() - from;
    assert!(
        (1..61).contains(&drawn),
        "only the rows drawn read their line, not the 61 matches: {drawn}"
    );
    shell.update(|_, window, _| window.refresh());
    assert_eq!(
        read() - from,
        drawn,
        "a frame that draws again reads no note"
    );
    // The fault stays beside the match line.
    assert!(
        crate::gui::kit::probe::names().iter().any(|name| {
            name.starts_with("Cellar · ")
                && name.contains("Place not found")
                && name.ends_with("Crates rot in the cellar.")
        }),
        "the fault stays beside the match: {:?}",
        crate::gui::kit::probe::names()
    );
    shell.capture(&format!("world-list__04-search-line__{size}"));
    // Ferry is still open. Typing only marks the first match for Enter.
    assert_eq!(shell.selected_world_note(), Some(ferry));
    shell.press("enter");
    shell.settle();
    assert_eq!(
        shell.selected_world_note(),
        Some(cellar),
        "Enter opens the first of many matches"
    );
    shell.replace_in("Search the world", "Ferry");
    shell.settle();
    assert_eq!(
        shell.selected_world_note(),
        Some(cellar),
        "typing alone leaves the note open"
    );
    shell.press("enter");
    shell.settle();
    assert_eq!(
        shell.selected_world_note(),
        Some(ferry),
        "Enter opens the only match"
    );
    shell.click("Directory");
    assert!(shell.read_app(|app| app.world_page.search().is_empty()));
    shell.click("Outline");
    assert!(shell.read_app(|app| app.world_page.search() == "Ferry"));
    shell.replace_in("Search the world", "crates");
    // Lookup's result shows the same line under its title.
    shell.click("Lookup");
    shell.insert_text("smugglers hide");
    let rows: Vec<_> = (0..2)
        .filter_map(|at| shell.bounds(&format!("id:lookup-result-{at}")))
        .collect();
    let texts = shell.texts();
    assert!(
        texts.iter().any(|(text, place)| {
            text == "The smugglers hide crates under the floor."
                && rows.iter().any(|row| row.contains(&place.center()))
        }),
        "Lookup's drawn row shows the line with the words: {texts:?}"
    );
    shell.capture(&format!("world-list__05-lookup-search-line__{size}"));
    // A comment is not a line to show, and a title is not one either.
    shell.click("Search the world");
    shell.update_app(|app| app.world_page.set_search("clue"));
    assert!(
        row_shown(&mut shell, "Vault")
            && !crate::gui::kit::probe::names()
                .iter()
                .any(|name| name.starts_with("Vault · ") && name.contains("clue")),
        "a comment's words never show"
    );
    shell.update_app(|app| app.world_page.set_search("keeper"));
    assert!(
        crate::gui::kit::probe::names().contains(&"Mill Keeper · Missing".to_owned()),
        "a title is not its own match line: {:?}",
        crate::gui::kit::probe::names()
    );
    // Open in World of a note the filter hides: the filter lets it in and says so, and the row
    // shows.
    shell.update_app(|app| {
        app.world_page.set_search("");
        let mut filter = splat::content::creature_filter::Filter::default();
        filter.toggle(
            splat::content::creature_filter::Facet::WorldStatus,
            "Missing",
        );
        app.world_page.set_filter(filter);
    });
    // Lookup's result rows also start with the name: the World row is found by its id.
    let ferry_row = format!("id:world-note-{}", ferry.as_u128() as u64);
    shell.settle();
    shell.expect_no_target(&ferry_row, "the filter hides the ferry");
    shell.click("Open in World");
    shell.expect_bounds(&ferry_row, "Open in World shows the note's row");
    assert!(
        shell.bounds("Filter widened to show Ferry.").is_some()
            || shell
                .texts()
                .iter()
                .any(|(text, _)| text.contains("Filter widened to show Ferry")),
        "the page says the filter let the note in"
    );
}

/// An NPC's place and stat block, a change with its Undo (scenario `world-places`).
#[test]
fn world_places_change_and_undo() {
    let mut shell = world("world-places", default_size());
    let keep_id = entry(
        &mut shell,
        "Locations/Ashfall Keep.md",
        "Ashfall Keep",
        "location",
        "  aliases: [The Keep]\n",
    );
    let rook = entry(
        &mut shell,
        "NPCs/Rook Ambry.md",
        "Rook Ambry",
        "npc",
        "  in: '[[The Keep]]'\n",
    );
    entry(
        &mut shell,
        "Locations/Loop One.md",
        "Loop One",
        "location",
        "  in: '[[Loop Two]]'\n",
    );
    entry(
        &mut shell,
        "Locations/Loop Two.md",
        "Loop Two",
        "location",
        "  in: '[[Loop One]]'\n",
    );
    std::fs::write(
        shell.campaign().path.join("Visitors.md"),
        "# Visitors\n\nRook Ambry guards [[Ashfall Keep]].\n",
    )
    .unwrap();
    let vell = entry(
        &mut shell,
        "NPCs/Vell Orrin.md",
        "Vell Orrin",
        "npc",
        "  in: '[[The Keep]]'\n",
    );
    shell.reload_index(Some(rook));
    shell.update_app(|app| app.world_page.press_note(rook));
    let places = shell.target_starting("Fold caret: Places ");
    let heading = shell.expect_unclipped(&places);
    let toggle = shell.expect_unclipped("Collapse Ashfall Keep");
    let name = shell.target_starting("Ashfall Keep · ");
    let row = shell.expect_unclipped(&name);
    shell.pointer_batch(vec![crate::gui::harness::pointer::hover(row.center())]);
    let more = shell.expect_unclipped(Query::child(
        "world-list",
        format!("menu:{keep_id}"),
        "More row actions",
    ));
    let fill = |shell: &mut Shell, point| {
        shell.pointer_batch(vec![crate::gui::harness::pointer::hover(point)]);
        let image = shell.screenshot();
        let sample =
            |x| *image.get_pixel(f32::from(x) as u32, f32::from(row.top() + px(3.)) as u32);
        let arrow = image::imageops::crop_imm(
            &image,
            f32::from(toggle.left()) as u32,
            f32::from(toggle.top()) as u32,
            f32::from(toggle.size.width) as u32,
            f32::from(toggle.size.height) as u32,
        );
        let brightest = arrow
            .to_image()
            .pixels()
            .map(|pixel| pixel[0])
            .max()
            .unwrap();
        (
            [
                sample(toggle.center().x),
                sample(row.center().x),
                sample(more.center().x),
            ],
            brightest,
        )
    };
    let (rest, _) = fill(&mut shell, heading.center());
    let (arrow_hover, bright) = fill(&mut shell, toggle.center());
    let (menu_hover, _) = fill(&mut shell, more.center());
    let (name_hover, muted) = fill(&mut shell, row.center());
    assert!(
        toggle.left() > heading.left()
            && arrow_hover == name_hover
            && menu_hover == name_hover
            && arrow_hover == [arrow_hover[0]; 3]
            && arrow_hover != rest,
        "the arrow, name and menu share one hover fill: {toggle:?} {heading:?} {rest:?} {arrow_hover:?} {name_hover:?} {menu_hover:?}"
    );
    shell.capture("world-places__01-npc-place__1200x800");
    let [keep, other, child, loose] =
        ["Ashfall Keep", "Loop One", "Vell Orrin", "Visitors"].map(|name| {
            let target = shell.target_starting(&format!("{name} · "));
            let bounds = shell.expect_unclipped(&target);
            let (_, text) = shell
                .unique_text(|text, at| text == name && bounds.contains(&at.center()))
                .expect("the name in this row");
            (bounds.left(), text.left())
        });
    assert!(
        bright > muted
            && [keep, other, child, loose]
                .iter()
                .all(|(left, _)| *left == heading.left())
            && child.1 - keep.1 == crate::gui::theme::M,
        "only the arrow brightens ({bright} > {muted}), rows share the left edge and names indent by M: {keep:?} {child:?} {loose:?}"
    );
    assert_eq!(
        keep.1, other.1,
        "root places align with or without a fold button"
    );
    assert!(loose.1 < keep.1, "No place needs no fold column");
    shell.expect_no_target("Edit Rook Ambry", "fields are edited in place");
    shell.expect_no_target("Save changes", "each selection commits one field");
    let place = shell.expect_unclipped("Change Place");
    let choices = [
        "Change Stat block",
        "Change Home base",
        "Change Part of",
        "Change Status",
    ]
    .map(|name| shell.expect_unclipped(name));
    for pair in choices.windows(2) {
        assert!(
            pair[0].right() <= pair[1].left() || pair[0].bottom() <= pair[1].top(),
            "The empty values have separate actions: {choices:?}"
        );
    }
    assert!(place.bottom() <= choices[0].top());
    assert_eq!(
        choices[0].top(),
        choices[1].top(),
        "two add actions fit on one line"
    );
    shell.click_at(choices[1].center());
    shell.expect_unclipped("Find a home base");
    shell.press("escape");
    let shot = shell.capture_pixels("world-places__04-focus-home__1200x800");
    shell.expect_ring_color(&shot, "Change Home base", crate::gui::theme::colors().focus);
    shell.press("enter");
    shell.expect_unclipped("Find a home base");
    shell.press("escape tab space");
    shell.expect_unclipped("Find a group");
    shell.press("escape");
    shell.click("Cancel");
    let path = shell.campaign().path.join("NPCs/Rook Ambry.md");
    let original = std::fs::read(&path).unwrap();
    shell.type_in("Change Stat block", "Guard");
    shell.click("Guard");
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("splat_stat_block:")
    );
    shell.reload_index(None);
    shell.capture("world-places__02-npc-stat-block-changed__1200x800");
    let lefts =
        ["Change Stat block", "Change Place"].map(|name| shell.expect_unclipped(name).left());
    assert!(
        (lefts[0] - lefts[1]).abs() < px(1.0),
        "The link actions share one column"
    );
    shell.click("Change Home base");
    shell.press("escape");
    shell.expect_unclipped("Undo change to Stat block");
    // An unrelated change of another note leaves Rook's Undo (#1160): each note keeps the
    // result of its own last action, also when another note opens.
    shell.update_app(|app| app.world_page.press_note(vell));
    shell.expect_no_target(
        "Undo change to Stat block",
        "Rook's Undo shows on Rook only",
    );
    let vell_path = shell.campaign().path.join("NPCs/Vell Orrin.md");
    shell.type_in("Change Stat block", "Guard");
    shell.click("Guard");
    shell.reload_index(None);
    let vell_changed = std::fs::read(&vell_path).unwrap();
    assert!(String::from_utf8_lossy(&vell_changed).contains("splat_stat_block:"));
    shell.update_app(|app| app.world_page.press_note(rook));
    shell.expect_bounds("Guard", "Rook's stat block shows before the Undo");
    // The app's own path brings the note back after the Undo: no reload by the test.
    let before = shell.index_generation();
    shell.click("Undo change to Stat block");
    shell.wait_until("the Undo's note loads again", |root| {
        root.app.lookup.index().map(|index| index.generation()) != before
    });
    assert_eq!(
        std::fs::read(&path).unwrap(),
        original,
        "Undo restores the bytes"
    );
    shell.expect_no_target(
        "Guard",
        "Rook's stat block goes from the screen with its Undo",
    );
    assert_eq!(
        std::fs::read(&vell_path).unwrap(),
        vell_changed,
        "the other note's change stays"
    );
    shell.update_app(|app| app.world_page.press_note(vell));
    shell.expect_bounds(
        "Undo change to Stat block",
        "the other note keeps its own Undo",
    );

    // One link on the organization shows the role on the NPC, without
    // changing the NPC's file. Following the reverse link leads back to Undo.
    let watch = entry(
        &mut shell,
        "Organizations/City Watch.md",
        "City Watch",
        "organization",
        "",
    );
    let watch_path = shell.campaign().path.join("Organizations/City Watch.md");
    let watch_before = std::fs::read(&watch_path).unwrap();
    shell.reload_index(Some(watch));
    shell.update_app(|app| app.world_page.press_note(watch));
    shell.choose_menu("Add field", "Leader");
    shell.type_text("Rook Ambry");
    shell.click("Rook Ambry");
    shell.reload_index(Some(watch));
    shell.expect_unclipped("Change Leader");
    shell.click(Query::link("Rook Ambry"));
    assert_eq!(shell.selected_world_note(), Some(rook));
    assert_eq!(std::fs::read(&path).unwrap(), original);
    shell.scroll_into_view(Query::link("City Watch"));
    assert!(shell.shows_text("Leads"));
    shell.click(Query::link("City Watch"));
    assert_eq!(shell.selected_world_note(), Some(watch));
    shell.click("Undo change to Leader");
    assert_eq!(std::fs::read(&watch_path).unwrap(), watch_before);
    shell.reload_index(Some(watch));
    shell.choose_menu("Add field", "Allies");
    shell.type_text("Vell Orrin");
    shell.click("Vell Orrin");
    shell.reload_index(Some(watch));
    shell.click("Change Allies");
    shell.press("escape");
    shell.click("Remove Vell Orrin");
    shell.reload_index(Some(watch));
    shell.expect_no_target("Change Allies", "the last ally left");
    shell.update_app(|app| app.world_page.press_note(rook));
    shell.expect_no_target("City Watch", "undoing Leader removed the reverse link");
    shell.choose_menu("Add field", "Relationships");
    shell.insert_text("Mentor of");
    shell.press("enter");
    assert!(shell.has_text(|text| text.contains("Give each relationship a name")));
    assert_eq!(std::fs::read(&path).unwrap(), original);
    shell.insert_text(" [[Vell Orrin]]");
    shell.press("ctrl-s");
    shell.reload_index(Some(rook));
    shell.expect_unclipped("Change Relationships");
    shell.click(Query::link("Vell Orrin"));
    assert_eq!(shell.selected_world_note(), Some(vell));
    assert_eq!(std::fs::read(&vell_path).unwrap(), vell_changed);

    // Even with the splitter at its minimum, leave room for a deep name and a draft mark.
    let mut parent = "Ashfall Keep".to_owned();
    let mut last = rook;
    for level in 1..=6 {
        let name = format!("Room {level}");
        last = entry(
            &mut shell,
            &format!("Locations/{name}.md"),
            &name,
            "location",
            &format!("  in: '[[{parent}]]'\n"),
        );
        parent = name;
    }
    shell.reload_index(Some(last));
    shell.update_app(|app| app.world_page.press_note(last));
    let divider = shell.expect_unclipped("Resize World notes column").center();
    shell.drag(divider, gpui::point(divider.x - px(100.), divider.y));
    let room = shell.target_starting("Room 6 ·");
    let bounds = shell.expect_unclipped(&room);
    assert!(
        bounds.size.width <= px(super::LIST_RANGE.start),
        "the pane shrank: {bounds:?}"
    );
    let (_, title) = shell
        .unique_text(|words, at| words == "Room 6" && bounds.contains(&at.center()))
        .expect("deep place name");
    assert!(
        bounds.right() - title.left() >= crate::gui::theme::MIN_TARGET * 2.0,
        "space for the name and draft mark: {bounds:?} {title:?}"
    );
    shell.capture("world-places__05-narrow-tree__1200x800");
}

/// A mention writes the source note only. Its Undo remains after editing the target.
#[test]
fn world_link_mention_has_its_own_undo() {
    let mut shell = world_over(
        "world-link-mention",
        Seed::Campaign,
        size(px(1920.), px(1080.)),
    );
    let target = entry(&mut shell, "NPCs/Nerava.md", "Nerava", "npc", "");
    let source = flat_entry(
        &mut shell,
        "Locations/Quay.md",
        "Quay",
        "splat_type: location",
        "The lamps are lit.\n\nAsk NERAVA for the key.\n",
    );
    let path = shell.campaign().path.join("Locations/Quay.md");
    let before = std::fs::read_to_string(&path).unwrap();
    shell.reload_index(Some(target));
    shell.update_app(|app| app.world_page.press_note(target));
    shell.click("Link mention");
    shell.settle();
    assert_eq!(shell.selected_world_note(), Some(source));
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        before.replace("NERAVA", "[[Nerava|NERAVA]]")
    );
    shell.reload_index(Some(target));
    shell.update_app(|app| app.world_page.press_note(target));
    shell.type_in("Change Status", "waiting");
    shell.press("ctrl-s");
    shell.settle();
    let other = shell.campaign().path.join("NPCs/Nerava.md");
    let edited = std::fs::read_to_string(&other).unwrap();
    assert!(edited.contains("waiting"));
    shell.reload_index(Some(source));
    shell.update_app(|app| app.world_page.press_note(source));
    shell.click("Undo change to Quay");
    assert_eq!(std::fs::read_to_string(path).unwrap(), before);
    assert_eq!(std::fs::read_to_string(other).unwrap(), edited);
}

/// Two presses at one point always turn two pages in the same direction.
#[test]
fn world_paging_keeps_next_in_place() {
    let cases = [
        ("world-connections-pages", false),
        ("world-questions-pages", true),
    ];
    let sizes = crate::gui::harness::layouts(cases[0].0, Seed::Campaign, |shell| {
        let id = entry(shell, "Locations/Bell Hill.md", "Bell Hill", "location", "");
        for number in 1..=82 {
            flat_entry(
                shell,
                &format!("NPCs/Keeper {number:02}.md"),
                &format!("Keeper {number:02}"),
                if number == 1 {
                    "splat_type: npc\nsplat_in: '[[Bell Hill]]'\nsplat_home: '[[Bell Hill]]'"
                } else {
                    "splat_type: npc\nsplat_in: '[[Bell Hill]]'"
                },
                &format!(
                    "Keeper {number:02} guards the pier.\n\n- [ ] Where is chart {number:02}?\n"
                ),
            );
        }
        shell.show_page(Page::World);
        shell.reload_index(Some(id));
        shell.update_app(|app| app.world_page.press_note(id));
        shell.expect_no_target("Places 83", "a single tree needs no duplicate heading");
        let page = |shell: &mut Shell| shell.read_app(|app| app.world_page.question_page.0);
        let here = |shell: &mut Shell| {
            shell.read_app(|app| {
                app.world_page.connection_start[crate::world::page::Connection::Here]
            })
        };
        cases.map(|(name, questions)| {
            if questions {
                // Leave Connections on its first page before switching panes.
                shell.click("Previous");
                shell.click("Previous");
                if shell.size() == default_size() {
                    // Back revealed Bell Hill below the two check rows.
                    let list = shell.scroll_into_view("Bell Hill · ");
                    shell.scroll(
                        list,
                        gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(800.))),
                        gpui::Modifiers::default(),
                    );
                }
                shell.click_starting("Questions ·");
            }
            assert_eq!(page(shell), 0);
            assert_eq!(here(shell), 0);
            shell.scroll_into_view("Next");
            shell.capture_layout(name);
            let position = |shell: &mut Shell| {
                ["Previous", "Next"].map(|button| shell.expect_unclipped(button).center())
            };
            let first = position(shell);
            // Keeper names also appear in the list. Count only the pane being paged.
            let left = shell.expect_unclipped("Previous").left();
            if !questions && shell.read(|root| root.pages.world.separate_connections) {
                let text = shell.expect_bounds("Text", "the editor beside Connections");
                let start = shell.expect_text("A note for tonight.".into()).left();
                assert!(
                    left - start <= crate::gui::theme::READER_MEASURE + crate::gui::theme::L * 4.,
                    "the visible prose stays beside Connections"
                );
                let gap = left - text.right();
                assert!(
                    gap > px(0.) && gap <= crate::gui::theme::L * 4.,
                    "Connections starts just past the editor, with room for its splitter: {gap:?}"
                );
                assert!(shell.size().width - left <= px(500.) + crate::gui::theme::L);
            }
            let prefix = if questions {
                "Where is chart"
            } else {
                "Keeper "
            };
            let rows = shell
                .texts()
                .into_iter()
                .filter(|(words, bounds)| bounds.left() >= left && words.starts_with(prefix))
                .count();

            shell.click_at(first[0]);
            assert_eq!(page(shell), 0);
            assert_eq!(here(shell), 0);
            shell.click_at(first[1]);
            assert_eq!(position(shell), first);
            let second = page(shell);
            if questions {
                assert!(second > 0);
                assert!(shell.shows_text("Notes 41–80 of 82"));
                let (w, h) = (
                    f32::from(shell.size().width),
                    f32::from(shell.size().height),
                );
                shell.capture(&format!("world-questions-pages__second__{w}x{h}"));
                if w >= 1920. {
                    assert!(shell.has_text(|words| words.contains("guards the pier.")));
                }
            } else {
                let start = here(shell);
                assert!(start >= 24);
                assert!(shell.shows_text(&format!("{}–{} of 82", start + 1, (2 * start).min(82))));
                if shell.size() == default_size() {
                    let name = format!("Keeper {:02}", start + 1);
                    let member = shell
                        .unique_text(|words, bounds| words == name && bounds.left() >= left)
                        .expect("a member on page two");
                    shell.click_at(member.1.center());
                    assert_eq!(here(shell), 0);
                    shell.press("alt-left");
                    assert_eq!(here(shell), start);
                    shell.scroll_into_view("Next");
                }
            }
            shell.click_at(first[1]);
            if questions {
                let third = page(shell);
                assert!(third > second);
                shell.click("Next");
                assert_eq!(page(shell), third, "The last page has no next page");
                shell.click("Previous");
                shell.click("Previous");
                let questions = shell.read_app(|app| {
                    app.world_page
                        .checks()
                        .unwrap()
                        .questions
                        .iter()
                        .take(2)
                        .map(|row| row.words.clone())
                        .collect::<Vec<_>>()
                });
                assert_eq!(questions.len(), 2);
                for question in &questions {
                    shell.click(&format!("Answer {question}"));
                    shell.insert_text("Ask the porter");
                    shell.press("escape");
                }
                shell.expect_unclipped("Previous · Unfinished answers");
                shell.expect_unclipped("Next · Unfinished answers");
                shell.expect_unclipped("Resume answer");
                let size = shell.size();
                shell.capture(&format!(
                    "world-questions-pages__drafts__{}x{}",
                    f32::from(size.width),
                    f32::from(size.height)
                ));
                shell.type_in("Filter questions", "chart 12");
                shell.settle();
                assert!(
                    shell.has_target("Where is chart 12?")
                        && !shell.has_target("Where is chart 13?")
                );
            } else {
                let start = here(shell);
                assert!(
                    start >= 48,
                    "two presses move forward or stop at the last page"
                );
                let resident = shell.read_app(|app| {
                    let index = app.lookup.index().unwrap();
                    index.residents(app.world_page.selected().unwrap())[0]
                });
                shell.expect_bounds(
                    &format!("id:world-resident-{resident}"),
                    "paging Here keeps the resident visible",
                );
                let prefix = format!("{}–", start + 1);
                assert!(
                    shell.has_text(|line| line.starts_with(&prefix) && line.ends_with(" of 82"))
                );
            }
            rows
        })
    });
    for (i, (name, _)) in cases.into_iter().enumerate() {
        let views = sizes.map(|rows| rows[i]);
        assert!(
            views.minimum > 0
                && views.narrow > views.minimum
                && views.desktop >= views.compact
                && views.tall >= views.desktop
                && views.full_4k >= views.tall,
            "{name} shows more rows until the whole page fits: {views:?}"
        );
    }
}

/// A long set of missing links has a route to its last entry, even in a short pane.
#[test]
fn world_suggestions_layout() {
    let views = crate::gui::harness::layout(
        "world-suggestions",
        Seed::Campaign,
        |shell| {
            let notes = (1..=82)
                .map(|n| format!("Find [[Missing {n:02}]].\n\n"))
                .collect::<String>();
            let id = flat_entry(shell, "Trail.md", "Trail", "splat_type: lore", &notes);
            shell.show_page(Page::World);
            shell.reload_index(Some(id));
            shell.click_starting("Things to check · ");
        },
        |shell| {
            let next = shell.expect_unclipped("Next · Notes to write");
            let visible = shell
                .visible_words()
                .filter(|words| words.starts_with("Missing "))
                .count();
            shell.expect_unclipped("New note for Missing 01");
            shell.expect_unclipped("Repair Missing 01 in Trail.md");
            assert!(shell.has_text(|text| text.contains("Find Missing 01.")));
            let size = shell.size();
            shell.capture(&format!(
                "world-suggestions__context__{}x{}",
                f32::from(size.width),
                f32::from(size.height)
            ));
            shell.click("Next · Notes to write");
            shell.settle();
            assert_eq!(
                shell.expect_unclipped("Next · Notes to write").center(),
                next.center()
            );
            shell.expect_unclipped("New note for Missing 41");
            assert!(shell.shows_text("Notes 41–80 of 82"));
            shell.click("Next · Notes to write");
            shell.settle();
            assert!(shell.shows_text("Notes 81–82 of 82"));
            shell.click("New note for Missing 82");
            assert!(shell.read_app(|app| app.world_page.new_fields().0 == "Missing 82"));
            let create = shell.expect_unclipped("Create note");
            let discard = shell.expect_unclipped("Discard new note");
            let field = shell.expect_unclipped("Type (optional)");
            assert!(field.bottom() < discard.top() && discard.right() < create.left());
            let size = shell.size();
            shell.capture(&format!(
                "world-suggestions__create__{}x{}",
                f32::from(size.width),
                f32::from(size.height)
            ));
            assert!(shell.has_text(|text| text.contains("Notes/Missing 82.md")));
            shell.click("Choose note type");
            shell.expect_unclipped(Query::menu("NPC"));
            shell.expect_unclipped(Query::menu("Another type…"));
            shell.capture(&format!(
                "world-suggestions__types__{}x{}",
                f32::from(size.width),
                f32::from(size.height)
            ));
            shell.click(Query::menu("NPC"));
            assert!(shell.read_app(|app| app.world_page.new_fields() == ("Missing 82", "npc")));
            shell.expect_unclipped("Place for new note");
            assert!(shell.shows_text("Built-in NPC headings"));
            assert!(shell.has_text(|text| text.contains("NPCs/Missing 82.md")));
            shell.choose_menu("Choose note type", "Plain note");
            shell.type_in("Type (optional)", "guild");
            shell.press("escape");
            shell.click_starting("Things to check · ");
            shell.click("New note for Missing 81");
            assert!(shell.read_app(|app| app.world_page.new_fields() == ("Missing 81", "")));
            shell.click("Continue “Missing 82”");
            assert!(shell.read_app(|app| app.world_page.new_fields() == ("Missing 82", "guild")));
            shell.expect_unclipped("Continue “Missing 81”");
            visible
        },
    );
    assert!(
        views.minimum > 0
            && views.narrow > views.minimum
            && views.desktop >= views.compact
            && views.tall >= views.desktop
            && views.full_4k >= views.tall,
        "more missing notes fit: {views:?}"
    );
}

/// A warning, a caret and the checks list open the same repair over the same words.
#[test]
fn world_missing_link_repair() {
    let mut shell = world_over("world-link-repair", Seed::Campaign, default_size());
    // The first prompt in a campaign can come from a Session with no World
    // notes yet. Repair opens that Session without changing the placeholder.
    use crate::gui::pages::sessions::tests::{new_session_on_page, note_words, session_file};
    new_session_on_page(&mut shell, "The crossing");
    let words = "Ask [[../Places/Old Ford#^ford|the keeper]].\n";
    shell.update_and_notify(|root| root.app.sessions.gv_note_set(words));
    shell.update_app(|app| app.sessions.flush());
    let file = crate::world::indexed_path(&shell.campaign().path, &session_file(&mut shell));
    shell.show_page(Page::World);
    shell.reload_index(None);
    shell.click_starting("Things to check · ");
    shell.click(&format!("Repair Places/Old Ford in {file}"));
    shell.expect_unclipped("Choose existing");
    shell.press("escape");
    assert_eq!(note_words(&mut shell), words);
    shell.update_and_notify(|root| root.app.sessions.gv_note_set("Ask at the ford.\n"));
    shell.update_app(|app| app.sessions.flush());
    shell.show_page(Page::World);
    let id = flat_entry(
        &mut shell,
        "Notes/Trail.md",
        "Trail",
        "splat_type: lore",
        "Meet the ferryman.\n\nAsk [[../Places/Old Ford#^ford|the keeper]].\n\nSee [[Places/Gate|the watch]].\n",
    );
    let campaign = shell.campaign().id;
    let path = shell.campaign().path.join("Notes/Trail.md");
    let target = shell.campaign().path.join("Places/Old Ford.md");
    let before = std::fs::read_to_string(&path).unwrap();
    shell.reload_index(Some(id));
    shell.update_app(|app| app.world_page.press_note(id));
    shell.click(Query::link("the keeper"));
    shell.expect_unclipped("Choose existing");
    shell.press("escape");
    shell.expect_no_target("Choose existing", "Escape leaves the placeholder");
    shell.update(move |root, window, cx| {
        let note = root.pages.world.jump.editor(campaign, id, window, cx);
        let at = note.read(cx).words.find("the keeper").unwrap();
        note.jump_to(at, window, cx);
        note.focus(window, cx);
    });
    shell.settle();
    shell.press("ctrl-enter");
    shell.expect_unclipped("Choose existing");
    shell.press("escape");
    shell.click_starting("Things to check · ");
    shell.click("Repair Places/Old Ford in Notes/Trail.md");
    shell.expect_unclipped("Choose existing");
    assert!(!target.exists());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
    shell.click("Create “Places/Old Ford” · Places/Old Ford.md");
    shell.settle();
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "# Old Ford\n");
    shell.expect_unclipped("Open to check #^ford");
    shell.press("ctrl-s");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        before,
        "keep block and label"
    );
    shell.click(Query::link("the watch"));
    shell.press("ctrl-a");
    shell.type_text("Places/Gate#Guards");
    shell.click("Create “Places/Gate#Guards” · Places/Gate.md");
    shell.press("ctrl-s");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        before.replace("Places/Gate|", "Places/Gate#Guards|"),
        "keep the new heading and the original label"
    );
}

/// Repair fills the space beside the list and above the diagnostics.
#[test]
fn world_repair_layout() {
    let views = crate::gui::harness::layout(
        "world-repair",
        Seed::Campaign,
        |shell| {
            let broken = format!(
                "---\nsplat_schema: 2\nsplat_id: [\n---\n\n{}",
                "Keep these words.\n".repeat(200)
            );
            std::fs::write(shell.campaign().path.join("Broken.md"), broken).unwrap();
            shell.show_page(Page::World);
            shell.reload_index(None);
            shell.click("1 note cannot be read");
        },
        |shell| {
            let editor = shell.expect_unclipped("Repair text");
            let save = shell.expect_unclipped("Save repaired note");
            let status = shell.expect_unclipped("Save row: Invalid");
            // The text field and button targets are inside their hairline borders.
            let edge = crate::gui::theme::HAIRLINE_WIDTH;
            let right =
                shell.size().width - crate::gui::theme::M - crate::gui::theme::SCROLL_BAR_WIDTH;
            assert!(
                (right - save.right()).abs() <= px(2.) && (right - editor.right()).abs() <= px(2.),
                "Save and the repair reach the right gutter at {right:?}: {save:?}, {editor:?}"
            );
            let row_top = editor.bottom() + edge + crate::gui::theme::S;
            assert_eq!(
                save.top() - edge,
                row_top,
                "Save must clear the editor by one gap"
            );
            assert!(status.top() >= row_top, "Invalid overlaps the editor");
            shell.expect_unclipped("Close note");
            let jump = shell.expect_unclipped("Go to line 3");
            assert!(
                shell.size().height - jump.bottom() < px(80.0),
                "The editor uses the spare height"
            );
            editor.size
        },
    );
    assert!(
        views.minimum.height < views.compact.height
            && views.compact.height < views.desktop.height
            && views.desktop.height < views.tall.height
            && views.full_4k.height == views.tall.height
            && views.desktop.width > views.narrow.width
            && views.desktop.width > views.compact.width
            && views.full_4k.width > views.tall.width,
        "repair uses the extra room: {views:?}"
    );
}

#[test]
fn world_generated_npc_layout() {
    let views = crate::gui::harness::layout(
        "world-generated",
        Seed::Campaign,
        |shell| {
            shell.show_page(Page::World);
            shell.expect_index();
            shell.click_through(&["New ▾", "Generate NPC"]);
        },
        |shell| {
            shell.expect_unclipped("NPC look");
            shell.expect_unclipped("NPC manner");
            shell.expect_unclipped("NPC want");
            let save = shell.expect_unclipped("Save NPC");
            assert!(
                shell.shows_text(crate::lookup::BUILT_IN_NAMES),
                "the card names its built-in source"
            );
            let discard = shell.expect_unclipped("Discard");
            let width = shell.expect_unclipped("Search the world").size.width;
            shell.click("Reroll all");
            assert_eq!(shell.expect_unclipped("Discard").center(), discard.center());
            assert_eq!(shell.expect_unclipped("Save NPC").center(), save.center());
            let name = shell.read_app(|app| app.world_page.held_npc().unwrap().to_owned());
            shell.click("Discard");
            let undo = undo_words(crate::design::outcome::Verb::Discard, &name);
            shell.expect_unclipped(&undo);
            shell.click(&undo);
            assert!(shell.read_app(|app| app.world_page.held_npc() == Some(name.as_str())));
            width
        },
    );
    assert!(
        views.desktop > views.compact
            && views.full_4k > views.desktop
            && views.narrow == views.minimum,
        "World uses wider windows for longer names: {views:?}"
    );
}

/// Open questions: each question has its tick box, the box writes `[x]` to that line of its note,
/// and `Undo tick` opens it again (scenario `world-facts`).
#[test]
fn world_facts_questions_tick_and_undo() {
    let mut shell = world("world-facts", default_size());
    let horn = flat_entry(
        &mut shell,
        "Lore/Horn Rings.md",
        "Horn Rings",
        "splat_type: lore\nsplat_in: ''\nsplat_status: ''\nsplat_part_of: []",
        "Tieflings wear one ring on their horns for each kept ancestor.\n\n- [ ] Can a horn ring be sold?\n- [x] A horn ring marks an ancestor.\n",
    );
    for (path, name, fields, body) in [
        (
            "Factions/Arena Guild.md",
            "Arena Guild",
            "splat_type: faction",
            "The organizers of the race, under court supervision.\n",
        ),
        (
            "Places/The Arena.md",
            "The Arena",
            "splat_type: location",
            "The arena at the capital, where the race starts.\n",
        ),
        (
            "NPCs/Zarel.md",
            "Zarel",
            "splat_type: npc\nsplat_status: alive\nsplat_part_of:\n- '[[Arena Guild]]'",
            "Tiefling. The Games-Master, who runs the race.\n\n- **Look:** Gilded [[Horn Rings|horn rings]], loud and new.\n- **Says:** \"Filed!\"\n\nSee [[Horn Rings]].\n",
        ),
        (
            "NPCs/Haltha.md",
            "Haltha",
            "splat_type: npc\nsplat_status: alive",
            "- **Look:** Dull iron [[Horn Rings|horn rings]], and old scars that look a little too even.\n",
        ),
        (
            "NPCs/Tordra.md",
            "Tordra",
            "splat_type: npc\nsplat_status: alive",
            "An elf convict, who frees other prisoners.\n",
        ),
        (
            "History/The Revolt.md",
            "The Revolt",
            "splat_type: event\nsplat_when: 90 years ago\nsplat_until: 85 years ago",
            "The miners took the Arena and held it for five years.\n",
        ),
        (
            "History/The Long Siege.md",
            "The Long Siege",
            "splat_type: event\nsplat_when: In the winter before the founding",
            "The guild held the Arena through the winter siege, and fed the miners’ families from its own stores until the thaw came and the soldiers went home.\n",
        ),
        (
            "History/The Massacre.md",
            "The Massacre",
            "splat_type: event\nsplat_when: 120 years ago",
            "Soldiers fired on protesting miners at [[The Arena]].\n",
        ),
    ] {
        flat_entry(&mut shell, path, name, fields, body);
    }
    std::fs::write(
        shell.campaign().path.join("Visitors.md"),
        "# Visitors\n\nSee [[Horn Rings]].\n",
    )
    .unwrap();
    shell.reload_index(Some(horn));
    // 5. Words typed in the note's text and not saved: leaving the note saves them, and the
    // tick below writes beside them, with no conflict.
    shell.update_app(move |app| app.world_page.press_note(horn));
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text("Typed before the tick.");
    shell.click_starting("Questions ·");
    assert!(
        std::fs::read_to_string(shell.campaign().path.join("Lore/Horn Rings.md"))
            .unwrap()
            .ends_with("Typed before the tick."),
        "5: leaving the note saved its words"
    );
    assert_eq!(shell.read_app(|app| app.world_page.view()), View::Questions);
    let question = "Resolve: Can a horn ring be sold?";
    shell.expect_bounds(question, "the question has its tick box");
    shell.capture("world-facts__13-open-questions__1200x800");
    let path = shell.campaign().path.join("Lore/Horn Rings.md");
    let open = std::fs::read_to_string(&path).unwrap();
    shell.click(Query::link("Can a horn ring be sold?"));
    shell.settle();
    let campaign = shell.campaign().id;
    let read = shell.update(|root, window, cx| {
        root.pages
            .world
            .jump
            .editor(campaign, horn, window, cx)
            .read(cx)
    });
    let start = read.words.find("- [ ] Can a horn ring").unwrap();
    assert!(
        (start..=start + 6).contains(&read.caret()),
        "the question opens at its own task"
    );
    shell.press("alt-left");
    assert_eq!(shell.read_app(|app| app.world_page.view()), View::Questions);
    shell.click(question);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        open.replacen(
            "- [ ] Can a horn ring be sold?",
            "- [x] Can a horn ring be sold?",
            1
        ),
        "the box ticks that line of its note"
    );
    shell.reload_index(None);
    shell.capture("world-facts__14-question-ticked__1200x800");
    shell.click_starting("Resolved ");
    shell.expect_unclipped("Reopen: Can a horn ring be sold?");
    let undo = undo_words(
        crate::design::outcome::Verb::Tick,
        "“Can a horn ring be sold?”",
    );
    let undo = shell
        .bounds(&undo)
        .map(|_| undo.clone())
        .unwrap_or_else(|| format!("{undo} in Horn Rings"));
    shell.click(&undo);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), open, "Undo tick");
    shell.reload_index(None);
    // The saved words continue the last list item. Reopen and its Undo
    // both name the complete task, and only the box changes on disk.
    let continued = "A horn ring marks an ancestor. Typed before the tick.";
    shell.click(&format!("Reopen: {continued}"));
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        open.replacen(
            "- [x] A horn ring marks an ancestor.",
            "- [ ] A horn ring marks an ancestor.",
            1,
        ),
        "a checked task can be reopened from Resolved"
    );
    shell.reload_index(None);
    shell.click_starting(&undo_words(
        crate::design::outcome::Verb::Reopen,
        &format!("“{continued}”"),
    ));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), open, "Undo reopen");
}

/// The words of an Undo, as the footer's line names it.
fn undo_words(verb: crate::design::outcome::Verb, object: &str) -> String {
    crate::design::outcome::UndoStep::of(verb, object).label()
}

/// Generate NPC holds a card; the checks view and another note keep its row above them; Discard
/// has an Undo that brings the same NPC back (scenario `world-held-npc`, its fixture: three NPCs in
/// `People/`, an open question and a note that cannot be read).
#[test]
fn world_held_npc_row_discard_and_undo() {
    let mut shell = world("world-held-npc", default_size());
    let mut wren = None;
    for name in ["Wren", "Oskar", "Ilsa"] {
        let id = entry(&mut shell, &format!("People/{name}.md"), name, "npc", "");
        wren.get_or_insert(id);
    }
    std::fs::write(
        shell.campaign().path.join("Bells.md"),
        "# Bells\n\nThe bells ring at dusk.\n\n- [ ] Who rings the bells?\n",
    )
    .unwrap();
    std::fs::write(
        shell.campaign().path.join("Broken.md"),
        "---\nsplat_schema: 2\nsplat_id: [\n---\n",
    )
    .unwrap();
    shell.reload_index(wren);
    shell.expect_bounds(
        "1 note cannot be read",
        "the fixture has a note that cannot be read",
    );
    shell.click_through(&["New ▾", "Generate NPC"]);
    let name = shell
        .read_app(|app| app.world_page.held_npc().map(str::to_owned))
        .expect("a held NPC");
    let save = shell.expect_unclipped("Save NPC");
    let marker = shell.expect_bounds("Copy the marker", "the card offers names help");
    assert!(save.bottom() <= marker.top(), "save before table setup");
    shell.capture("world-held-npc__01-held-npc-card__1200x800");
    shell.click("Copy the marker");
    assert_eq!(shell.expect_unclipped("Copied"), marker);
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some(crate::world::model::NAMES_MARKER)
    );
    let row = format!("{}: {name}", crate::world::UNSAVED_NPC);
    shell.click_starting("Things to check · ");
    shell.expect_bounds(&row, "the held NPC keeps its row");
    shell.capture("world-held-npc__02-held-npc-row-over-problems__1200x800");
    shell.click_starting("Wren · ");
    let bounds = shell.expect_bounds(&row, "the held NPC keeps its row");
    let mut start = |words: &str| {
        shell
            .unique_text(|text, area| text == words && bounds.contains(&area.center()))
            .unwrap()
            .1
            .left()
    };
    assert!(
        start(crate::world::UNSAVED_NPC) < start(&name),
        "the status introduces the draft"
    );
    shell.expect_no_target("Save NPC", "the note took the pane");
    shell.capture("world-held-npc__03-held-npc-row-over-note__1200x800");
    shell.click_through(&["New ▾", "Generate NPC"]);
    assert!(shell.shows_text("Save or discard this NPC to generate another."));
    assert_eq!(
        shell.read_app(|app| app.world_page.held_npc().map(str::to_owned)),
        Some(name.clone())
    );
    shell.click("Discard");
    assert!(shell.read_app(|app| app.world_page.held_npc().is_none()));
    let undo = undo_words(crate::design::outcome::Verb::Discard, &name);
    shell.expect_bounds(&undo, &format!("Discard has {undo:?}"));
    shell.capture("world-held-npc__04-held-npc-discarded__1200x800");
    // Back to the note that is still open only shows the page: the Undo stays.
    shell.click("Timeline");
    shell.press("alt-left");
    assert_eq!(shell.page(), crate::Page::World);
    shell.click(&undo);
    assert_eq!(
        shell.read_app(|app| app.world_page.held_npc().map(str::to_owned)),
        Some(name),
        "Undo brings the same NPC back"
    );
    // The DM names the NPC before Save. A name another note has keeps the card, and says what
    // to change; another name saves.
    if !shell.has_target("Save NPC") {
        shell.click("Show");
    }
    let save_at = shell.expect_unclipped("Save NPC").center();
    shell.replace_in("NPC name", "Wren");
    shell.settle();
    assert!(
        shell.has_text(|text| text.contains("Wren.md already exists")),
        "a known clash appears while typing"
    );
    shell.press("enter");
    shell.settle();
    assert_eq!(
        shell.expect_unclipped("Save NPC").center(),
        save_at,
        "the name warning keeps Save in place"
    );
    assert_eq!(
        shell.read_app(|app| app.world_page.held_npc().map(str::to_owned)),
        Some("Wren".to_owned()),
        "a name clash keeps the NPC"
    );
    assert!(
        shell.read_app(|app| app
            .world_page
            .error_words()
            .is_some_and(|(words, _)| words.contains("Change the name"))),
        "the clash says what to change"
    );
    shell.expect_bounds("Save NPC", "the card stays");
    shell.capture("world-held-npc__05-name-clash__1200x800");
    // Each part has its own Reroll (#1104): it rolls that part again, and the DM's name and the
    // other parts stay. Tab from the name reaches each Reroll, and Space rolls it.
    let held = |shell: &mut Shell| {
        shell
            .read(|root| {
                let index = root.app.lookup.index()?;
                root.app.world_page.card(&index).map(|card| card.npc)
            })
            .expect("the held NPC")
    };
    let rolled_until = |shell: &mut Shell, at: usize, press: &dyn Fn(&mut Shell)| {
        let before = held(shell);
        for _ in 0..16 {
            press(shell);
            if held(shell).attributes[at] != before.attributes[at] {
                break;
            }
        }
        (before, held(shell))
    };
    let (before, after) = rolled_until(&mut shell, 1, &|shell| shell.click("Reroll manner"));
    assert_ne!(after.attributes[1], before.attributes[1], "Reroll manner");
    assert_eq!(
        (&after.name, &after.attributes[0], &after.attributes[2]),
        (&before.name, &before.attributes[0], &before.attributes[2]),
        "the name and the other parts stay"
    );
    assert!(
        shell.read_app(|app| app
            .world_page
            .error_words()
            .is_some_and(|(words, _)| words.contains("Wren.md already exists"))),
        "a change of manner does not free the file"
    );
    assert!(!shell.has_text(|words| words.starts_with("Will save ")));
    shell.capture("world-held-npc__06-part-rerolled__1200x800");
    shell.click("NPC name");
    shell.press("end");
    shell.insert_text("?");
    assert!(
        shell.read_app(|app| app.world_page.error_words().is_some()),
        "same file name"
    );
    shell.replace_in("NPC name", "Wren Hall");
    assert!(
        shell.read_app(|app| app.world_page.error_words().is_none()),
        "a new file name"
    );
    shell.replace_in("NPC name", "Wren");
    shell.replace_in("NPC want", "To find the lost bell");
    shell.click("NPC name");
    for _ in 0..7 {
        shell.press("tab");
    }
    let (before, after) = rolled_until(&mut shell, 2, &|shell| shell.press("space"));
    assert_ne!(
        after.attributes[2], before.attributes[2],
        "Space on Reroll want"
    );
    assert_eq!(
        (&after.name, &after.attributes[..2]),
        (&before.name, &before.attributes[..2]),
        "the keyboard's reroll keeps the other parts"
    );
    shell.click_starting("Ilsa · ");
    shell.click("Show");
    shell.click(crate::gui::kit::npc_card::UNDO_REROLL);
    assert_eq!(held(&mut shell), before, "Show keeps the previous Want");
    // Reroll all replaces the whole NPC; `Undo reroll all` brings back the one from before,
    // once, and the next change of the card takes the Undo away.
    let undo = crate::gui::kit::npc_card::UNDO_REROLL;
    let before = held(&mut shell);
    shell.click("Reroll all");
    shell.click(undo);
    assert_eq!(
        held(&mut shell),
        before,
        "Undo reroll all brings the NPC back"
    );
    shell.expect_no_target(undo, "the Undo is used up");
    shell.click("Reroll all");
    shell.replace_in("NPC manner", "Always whistles");
    shell.expect_no_target(undo, "an edit ends the previous Undo");
    let custom = held(&mut shell);
    shell.click("Reroll manner");
    assert_ne!(held(&mut shell), custom);
    shell.click(undo);
    assert_eq!(held(&mut shell), custom);
    shell.expect_no_target(undo, "a single reroll has just one Undo");
    assert_eq!(held(&mut shell).attributes[1], "Always whistles");
    shell.replace_in("NPC name", "Wren Hallow");
    let saved = held(&mut shell);
    shell.press("ctrl-s");
    assert!(
        shell.campaign().path.join("People/Wren Hallow.md").exists(),
        "Save NPC writes the DM's name"
    );
    shell.settle();
    let undo = undo_words(crate::design::outcome::Verb::Create, "Wren Hallow");
    shell.expect_unclipped(&undo);
    shell.capture("world-held-npc__07-saved__1200x800");
    shell.click(&undo);
    assert!(!shell.campaign().path.join("People/Wren Hallow.md").exists());
    assert_eq!(held(&mut shell), saved);
    shell.expect_no_target(&undo, "one Undo restores the card");
    shell.capture("world-held-npc__08-restored__1200x800");
    shell.click("NPC manner");
    shell.press("enter");
    shell.settle();
    assert!(shell.campaign().path.join("People/Wren Hallow.md").exists());
    shell.click_through(&["New ▾", "Generate NPC"]);
    shell.replace_in("NPC name", "A newer card");
    let newer = held(&mut shell);
    look_up(&mut shell, "Wren Hallow");
    let wren_id = shell.read_app(|app| app.lookup.current_id().unwrap());
    let wren = shell.campaign().path.join("People/Wren Hallow.md");
    let written = std::fs::read(&wren).unwrap();
    shell.click(&undo);
    assert_eq!(
        std::fs::read(&wren).ok(),
        Some(written),
        "World needs room to restore Wren"
    );
    assert_eq!(held(&mut shell), newer);
    shell.click_through(&["Clear", "Generate NPC"]);
    let lookup = shell.read_app(|app| app.lookup.generated_name().unwrap().to_owned());
    shell.click_through(&["Close Lookup", "Library", "Unsaved NPC"]);
    shell.expect_unclipped("A newer card · World");
    shell.click(&format!("{lookup} · Lookup"));
    assert!(shell.lookup_open());
    shell.expect_unclipped("id:lookup-save-npc");
    shell.click_through(&["Close Lookup", "Unsaved NPC", "A newer card · World"]);
    assert_eq!(shell.page(), crate::Page::World);
    shell.expect_unclipped("Save NPC");
    shell.click("Save NPC");
    shell.update_app(|app| app.world_page.press_note(wren_id));
    shell.click(&undo);
    assert!(!wren.exists(), "saving the newer card frees World’s slot");
    assert_eq!(held(&mut shell), saved, "retry restores Wren’s edited card");
}

/// A new note opens in the body. A status edit leaves the Log alone, and a disk edit under a
/// changed status waits for the DM to choose between the two versions.
#[test]
fn world_edit_round_trip() {
    let mut shell = world("world-edit-round-trip", default_size());
    shell.click_starting("Setting · ");
    assert!(shell.has_target("Edit in Obsidian"));
    let original = "A cold war around an inner sea.";
    assert!(shell.has_text(|words| words.contains(original)));
    shell.capture("world-edit-round-trip__01-before-disk-edit__1200x800");
    let setting = shell.campaign().path.join("Setting.md");
    let edited = "# Setting\n\nThe cold war ended this morning.\n";
    std::fs::write(&setting, edited).unwrap();
    shell.reload_index(None);
    let id = note_id(&mut shell, "Setting");
    assert!(
        shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            index.items[index.position(id).unwrap()]
                .entry
                .body
                .contains("The cold war ended this morning.")
        }),
        "the note is read again"
    );
    assert_eq!(shell.selected_world_note(), Some(id));
    assert_eq!(
        std::fs::read_to_string(&setting).unwrap(),
        edited,
        "reading writes nothing"
    );
    // The index and the open editor follow outside changes separately.
    shell.update_app(|app| app.world_page.reader.texts().check_next_poll());
    assert!(shell.has_text(|words| words.contains("The cold war ended this morning.")));
    assert!(!shell.has_text(|words| words.contains(original)));
    shell.capture("world-edit-round-trip__02-after-disk-edit__1200x800");
    shell.click_through(&["New ▾", "Note…"]);
    shell.type_text("Ashfall Faction");
    shell.click("Type (optional)");
    // The DM's words become the stored type in lower case, and Enter in Type creates the note.
    shell.type_text(" Faction ");
    shell.press("enter");
    let path = shell.campaign().path.join("Factions/Ashfall Faction.md");
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("type: faction"),
        "New Note takes an optional World type"
    );
    shell.reload_index(None);
    let faction = note_id(&mut shell, "Ashfall Faction");
    assert_eq!(shell.selected_world_note(), Some(faction));
    shell.capture("world-edit-round-trip__03-new-faction-note__1200x800");
    assert!(
        shell.update(|root, window, cx| root
            .pages
            .world
            .jump
            .writing(window, cx)
            .is_some_and(|(_, id)| id == faction)),
        "The new note takes the keyboard"
    );
    shell.expect_no_target("Write", "The body already has the caret");
    shell.press("escape");
    shell.expect_no_target("Write", "Text keeps its place when the caret leaves");
    shell.click("Text");
    assert!(shell.read_window(|window, _| crate::gui::kit::field::typing(window)));
    shell.press("escape");
    shell.expect_no_target("Edit Ashfall Faction", "One place to change each field");
    shell.click("Change Status");
    let editing = |shell: &mut Shell| shell.read_app(|app| app.world_page.reader.has_open_fields());
    assert!(editing(&mut shell));
    shell.press("ctrl-s");
    assert!(editing(&mut shell), "Ctrl+S keeps a clean field open");
    // The probe reports the inside of a button's border. Enabling this save
    // replaces its border with a primary fill. Compare the outer corners.
    let save = shell
        .expect_unclipped("Save status")
        .dilate(crate::gui::theme::HAIRLINE_WIDTH)
        .top_right();
    shell.type_text("ready");
    shell.capture("world-edit-round-trip__04-world-edit-without-run__1200x800");
    assert_eq!(
        shell.expect_unclipped("primary:Save status").top_right(),
        save,
        "Typing keeps Save status in place"
    );
    shell.press("ctrl-s");
    assert!(
        std::fs::read_to_string(&path).unwrap().contains("ready"),
        "Ctrl+S saves the status"
    );
    shell.reload_index(None);
    assert!(!editing(&mut shell));
    let status = shell.expect_unclipped("Change Status");
    shell.pointer_batch(vec![crate::gui::harness::pointer::hover(status.center())]);
    // The kit probes a button's painted label and its accessible name separately.
    assert_eq!(
        shell.expect_unclipped("Change"),
        status,
        "Status keeps its visible Change button on hover"
    );
    assert!(!shell.shows_text(crate::gui::icons::EDIT));
    shell.capture("world-edit-round-trip__05-status-hover__1200x800");
    shell.click("Change Status");
    shell.press("enter");
    assert!(!editing(&mut shell), "Enter closes an unchanged field");
    shell.type_in("Add to Log", "A waiting line");
    shell.click("Change Status");
    shell.press("escape");
    assert!(!editing(&mut shell), "Escape closes a clean field");
    shell.type_text("!");
    shell.press("ctrl-a ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some("A waiting line!"));
    shell.expect_unclipped("Undo change to Status");
    shell.click_through(&["Change Status", "Cancel status"]);
    assert!(!editing(&mut shell));
    shell.expect_unclipped("Undo change to Status");
    shell.click("Change Status");
    shell.press("end");
    shell.type_text(" now");
    shell.expect_unclipped("Log line for Ashfall Faction");
    shell.click("Save status");
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(saved.contains("ready now") && !saved.contains("A waiting line"));
    shell.reload_index(None);
    assert!(!editing(&mut shell));
    shell.click("Change Status");
    shell.press("end");
    shell.type_text(" too");
    shell.press("ctrl-s");
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(saved.contains("ready now too") && !saved.contains("A waiting line"));
    shell.reload_index(None);
    assert!(!editing(&mut shell));
    shell.click("Change Status");
    shell.press("end");
    shell.type_text(" later");
    let baseline = std::fs::read_to_string(&path).unwrap();
    let outside = baseline.replace("ready now too", "fled");
    assert_ne!(outside, baseline, "the status is changed on disk");
    std::fs::write(&path, &outside).unwrap();
    shell.reload_index(None);
    shell.press("ctrl-s");
    shell.expect_bounds("Use disk version", "a disk edit waits for the DM's choice");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        outside,
        "nothing written"
    );
    // The two choices have no default. Ctrl+S writes nothing even if the file returns to
    // the bytes the DM first read.
    std::fs::write(&path, &baseline).unwrap();
    shell.press("ctrl-s");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        baseline,
        "Ctrl+S writes nothing under the choices"
    );
    shell.expect_bounds(
        "Use disk version",
        "the choices stay until the DM picks one",
    );
    std::fs::write(&path, &outside).unwrap();
    shell.click("Use disk version");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        outside,
        "Reload writes nothing"
    );
    assert!(!shell.has_target("Use disk version"));
    let undo = |name| undo_words(crate::design::outcome::Verb::Reload, name);
    shell.reload_index(Some(faction));
    shell.expect_no_target(
        "Change Home base",
        "a faction has no empty Home base action",
    );
    shell.click("Change Place");
    shell.press("escape");
    shell.expect_unclipped(&undo("Ashfall Faction"));
    // A second note's reload keeps the first note's draft and its Undo.
    let other = entry(&mut shell, "NPCs/Ash.md", "Ash", "npc", "  status: awake\n");
    shell.reload_index(Some(other));
    shell.update_app(|app| app.world_page.press_note(other));
    shell.type_in("Change Status", "gone");
    let other_path = shell.campaign().path.join("NPCs/Ash.md");
    let sleeping = std::fs::read_to_string(&other_path)
        .unwrap()
        .replace("awake", "asleep");
    std::fs::write(&other_path, &sleeping).unwrap();
    shell.press("ctrl-s");
    shell.click("Use disk version");
    shell.expect_unclipped(&undo("Ash"));
    shell.update_app(|app| app.world_page.press_note(faction));
    shell.click(&undo("Ashfall Faction"));
    assert!(shell.shows_text("ready now too later"));
    shell.click("Apply draft");
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("ready now too later")
    );
    shell.reload_index(Some(other));
    shell.update_app(|app| app.world_page.press_note(other));
    shell.expect_unclipped(&undo("Ash"));
    assert_eq!(std::fs::read_to_string(&other_path).unwrap(), sleeping);
    shell.update_app(|app| app.world_page.press_note(faction));
    // A file removed under a changed status stays deleted. The words remain in the field.
    shell.reload_index(None);
    shell.type_in("Change Status", "gone");
    std::fs::remove_file(&path).unwrap();
    shell.press("ctrl-s");
    assert!(!path.exists(), "Ctrl+S makes no file where the note went");
    assert!(shell.read_app(|app| {
        app.world_page
            .reader
            .field_words(crate::world::InlineField::Status)
            == Some("gone")
    }));
}

/// One note with both links and empty fields. Width helps World up to the reader's
/// measure. A taller pane shows more prose in both readers.
#[test]
fn inline_world_fields_layout() {
    use crate::gui::{kit, theme::Type};

    for (scenario, lookup) in [("world-fields", false), ("lookup-world-fields", true)] {
        let views = crate::gui::harness::layout(
            scenario,
            Seed::Campaign,
            |shell| {
                let mut body = String::new();
                for n in 1..=70 {
                    body.push_str(&format!("Watch {n} · On the bridge.\n\n"));
                }
                entry(
                    shell,
                    "Locations/North Gate.md",
                    "North Gate",
                    "location",
                    "",
                );
                let id = flat_entry(
                    shell,
                    "NPCs/Reed.md",
                    "Reed",
                    "splat_type: npc\nsplat_in: '[[North Gate]]'\nsplat_status: awake",
                    &body,
                );
                shell.show_page(Page::World);
                shell.reload_index(Some(id));
                if lookup {
                    shell.update_and_notify(|root| root.app.lookup.open_id(id));
                } else {
                    shell.update_app(|app| app.world_page.press_note(id));
                    let toggle = shell.expect_unclipped("Collapse North Gate");
                    shell.pointer_batch(vec![crate::gui::harness::pointer::hover(toggle.center())]);
                }
            },
            |shell| {
                shell.expect_no_target("Edit Reed", "Each field is already available");
                let clean = shell.expect_unclipped("Reed · awake").size.height;
                let home = shell.expect_unclipped("Change Home base");
                let group = shell.expect_unclipped("Change Part of");
                let status = shell.expect_unclipped("Change Status");
                assert!(status.top() < home.top());
                assert!(home.right() <= group.left() || home.bottom() <= group.top());
                let rows = shell
                    .visible_words()
                    .filter(|words| words.starts_with("Watch "))
                    .count();
                let size = shell.size();
                let (w, h) = (f32::from(size.width), f32::from(size.height));
                let extra = shell.expect_unclipped("Add field");
                assert!(group.right() <= extra.left() || group.bottom() <= extra.top());
                shell.click("Add field");
                shell.expect_unclipped(Query::menu("Edit text fields"));
                shell.expect_unclipped(Query::menu("Occupation"));
                shell.expect_unclipped(Query::menu("Disposition toward party"));
                let picture = shell.capture_pixels(&format!("{scenario}__add-field__{w}x{h}"));
                let scroll = shell
                    .read_window(crate::gui::kit::menu::layer_scroll)
                    .unwrap();
                shell.expect_layer_thumb(&picture, &scroll);
                shell.press("end");
                let last = shell.expect_unclipped(Query::menu("Relationships"));
                assert!(
                    last.right() <= scroll.bounds().right() - crate::gui::theme::SCROLL_BAR_WIDTH,
                    "the last choice stays clear of the menu scroll bar"
                );
                shell.click(Query::menu("Visibility"));
                for choice in crate::world::VISIBILITY {
                    shell.expect_unclipped(Query::menu(choice));
                }
                shell.click(Query::menu("Known to party"));
                shell.reload_index(None);
                shell.expect_unclipped("Change Visibility");
                assert!(shell.shows_text("Known to party"));
                shell.choose_menu("Add field", "Edit text fields");
                let occupation = shell.expect_unclipped("Save occupation");
                let species = shell.expect_unclipped("Save species");
                assert!(
                    occupation.bottom() <= species.top(),
                    "Each editor stays in its row"
                );
                shell.capture(&format!("{scenario}__edit-fields__{w}x{h}"));
                let editors = shell.whole_rows(if lookup {
                    "lookup-world-save-field-"
                } else {
                    "world-save-field-"
                });
                assert!(editors >= 2, "Occupation and Species are both visible");
                let work = editors
                    + shell
                        .visible_words()
                        .filter(|line| line.starts_with("Watch "))
                        .count();
                shell.type_text("Boatman");
                shell.press("enter");
                shell.type_text("Elf");
                shell.press("ctrl-s");
                let saved =
                    std::fs::read_to_string(shell.campaign().path.join("NPCs/Reed.md")).unwrap();
                assert!(
                    saved.contains("splat_occupation: Boatman")
                        && saved.contains("splat_species: Elf"),
                    "{saved}"
                );
                let saved = {
                    let campaign = shell.campaign();
                    let file = campaign.path.join("NPCs/Reed.md");
                    shell.reload_index(None);
                    shell.choose_menu("Add field", "Edit text fields");
                    shell.replace_in("Occupation", "Pilot");
                    shell.replace_in("Species", "Halflng");
                    shell.press("left left");
                    std::fs::write(&file, saved.replace("Boatman", "Sailor")).unwrap();
                    shell.update_and_notify(|root| {
                        let index = root.app.lookup.index().unwrap();
                        let reader = if lookup {
                            &mut root.app.lookup.reader
                        } else {
                            &mut root.app.world_page.reader
                        };
                        let _ = reader.save_fields_due(
                            reader.next_field_save().unwrap(),
                            &index,
                            &campaign,
                        );
                    });
                    shell.settle();
                    shell.insert_text("i");
                    shell.settle();
                    shell.capture(&format!("{scenario}__conflict__{w}x{h}"));
                    // The text probe keeps the original words even when the row shows “R…”.
                    // Check the space actually painted before the draft mark in this row.
                    let row = (
                        "world-note",
                        splat::character::stable_id("NPCs/Reed.md").as_u128() as u64,
                    );
                    let mark = shell.expect_unclipped(Query::under(row, "Unsaved"));
                    let title = if lookup { Type::Body } else { Type::Strong };
                    for (words, ty) in [("Reed", title), ("awake", Type::Small)] {
                        let seen = shell.expect_text(Query::under(row, words));
                        let need = shell
                            .read_window(|window, _| kit::measure::exact_width(window, ty, words));
                        assert!(
                            seen.size.width + px(1.) >= need && seen.left() + need <= mark.left(),
                            "{words} needs {need:?} in {seen:?} before {mark:?}"
                        );
                    }
                    assert_eq!(
                        shell.expect_unclipped("Reed · awake").size.height,
                        clean,
                        "the draft mark keeps the row height"
                    );
                    let words = shell.read_app(|app| {
                        let reader = if lookup {
                            &app.lookup.reader
                        } else {
                            &app.world_page.reader
                        };
                        reader
                            .field_words(crate::world::InlineField::Species)
                            .map(str::to_owned)
                    });
                    assert_eq!(
                        words.as_deref(),
                        Some("Halfling"),
                        "the timer leaves the Species caret in place"
                    );
                    let review = shell.scroll_into_view("Overwrite with my draft");
                    shell.click_at(review);
                    // The review has closed. Scroll inside the reader even if the
                    // field moved above the narrow Lookup panel’s top edge.
                    shell.scroll(
                        review,
                        gpui::ScrollDelta::Pixels(gpui::point(px(0.), size.height)),
                        gpui::Modifiers::default(),
                    );
                    shell.click("Save species");
                    shell.settle();
                    let result = std::fs::read_to_string(&file).unwrap();
                    assert!(
                        result.contains("splat_occupation: Pilot"),
                        "the reviewed value was saved"
                    );
                    assert!(
                        result.contains("splat_species: Halfling"),
                        "the second field was saved"
                    );
                    result
                };
                // Keep the two-note layout above. Load the remaining examples with
                // the saved text fields in one read of the campaign.
                let story = entry(
                    shell,
                    "Storylines/The seal.md",
                    "The seal",
                    "storyline",
                    "  status: resolved\n",
                );
                let body = (1..=70)
                    .map(|n| format!("Day {n} · On the bridge.\n\n"))
                    .collect::<String>();
                let event = flat_entry(
                    shell,
                    "Events/The siege.md",
                    "The siege",
                    "splat_type: event\nsplat_when: 12 years ago\nsplat_until: 10 years ago",
                    &body,
                );
                image::RgbImage::from_fn(64, 64, |x, y| {
                    if x.abs_diff(32) + y.abs_diff(32) < 24 {
                        image::Rgb([230, 180, 90])
                    } else {
                        image::Rgb([48, 56, 80])
                    }
                })
                .save(shell.campaign().path.join("Watch.png"))
                .unwrap();
                let watch = flat_entry(
                    shell,
                    "Organizations/Bridge Watch.md",
                    "Bridge Watch",
                    "splat_type: organization\nsplat_leader: '[[Reed]]'\nsplat_image: '[[Watch.png]]'\nsplat_disposition: Wary",
                    "The watch keeps the bridge safe.\n",
                );
                flat_entry(
                    shell,
                    "Locations/East Bridge.md",
                    "East Bridge",
                    "splat_type: location\nsplat_controlled_by: '[[Bridge Watch]]'",
                    "A stone bridge.\n",
                );
                shell.reload_index(Some(watch));
                shell.read_app(|app| {
                    let index = app.lookup.index().unwrap();
                    for id in [story, event] {
                        assert!(
                            index.position(id).is_some(),
                            "{id} loaded with the organization"
                        );
                    }
                });
                let open = |shell: &mut Shell, id| {
                    if lookup {
                        shell.update_and_notify(|root| root.app.lookup.open_id(id));
                    } else {
                        shell.update_app(|app| app.world_page.press_note(id));
                    }
                };
                // The saved spelling is narrower than the displayed stage.
                open(shell, story);
                shell.capture(&format!("{scenario}__story-status__{w}x{h}"));
                assert!(
                    shell
                        .text_bounds(|words| words == "Resolved")
                        .is_some_and(
                            |status| status.size.height == crate::gui::theme::Type::Body.line_px()
                        ),
                    "{scenario} keeps the displayed story status on one line"
                );
                let story_file = shell.campaign().path.join("Storylines/The seal.md");
                let before = std::fs::read(&story_file).unwrap();
                shell.click("Change type");
                shell.click("Make NPC…");
                shell.expect_unclipped("Keep current type");
                shell.expect_unclipped(Query::menu("Make NPC"));
                shell.capture(&format!("{scenario}__type-preview__{w}x{h}"));
                shell.press("enter");
                assert_eq!(std::fs::read(&story_file).unwrap(), before);
                if !lookup && shell.size() == default_size() {
                    shell.choose_menu("Make NPC…", "Make NPC");
                    shell.reload_index(Some(story));
                    assert!(
                        std::fs::read_to_string(&story_file)
                            .unwrap()
                            .contains("splat_type: npc")
                    );
                    shell.click(&undo_words(crate::design::outcome::Verb::Change, "Type"));
                    shell.reload_index(Some(story));
                    assert_eq!(std::fs::read(&story_file).unwrap(), before);
                }
                open(shell, event);
                let start = shell.expect_unclipped("Change When");
                let end = shell.expect_unclipped("Change Until");
                assert!(
                    start.bottom() <= end.top(),
                    "both event dates have their own row"
                );
                shell.capture(&format!("{scenario}__event-dates__{w}x{h}"));
                let days = shell
                    .visible_words()
                    .filter(|line| line.starts_with("Day "))
                    .count();
                open(shell, watch);
                shell.expect_unclipped("Change Emblem");
                shell.expect_unclipped("Change Disposition toward party");
                assert!(shell.shows_text("Watch.png"));
                shell.expect_bounds(
                    Query::link("East Bridge"),
                    "the location names its controller",
                );
                shell.capture(&format!("{scenario}__organization__{w}x{h}"));
                shell.click("Watch.png");
                let image = crate::gui::kit::markdown::FULL_SIZE;
                let fit = shell.expect_unclipped(image);
                shell.capture(&format!("{scenario}__fit__{w}x{h}"));
                shell.click("Zoom in");
                let zoom = shell.expect_bounds(image, "the emblem stays open").size;
                shell.capture(&format!("{scenario}__emblem__{w}x{h}"));
                shell.press("escape enter");
                assert!(
                    zoom.width > fit.size.width && shell.expect_unclipped(image) == fit,
                    "the emblem reopens at Fit from its keyboard stop"
                );
                shell.press("escape");
                assert!(shell.shows_text("Disposition"));
                shell.click("Change Disposition toward party");
                let field = shell.expect_unclipped("Disposition toward party");
                let emblem = shell
                    .expect_bounds("Change Emblem", "the next property stays after the editor");
                assert!(field.top() < emblem.top());
                shell.press("escape");
                shell.expect_unclipped("Change Disposition toward party");
                // Leave room for the whole picker, including when its middle
                // is just inside the bottom edge of the short reader.
                let at = shell.scroll_into_view("Add member");
                shell.scroll(
                    at,
                    gpui::ScrollDelta::Lines(gpui::point(0., -3.)),
                    gpui::Modifiers::default(),
                );
                shell.expect_unclipped("Add member");
                shell.type_in("Add member", "Reed");
                shell.expect_unclipped("Find an NPC");
                shell.capture(&format!("{scenario}__add-member__{w}x{h}"));
                shell.press("enter");
                let member_path = shell.campaign().path.join("NPCs/Reed.md");
                let joined = std::fs::read_to_string(&member_path).unwrap();
                assert!(
                    joined.contains("splat_part_of") && joined.contains("[[Bridge Watch]]"),
                    "{joined}"
                );
                shell.reload_index(Some(watch));
                if !lookup {
                    assert_eq!(shell.selected_world_note(), Some(watch));
                } else {
                    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Bridge Watch"));
                }
                shell.click(&undo_words(crate::design::outcome::Verb::Add, "member"));
                assert_eq!(std::fs::read_to_string(member_path).unwrap(), saved);
                shell.reload_index(Some(watch));
                shell.type_in("Change Leader", "Nerava");
                shell.expect_unclipped("Create NPC “Nerava” · NPCs/Nerava.md");
                shell.click("Create by type…");
                shell.expect_unclipped(Query::menu("Organization"));
                shell.capture(&format!("{scenario}__relationship-types__{w}x{h}"));
                shell.click(Query::menu("NPC"));
                let at = shell.scroll_into_view("Create and link");
                shell.scroll(
                    at,
                    gpui::ScrollDelta::Lines(gpui::point(0., -2.)),
                    gpui::Modifiers::default(),
                );
                shell.expect_unclipped("Create and link");
                shell.capture(&format!("{scenario}__relationship-preview__{w}x{h}"));
                shell.click("Create and link");
                let npc = shell.campaign().path.join("NPCs/Nerava.md");
                assert!(npc.exists());
                let guild = shell.campaign().path.join("Organizations/Bridge Watch.md");
                let linked = std::fs::read_to_string(&guild).unwrap();
                assert!(linked.contains("[[Nerava]]"));
                let undo = undo_words(crate::design::outcome::Verb::Change, "Leader");
                if shell.size() == default_size() {
                    let root = shell.campaign().path;
                    let saved = std::fs::read_to_string(&npc).unwrap();
                    let mut blocked = |by: &str| {
                        shell.click(&undo);
                        shell.settle();
                        assert!(
                            shell.has_text(|line| line.contains(by)),
                            "Undo names {by} in the reader"
                        );
                        assert_eq!(
                            std::fs::read_to_string(&npc).as_deref().ok(),
                            Some(saved.as_str()),
                            "{by} needs Nerava, lookup={lookup}"
                        );
                        assert_eq!(
                            std::fs::read_to_string(&guild).unwrap(),
                            linked,
                            "{by} blocks the whole Undo, lookup={lookup}"
                        );
                    };
                    let mut board = crate::canvas::Board::create(&root, "Watch").unwrap();
                    let card = board.add("NPCs/Nerava.md", None, 20, 40, 240, 280).unwrap();
                    blocked("Watch.canvas");
                    board.remove_card(&card).unwrap();
                    let other = root.join("Duty.md");
                    std::fs::write(&other, "Ask [[Nerava]].").unwrap();
                    blocked("Duty.md");
                    std::fs::write(other, "No captain yet.").unwrap();
                }
                shell.click(&undo);
                assert!(!npc.exists(), "retry removes Nerava, lookup={lookup}");
                (home.size.width, rows, days, work, clean)
            },
        );
        if lookup {
            assert!(
                views.desktop.4 < views.narrow.4 && views.full_4k.4 == views.desktop.4,
                "a wider outline fits Reed and the status on one line: {views:?}"
            );
        }
        assert!(
            views.narrow.2 > views.minimum.2
                && views.desktop.2 > views.compact.2
                && views.tall.2 > views.desktop.2
                && views.full_4k.2 >= views.tall.2,
            "{scenario} shows more of the event: {views:?}"
        );
        assert!(
            views.narrow.1 > views.minimum.1
                && views.desktop.1 > views.compact.1
                && views.tall.1 > views.desktop.1
                && views.full_4k.1 >= views.tall.1,
            "{scenario} shows more of the note: {views:?}"
        );
        assert!(
            views.desktop.0 >= views.narrow.0 && views.full_4k.0 >= views.tall.0,
            "{scenario} keeps the field width: {views:?}"
        );
        assert!(
            views.narrow.3 > views.minimum.3
                && views.desktop.3 > views.compact.3
                && views.tall.3 > views.desktop.3
                && views.full_4k.3 >= views.tall.3,
            "{scenario} shows more fields and then more of the note below them: {views:?}"
        );
    }
}

/// A long plain note uses the reader's width and shows more of the route in a taller pane.
#[test]
fn plain_world_editor_layout() {
    let views = crate::gui::harness::layout(
        "world-plain-editor",
        Seed::World,
        |shell| {
            let mut route = String::from(
                "---\ntags: [travel]\n---\n# Coast road\n\n## The crossing\n\nMeet **the ferryman** at dawn.\n\nThe tide covers the path by noon. Follow the white stones along the cliffs until you see the watchtower above the old harbour.\n\n",
            );
            for n in 1..=70 {
                route.push_str(&format!(
                    "Mile {n} · Follow the river to the next marker.\n\n"
                ));
            }
            std::fs::write(shell.campaign().path.join("Coast road.md"), route).unwrap();
            shell.show_page(Page::World);
            let id = crate::world::note_id("Coast road.md");
            shell.reload_index(Some(id));
            shell.update_app(move |app| app.world_page.press_note(id));
        },
        |shell| {
            let editor = shell.expect_bounds("Text", "plain World editor");
            let size = shell.size();
            if size.width >= px(1920.) {
                let prose = shell
                    .text_bounds(|line| line.starts_with("The tide"))
                    .expect("the route");
                assert!(
                    prose.size.width > crate::gui::theme::READER_MEASURE,
                    "the words use the editor's width"
                );
            }
            let rows = shell
                .visible_words()
                .filter(|words| words.starts_with("Mile "))
                .count();
            shell.press("ctrl-k");
            let divider = shell.expect_unclipped("Resize Lookup column");
            let beside = shell.expect_bounds("Text", "the editor beside Lookup");
            let gap = divider.left() - beside.right();
            assert!(
                gap > px(0.) && gap <= crate::gui::theme::L * 2.,
                "the editor reaches Lookup: {gap:?}"
            );
            shell.capture(&format!(
                "world-plain-editor__lookup__{}x{}",
                f32::from(size.width),
                f32::from(size.height)
            ));
            if size.width == px(1920.) {
                let from = divider.center();
                shell.drag(from, gpui::point(from.x - px(64.), from.y));
                let resized = shell.expect_bounds("Text", "the editor follows the shared splitter");
                assert_eq!(resized.right(), beside.right() - px(64.));
            }
            shell.click("Close Lookup");
            shell.click_starting("Setting · ");
            shell.click("Give this note a type");
            let label = format!("{}x{}", f32::from(size.width), f32::from(size.height));
            for action in ["Make organization…", "Make event…", "Make storyline…"] {
                shell.expect_unclipped(action);
            }
            shell.capture(&format!("world-plain-editor__give-type__{label}"));
            shell.click("New ▾");
            for choice in ["Organization…", "Event…", "Generate NPC"] {
                shell.expect_unclipped(choice);
            }
            shell.capture(&format!("world-plain-editor__new-menu__{label}"));
            (editor.size.width, rows)
        },
    );
    assert!(
        views.minimum.1 > 0
            && views.narrow.1 > views.minimum.1
            && views.desktop.1 > views.compact.1
            && views.tall.1 > views.desktop.1
            && views.full_4k.1 >= views.tall.1,
        "more of the route: {views:?}"
    );
    assert!(
        views.desktop.0 > views.narrow.0 && views.full_4k.0 > views.tall.0,
        "more room to write: {views:?}"
    );
}

/// A world entry's text is written where it is read (`world::texts`, `NoteEditor` in the reader):
/// a walk changes no byte; typed words stay in the draft until Ctrl+S, `Edit in Obsidian` or
/// leaving the note saves them, and only the text's bytes change; Escape leaves the text; a file
/// changed on disk under unsaved words waits for the DM's choice (Overwrite with its Undo,
/// Reload with its Undo); Ctrl+Z steps through typing only, and an act's write ends that
/// history; the Undo of an act keeps typed words, an unrelated note's words stay, and the act's
/// note shows its file's words again; the Status field leaves the editor open; a quiet frame gives the
/// text area no words and splits nothing (scenario `world-text`).
#[test]
fn world_text_conflict_layout() {
    let sizes = crate::gui::harness::layout(
        "world-text-conflict",
        Seed::World,
        |shell| {
            shell.show_page(Page::World);
            shell.expect_index();
            let id = entry(shell, "NPCs/Iselle.md", "Iselle", "npc", "");
            shell.reload_index(Some(id));
            shell.update_app(|app| app.world_page.press_note(id));
            shell.click("Text");
            shell.press("ctrl-end");
            shell.insert_text(" Mine.");
            let path = shell.campaign().path.join("NPCs/Iselle.md");
            let saved = std::fs::read_to_string(&path).unwrap();
            std::fs::write(path, format!("{saved}\nTheirs.\n")).unwrap();
            shell.press("ctrl-s");
        },
        |shell| {
            let copy = shell.expect_unclipped("Copy my draft");
            shell.expect_unclipped("Use disk version");
            let overwrite = shell.expect_unclipped("Overwrite with my draft");
            shell.expect_unclipped("Text");
            shell.expect_no_target("In the file now", "comparison opens only on request");
            let compare = shell.expect_unclipped("Compare changes");
            assert!(
                compare.bottom() <= overwrite.top() || compare.right() <= overwrite.left(),
                "offer comparison before replacing the file"
            );
            shell.click("Compare changes");
            shell.expect_unclipped("Hide comparison");
            shell.expect_unclipped("In the file now");
            let size = shell.size();
            shell.capture(&format!(
                "world-text-conflict__compare__{}x{}",
                f32::from(size.width),
                f32::from(size.height)
            ));
            shell.click("Hide comparison");
            shell.click_through(&["More actions for Iselle", "Edit in Obsidian"]);
            shell.settle();
            assert!(
                shell.shows_text("Splat kept your draft because the file changed outside Splat."),
                "Edit reports a conflict without overwriting it"
            );
            shell.expect_unclipped("Dismiss file warning");
            let size = shell.size();
            shell.capture(&format!(
                "world-text-conflict__obsidian__{}x{}",
                f32::from(size.width),
                f32::from(size.height)
            ));
            overwrite.bottom() - copy.top()
        },
    );
    assert!(
        sizes.compact >= sizes.desktop
            && sizes.narrow >= sizes.desktop
            && sizes.minimum == sizes.narrow
            && sizes.tall >= sizes.full_4k
    );
}

/// Start inside the link. Every subsequent word goes through the keyboard,
/// with no extra click or Tab to rescue a lost caret.
#[test]
fn world_writing_survives_detours() {
    let mut shell = world("world-keyboard-return", default_size());
    let quay = flat_entry(
        &mut shell,
        "Places/Quay.md",
        "Quay",
        "splat_type: location",
        "Ask [[Cove]] first.\n",
    );
    let cove = flat_entry(
        &mut shell,
        "Places/Cove.md",
        "Cove",
        "splat_type: location",
        "A safe harbour.\n",
    );
    shell.reload_index(Some(quay));
    let campaign = shell.campaign();
    let saved = |path| std::fs::read_to_string(campaign.path.join(path)).unwrap();
    let quay_before = saved("Places/Quay.md");
    let cove_before = saved("Places/Cove.md");
    shell.update_app(|app| app.world_page.press_note(quay));
    let writing = |shell: &mut Shell, id| {
        assert_eq!(shell.selected_world_note(), Some(id));
        assert_eq!(
            shell.update(|root, window, cx| root.pages.world.jump.writing(window, cx)),
            Some((campaign.id, id)),
            "the visible note owns the keyboard"
        );
    };
    shell.update(|root, window, cx| {
        let editor = root.pages.world.jump.editor(campaign.id, quay, window, cx);
        let at = editor.read(cx).words.find("Cove").unwrap();
        editor.set_caret(at + 1, window, cx);
        editor.focus(window, cx);
    });
    shell.press("ctrl-enter");
    writing(&mut shell, cove);
    shell.type_text("Hidden. ");
    shell.press("ctrl-s alt-left");
    writing(&mut shell, quay);
    shell.press("ctrl-end");
    for (keys, words) in [
        ("alt-right alt-left", " One."),
        ("ctrl-k escape", " Two."),
        ("ctrl-k ctrl-k", " Three."),
        ("ctrl-n escape", " Four."),
        ("ctrl-alt-4 ctrl-alt-5", " Five."),
    ] {
        shell.press(keys);
        writing(&mut shell, quay);
        shell.type_text(words);
    }
    for (name, words) in [("Change Status", " Six."), ("Add to Log", " Seven.")] {
        shell.click(name);
        shell.press("escape");
        writing(&mut shell, quay);
        shell.type_text(words);
    }
    shell.press("ctrl-s");
    assert_eq!(
        saved("Places/Cove.md"),
        cove_before.replace("A safe harbour.", "Hidden. A safe harbour.")
    );
    assert_eq!(
        saved("Places/Quay.md"),
        format!("{quay_before} One. Two. Three. Four. Five. Six. Seven.")
    );
}

/// Follow the actual writing loop without a manual index reload, focus
/// repair or second search. The prose hit in Quay must never win the link.
#[test]
fn finish_a_sentence_after_creating_a_character_and_checking_a_reference() {
    let mut shell = world("world-quay", default_size());
    let folder = shell.campaign().path;
    let quay = flat_entry(
        &mut shell,
        "Places/Quay.md",
        "Quay",
        "splat_type: location",
        "Nerava owes me a ferry.\n",
    );
    let gate = entry(&mut shell, "Places/Gate.md", "Gate", "location", "");
    entry(
        &mut shell,
        "Places/East Gate.md",
        "East Gate",
        "location",
        "",
    );
    std::fs::write(
        folder.join("Road.md"),
        format!(
            "# Road\n\n{}## Lantern ford\n\nThe lamp is lit.\n\n{}",
            "Before the ford.\n\n".repeat(70),
            "After the ford.\n\n".repeat(50)
        ),
    )
    .unwrap();
    shell.reload_index(Some(quay));
    let road = note_id(&mut shell, "Road");
    shell.update_app(|app| app.world_page.press_note(quay));
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text(" Ask [[Nerava");
    shell.expect_unclipped("Create by type…");
    shell.press("down enter");
    shell.expect_unclipped("Find a type");
    shell.expect_unclipped("Place for new note");
    shell.type_text("npc");
    shell.press("enter");
    shell.expect_index();
    let npc = note_id(&mut shell, "Nerava");
    let parent = |shell: &mut Shell| {
        shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            index.place_of(npc).map(|at| index.items[at].entry.id)
        })
    };
    assert_eq!(
        parent(&mut shell),
        Some(quay),
        "inherit the place at creation"
    );
    let read = |path| std::fs::read_to_string(folder.join(path)).unwrap();
    let made = read("NPCs/Nerava.md");
    assert!(made.contains("splat_type: npc"), "{made}");
    shell.press("ctrl-enter");
    assert_eq!(shell.selected_world_note(), Some(npc));
    let summary = "She keeps the key. ";
    shell.type_text(summary);
    shell.press("ctrl-s");
    assert_eq!(
        read("NPCs/Nerava.md"),
        made.replacen("\n## ", &format!("\n{summary}\n\n## "), 1),
        "the summary goes above the untouched starter headings"
    );
    shell.type_in("Change Place", "Gate");
    shell.press("enter");
    assert_eq!(parent(&mut shell), Some(gate));
    shell.press("ctrl-k");
    shell.insert_text("Lantern ford");
    shell.click("Open in World");
    assert_eq!(shell.selected_world_note(), Some(road));
    assert!(
        shell.update(|root, _, _| root.pages.world.jump.scroll(road).offset().y) < px(-500.),
        "Open in World keeps the passage found in Lookup"
    );
    shell.press("alt-left");
    assert_eq!(shell.selected_world_note(), Some(npc));
    shell.press("alt-left");
    assert_eq!(shell.selected_world_note(), Some(quay));
    shell.type_text(" about the key.");
    shell.press("ctrl-s");
    let npc_text = read("NPCs/Nerava.md");
    assert!(
        npc_text.contains(summary) && npc_text.contains("splat_in: '[[Places/Gate|Gate]]'"),
        "{npc_text}"
    );
    let saved = read("Places/Quay.md");
    assert!(saved.contains("Ask [[Nerava]] about the key."), "{saved}");
    shell.press("ctrl-z ctrl-s");
    let undone = read("Places/Quay.md");
    assert!(
        undone.contains("Ask [[Nerava]]") && !undone.contains("about the key."),
        "{undone}"
    );
    assert_eq!(read("NPCs/Nerava.md"), npc_text);
}

#[test]
fn world_text_is_written_where_it_is_read() {
    let mut shell = world("world-text", default_size());
    let iselle = entry(&mut shell, "NPCs/Iselle.md", "Iselle", "npc", "");
    let wren = entry(&mut shell, "NPCs/Wren.md", "Wren", "npc", "");
    shell.reload_index(Some(iselle));
    let campaign = shell.campaign().id;
    let path = shell.campaign().path.join("NPCs/Iselle.md");
    let wren_path = shell.campaign().path.join("NPCs/Wren.md");
    let open = |shell: &mut Shell, id: Uuid| {
        shell.update_app(move |app| app.world_page.press_note(id));
    };
    let draft = move |shell: &mut Shell, id: Uuid| {
        shell.read_app(move |app| app.world_page.reader.texts().words(campaign, id))
    };
    let unsaved = move |shell: &mut Shell| {
        shell.read_app(move |app| !app.world_page.reader.texts().unsaved(campaign).is_empty())
    };
    let writing = |shell: &mut Shell| {
        shell.update(|root, window, cx| root.pages.world.jump.writing(window, cx).is_some())
    };
    open(&mut shell, iselle);
    let file = std::fs::read_to_string(&path).unwrap();
    // The note starts at the title edge. The file path is in the title menu.
    let left = |shell: &mut Shell, words: &str| {
        shell
            .unique_text(|drawn, _| drawn.contains(words))
            .map(|(_, bounds)| f32::from(bounds.left()))
            .unwrap_or_else(|| panic!("{words} is drawn"))
    };
    let (text_left, path_left) = (
        left(&mut shell, "A note for tonight."),
        f32::from(
            shell
                .expect_text(Query::under(
                    ("world-reader", iselle.as_u128() as u64),
                    "Iselle",
                ))
                .left(),
        ),
    );
    assert!(
        (text_left - path_left).abs() <= 1.0,
        "the text's words at the reader's edge: {text_left} and {path_left}"
    );
    // 1. A walk through the text changes no byte and leaves nothing to save.
    shell.click("Text");
    for key in [
        "home",
        "end",
        "up",
        "down",
        "left",
        "right",
        "ctrl-home",
        "ctrl-end",
    ] {
        shell.press(key);
    }
    assert!(writing(&mut shell), "the text has the keyboard");
    shell.press("shift-left escape");
    assert!(
        writing(&mut shell),
        "Escape clears the selection before leaving the text"
    );
    shell.update(|root, window, cx| {
        let editor = root.pages.world.jump.editor(campaign, iselle, window, cx);
        assert!(
            editor.read(cx).selection.is_empty(),
            "the selected word is no longer selected"
        );
    });
    shell.press("escape");
    assert!(!writing(&mut shell), "Escape leaves the text");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        file,
        "1: a walk writes nothing"
    );
    assert!(!unsaved(&mut shell), "1: a walk leaves nothing to save");
    // 12. A quiet frame: the text area takes no words and the note is not split again.
    let counts = || {
        (
            crate::gui::kit::note_editor::SET_VALUES.get(),
            splat_content_ui::note_editor::splits(),
        )
    };
    shell.click("Text");
    let before = counts();
    for _ in 0..3 {
        shell.update(|_, _, cx| cx.refresh_windows());
    }
    assert_eq!(counts(), before, "12: a quiet frame changes nothing");
    // 2, 3. Typing changes the draft, not the file; Ctrl+S saves the text's bytes only.
    shell.press("ctrl-end");
    shell.type_text(" Sails at dawn.");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        file,
        "3: no write per key"
    );
    assert!(unsaved(&mut shell), "3: the words wait in the draft");
    // X3: each timer pass and draw leaves the file, index and typing history alone.
    // A reload would already have finished by the time the update returned.
    let before = shell.index_generation().expect("the content index");
    for _ in 0..3 {
        shell.update(|root, window, cx| {
            root.frame_logic(window, cx);
            cx.notify();
        });
    }
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        file,
        "X3: the timer saved a note that has the keyboard"
    );
    assert!(
        !shell.read_app(|app| app.lookup.busy()) && shell.index_generation() == Some(before),
        "X3: no reload while the DM writes"
    );
    shell.press("ctrl-z");
    assert!(
        !draft(&mut shell, iselle)
            .unwrap()
            .contains("Sails at dawn."),
        "X3: the timer kept the typing history"
    );
    shell.press("ctrl-y ctrl-s");
    assert!(shell.shows_text("Text saved to file"));
    let saved = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        saved,
        format!("{file} Sails at dawn."),
        "2: only the text's bytes change"
    );
    // The note editor's link picker in the World text: `[[`, words, Enter writes the link to
    // the chosen note; Ctrl+S saves it as the text's bytes, and it reads back to that note.
    shell.type_text(" Sails with [[wre");
    shell.press("enter ctrl-s");
    let linked = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        linked,
        format!("{file} Sails at dawn. Sails with [[Wren]]"),
        "the picker wrote the link to Wren"
    );
    shell.read(move |root| {
        let index = root.app.lookup.index().unwrap();
        let from = crate::lookup::NoteFile::of(&index.items[index.position(iselle).unwrap()].entry);
        let crate::world::Go::Item(at, _) = index.resolve_link("Wren", Some(&from)) else {
            panic!("the link reads back to no note");
        };
        assert_eq!(
            index.items[at].entry.id, wren,
            "the link reads back to Wren"
        );
    });
    shell.press("ctrl-z ctrl-s");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        format!("{file} Sails at dawn. Sails with [[wre"),
        "one Ctrl+Z takes the link back"
    );
    // The words go again, so the steps below start from the saved text.
    shell.press("ctrl-end");
    for _ in " Sails with [[wre".chars() {
        shell.press("backspace");
    }
    shell.press("ctrl-s");
    // 3. `Edit in Obsidian` saves first.
    shell.type_text(" Owes Wren.");
    shell.click_through(&["More actions for Iselle", "Edit in Obsidian"]);
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("Owes Wren."),
        "3: Edit in Obsidian saves the text first"
    );
    // The same path can be pressed outside the reader. A duplicate ID in a
    // different file and Show file must both leave the draft alone.
    let texts = shell.read_app(|app| app.world_notes.texts().clone());
    let attempts = || texts.save_attempts(campaign, iselle);
    let before = attempts();
    let saved = std::fs::read_to_string(&path).unwrap();
    let duplicate = path.with_file_name("Same ID.md");
    std::fs::write(&duplicate, &saved).unwrap();
    let edit = |shell: &mut Shell, path: &std::path::Path| {
        shell.update(|root, _, cx| {
            root.open_file(&crate::gui::kit::OpenFile::Edit(path.into()), cx)
        });
        shell.settle();
    };
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text(" At sea.");
    shell.click_through(&["More actions for Iselle", "Show file"]);
    edit(&mut shell, &duplicate);
    let unrelated = attempts();
    std::fs::remove_file(&duplicate).unwrap();
    // A sync can replace the file between drawing and pressing the link.
    let replacement = std::fs::read(&wren_path).unwrap();
    shell.update(|root, _, cx| {
        std::fs::write(&path, &replacement).unwrap();
        root.open_file(&crate::gui::kit::OpenFile::Edit(path.clone()), cx);
        std::fs::write(&path, &saved).unwrap();
    });
    shell.settle();
    assert_eq!(
        attempts(),
        before,
        "a different note at the linked path gets no save attempt"
    );
    texts.fail_writes(campaign, iselle, Some(28));
    let opened = shell.read(|root| root.opened_files.len());
    shell.click_through(&["More actions for Iselle", "Edit in Obsidian"]);
    shell.settle();
    let message = "Splat could not save before opening Obsidian.\nNot saved. Disk is full. Free some space on the disk, then try again.";
    let warned = shell.shows_text(message);
    shell.capture("world-text__05-obsidian-disk-full__1200x800");
    let tried = attempts();
    shell.click_through(&["More actions for Iselle", "Show file"]);
    shell.settle();
    assert_eq!(
        (shell.shows_text(message), attempts()),
        (true, tried),
        "Show file keeps the draft warning without another save attempt"
    );
    let unchanged = std::fs::read_to_string(&path).unwrap() == saved;
    texts.fail_writes(campaign, iselle, None);
    shell.wait(std::time::Duration::from_secs(2));
    let waiting = (attempts(), shell.shows_text(message));
    edit(&mut shell, &path);
    let url = crate::design::outcome::obsidian_url(&path);
    assert_eq!(
        (
            unrelated,
            warned,
            unchanged,
            waiting,
            attempts(),
            shell.read(|root| root.opened_files[opened..].to_vec()),
            shell.shows_text(message),
            std::fs::read_to_string(&path).unwrap(),
        ),
        (
            before,
            true,
            true,
            (before + 1, true),
            before + 2,
            vec![
                url.clone(),
                crate::design::outcome::file_url(&path).unwrap(),
                url
            ],
            false,
            format!("{saved} At sea."),
        ),
        "only Edit on the exact file saves once per press and opens it even on failure"
    );
    // A folder sync warning after replacement is not a missing edit.
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text(" Aboard.");
    splat_campaign::file_batch::fail_folder_sync(true);
    edit(&mut shell, &path);
    splat_campaign::file_batch::fail_folder_sync(false);
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .ends_with(" Aboard.")
            && !shell.has_target("Dismiss file warning")
            && unsaved(&mut shell),
        "a folder sync warning does not tell the DM the file lacks the written edits"
    );
    edit(&mut shell, &path);
    // Undo can put every byte back without ending the pending edit.
    let aboard = std::fs::read_to_string(&path).unwrap();
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text(" Gone.");
    shell.press("ctrl-z");
    let original = std::fs::metadata(&path).unwrap().permissions();
    let mut locked = original.clone();
    locked.set_readonly(true);
    std::fs::set_permissions(&path, locked).unwrap();
    texts.check_next_poll();
    shell.update_and_notify(|_| {});
    shell.settle();
    assert!(
        shell.shows_text("This file is read only. Changes stay in your local draft."),
        "show the file lock before the next save attempt"
    );
    edit(&mut shell, &path);
    std::fs::set_permissions(&path, original).unwrap();
    shell.capture("world-text__06-obsidian-read-only__1200x800");
    assert!(
        shell.shows_text("Splat could not save before opening Obsidian.\nThis file is read only. Make it writable, then Save again.")
            && draft(&mut shell, iselle).is_some_and(|body| aboard.ends_with(&body) && body.ends_with(" Aboard.")),
        "Undo and read-only report a refused save without claiming the file lacks edits"
    );
    shell.click("Retry save");
    shell.settle();
    assert!(
        !shell.has_target("Dismiss file warning"),
        "a successful retry ends the external edit warning"
    );
    // 3. Leaving the note saves its words.
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text(" Keeps a map.");
    open(&mut shell, wren);
    shell.settle();
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("Keeps a map."),
        "3: leaving the note saves it"
    );
    // 4. A file changed on disk under unsaved words writes nothing, and the DM chooses.
    open(&mut shell, iselle);
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text(" Mine.");
    texts.fail_writes(campaign, iselle, Some(28));
    edit(&mut shell, &path);
    let disk_full = shell.shows_text(message);
    texts.fail_writes(campaign, iselle, None);
    let on_disk = std::fs::read_to_string(&path).unwrap();
    let outside = on_disk
        .replace("splat_type: npc", "splat_type: npc\nsplat_status: away")
        .replace("Keeps a map.", "Keeps a map. Theirs.");
    std::fs::write(&path, &outside).unwrap();
    shell.press("ctrl-s");
    shell.settle();
    assert!(
        disk_full
            && !shell.shows_text(message)
            && shell.shows_text("Splat kept your draft because the file changed outside Splat."),
        "a retry that finds an outside edit replaces the disk-full reason"
    );
    assert!(writing(&mut shell), "a conflict keeps the caret");
    assert!(!shell.shows_text("Text saved to file"));
    shell.type_text(" Still here.");
    shell.click("Compare changes");
    shell.type_text(" And here.");
    shell.press("ctrl-s");
    assert!(
        writing(&mut shell)
            && shell.has_target("Refresh comparison")
            && draft(&mut shell, iselle)
                .is_some_and(|words| words.ends_with(" Mine. Still here. And here.")),
        "typing continues at the same caret through the comparison"
    );
    shell.click("Refresh comparison");
    shell.expect_unclipped("Hide comparison");
    shell.click("Dismiss file warning");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        outside,
        "4: nothing written"
    );
    assert!(
        shell.has_target("Overwrite with my draft") && shell.has_target("Use disk version"),
        "4: the choice shows"
    );
    shell.capture("world-text__01-text-changed-on-disk__1200x800");
    shell.click("Copy my draft");
    assert_eq!(
        shell.expect_unclipped("Copied"),
        shell.expect_unclipped("Copy my draft"),
        "the copy button itself confirms the copy"
    );
    assert!(shell.clipboard_text().is_some_and(|words| {
        words.contains(" Mine. Still here. And here.") && !words.contains(" Theirs.")
    }));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), outside);
    assert!(shell.has_target("Overwrite with my draft"));
    // X1: the file changes again after the comparison was drawn: Overwrite writes nothing and
    // the view shows the new bytes; a second Overwrite, of what the DM now sees, writes.
    let outside = format!("{outside}Another outside line.\n");
    std::fs::write(&path, &outside).unwrap();
    shell.click("Overwrite with my draft");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        outside,
        "X1: an edit the DM did not see is kept"
    );
    // Check the saved snapshot and the words in the comparison separately.
    assert!(
        shell.has_target("Hide comparison")
            && shell
                .read_app(move |app| app.world_page.reader.texts().disk(campaign, iselle))
                .is_some_and(|disk| disk.contains("Another outside line.")),
        "X1: the view shows the new bytes"
    );
    shell.asked_frames();
    assert!(
        shell.has_text(|line| line.contains("Another outside line.")),
        "X1: the comparison shows the latest outside edit before confirmation"
    );
    shell.click("Overwrite with my draft");
    let overwritten = std::fs::read_to_string(&path).unwrap();
    assert!(
        writing(&mut shell)
            && overwritten.contains("Keeps a map. Mine. Still here. And here.")
            && !overwritten.contains("Theirs.")
            && overwritten.contains("splat_status: away"),
        "4: Overwrite writes the draft's words and keeps the file's values: {overwritten}"
    );
    shell.click("Undo change to Iselle");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        outside,
        "4: Overwrite's Undo"
    );
    shell.reload_index(None);
    open(&mut shell, iselle);
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text(" Lost?");
    let again = outside.replace("Theirs.", "Theirs again.");
    std::fs::write(&path, &again).unwrap();
    shell.press("ctrl-s");
    shell.click("Use disk version");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        again,
        "4: Reload writes nothing"
    );
    assert!(
        draft(&mut shell, iselle).is_some_and(|words| !words.contains("Lost?")),
        "4: Reload takes the file's words"
    );
    shell.click(&undo_words(crate::design::outcome::Verb::Reload, "Iselle"));
    assert!(
        draft(&mut shell, iselle).is_some_and(|words| words.contains("Lost?")),
        "4: Undo reload gives the words back"
    );
    shell.press("ctrl-s");
    shell.update_app(|app| app.world_page.reader.texts().save_pending());
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        again,
        "4: Undo reload protects the outside edit until the DM chooses"
    );
    shell.click("Overwrite with my draft");
    assert!(
        std::fs::read_to_string(&path).unwrap().contains("Lost?"),
        "4: the words given back are saved"
    );
    // 6. Ctrl+Z steps through typing only; a Log line (an act) ends that history, and its
    // Undo keeps the typed words. An unrelated note's words stay, and the note's text shows its
    // file's words again.
    open(&mut shell, wren);
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text(" Wren's own.");
    shell.press("ctrl-s");
    let wren_file = std::fs::read_to_string(&wren_path).unwrap();
    open(&mut shell, iselle);
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text(" Typed once.");
    shell.press("ctrl-z");
    assert!(
        draft(&mut shell, iselle).is_some_and(|words| !words.contains("Typed once.")),
        "6: Ctrl+Z takes typing back"
    );
    shell.press("ctrl-y");
    shell.type_in("Add to Log", "Rode north.");
    shell.press("enter");
    let logged = std::fs::read_to_string(&path).unwrap();
    assert!(
        logged.contains("Typed once.") && logged.contains("Rode north."),
        "5: the typed words are saved first, then the Log line is written: {logged}"
    );
    shell.click("Text");
    shell.press("ctrl-z ctrl-s");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        logged,
        "6: Ctrl+Z does not take back the Log line"
    );
    shell.click("Undo add Log line");
    // The file gets exactly the bytes the Log line's write replaced: the typed words were saved
    // before it, so they are in those bytes, and nothing waits to be saved.
    let undone = std::fs::read_to_string(&path).unwrap();
    assert!(
        !undone.contains("Rode north.") && undone.contains("Typed once."),
        "6: the Log line's Undo keeps the typed words: {undone}"
    );
    assert!(
        draft(&mut shell, iselle).is_some_and(|words| words.contains("Typed once.")),
        "6: the typed words stay in the text"
    );
    shell.update_app(|app| app.world_page.reader.texts().save_pending());
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        undone,
        "6: the Undo's bytes are the saved words"
    );
    assert!(
        draft(&mut shell, iselle).is_some_and(|words| !words.contains("Rode north.")),
        "6: the text shows its file's words again"
    );
    assert_eq!(
        std::fs::read_to_string(&wren_path).unwrap(),
        wren_file,
        "6: an unrelated note's words stay"
    );
    // 13. Find's Escape gives the keyboard back to where the last Ctrl+F came from: Ctrl+F in
    // the text opens the bar; with the bar still open, Ctrl+F in the Log field and Escape give
    // the keyboard to the Log field, so the next words go there and not into the note.
    shell.click("Text");
    shell.press("ctrl-f");
    shell.expect_bounds("Find", "13: Ctrl+F in the text opens its bar");
    shell.click("Add to Log");
    shell.press("ctrl-f escape");
    shell.expect_no_target("Find", "13: Escape closes the bar");
    let before = std::fs::read_to_string(&path).unwrap();
    shell.type_text("Fed the horses.");
    assert!(
        draft(&mut shell, iselle).is_some_and(|words| !words.contains("Fed the horses.")),
        "13: the note's words stay"
    );
    shell.press("enter");
    let logged = std::fs::read_to_string(&path).unwrap();
    assert!(
        logged.contains("- Fed the horses.") && logged.starts_with(before.trim_end()),
        "13: the words go to the Log, and the note's text bytes stay: {logged}"
    );
    shell.click("Undo add Log line");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        before,
        "13: the Log line's Undo"
    );
    // The Status field keeps the editor and its text.
    shell.click("Change Status");
    assert_eq!(
        crate::gui::kit::probe::find_all("Text").len(),
        1,
        "11: one Text, the note's"
    );
    shell.capture("world-text__02-inline-status__1200x800");
    shell.type_text("home");
    shell.click("Save status");
    let form_saved = std::fs::read_to_string(&path).unwrap();
    assert!(
        form_saved.contains("home"),
        "11: Save status writes the value"
    );
    assert_eq!(
        crate::world::edit::split_text(&form_saved, "Iselle").map(|(_, text)| text),
        crate::world::edit::split_text(&undone, "Iselle").map(|(_, text)| text),
        "11: Save status leaves the text"
    );
    // X6: the note sits in the reader's pane (`scroll_in`): the caret comes into the pane's
    // view, and PageUp and PageDown scroll the pane.
    let long: String = (1..=60)
        .map(|n| format!("Line {n} of the road.\n\n"))
        .collect();
    let road = flat_entry(
        &mut shell,
        "NPCs/Road Warden.md",
        "Road Warden",
        "splat_type: npc",
        &long,
    );
    shell.reload_index(Some(road));
    open(&mut shell, road);
    let offset = move |shell: &mut Shell| {
        shell.update(move |root, _, _| f32::from(root.pages.world.jump.scroll(road).offset().y))
    };
    assert_eq!(offset(&mut shell), 0.0, "X6: the pane starts at its top");
    shell.click("Text");
    shell.press("ctrl-end");
    let end = offset(&mut shell);
    assert!(
        end < -100.0,
        "X6: the caret at the end comes into the pane's view: {end}"
    );
    shell.press("pageup");
    let up = offset(&mut shell);
    assert!(up > end, "X6: PageUp scrolls the pane up: {end} then {up}");
    shell.press("pagedown");
    let down = offset(&mut shell);
    assert!(
        down < up,
        "X6: PageDown scrolls the pane down: {up} then {down}"
    );
    // Two detours put Road Warden out of the live editors. Back restores the
    // reversed selection and its end of the note. Undo belongs only to Road.
    shell.press("ctrl-end");
    let before = draft(&mut shell, road).unwrap();
    shell.insert_text("A bell rings.");
    shell.press("ctrl-s shift-left shift-left");
    let read_road = |shell: &mut Shell| {
        shell.update(|root, window, cx| {
            let note = root.pages.world.jump.editor(campaign, road, window, cx);
            note.read(cx)
        })
    };
    let left = read_road(&mut shell);
    assert!(left.reversed && !left.selection.is_empty() && left.words.contains("A bell rings."));
    open(&mut shell, wren);
    open(&mut shell, iselle);
    shell.click("Text");
    shell.press("ctrl-end");
    shell.insert_text(" The boat has sailed.");
    shell.press("ctrl-s");
    let sailed = std::fs::read_to_string(&path).unwrap();
    assert!(sailed.contains("The boat has sailed."));
    shell.press("alt-left alt-left");
    let back = read_road(&mut shell);
    assert_eq!((back.selection, back.reversed), (left.selection, true));
    assert!(offset(&mut shell) < -100.0, "Back returns to the end");
    assert!(writing(&mut shell), "Back restores the writing visit");
    shell.press("ctrl-z ctrl-s");
    assert_eq!(draft(&mut shell, road).unwrap(), before);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), sailed);
    shell.press("escape");
    // 13. The same words in a typed entry and a plain note. Only the typed entry owns
    // the Splat data callout.
    let body = "The ferry keeper at Ashford.\n\n## History\n\nCame upriver ten years ago.\n\n## Wants\n\nA new rope for the ferry.\n\n> [!note]- Splat data\n> - ferry: 2 silver\n> - rope: 40 ft\n";
    let keeper = flat_entry(
        &mut shell,
        "NPCs/Ferry Keeper.md",
        "Ferry Keeper",
        "splat_type: npc",
        body,
    );
    std::fs::write(
        shell.campaign().path.join("Ferry notes.md"),
        format!("# Ferry notes\n\n{body}"),
    )
    .unwrap();
    shell.reload_index(Some(keeper));
    open(&mut shell, keeper);
    assert!(
        shell.has_text(|words| words.contains("\u{22ef} Splat data")),
        "13: the call-out is one muted line"
    );
    shell.capture("world-text__03-sections-written__1200x800");
    shell.click_starting("Ferry notes · ");
    shell.capture("world-text__04-sections-in-a-plain-note__1200x800");
    let ferry = crate::world::note_id("Ferry notes.md");
    assert_eq!(
        draft(&mut shell, ferry).as_deref(),
        Some(body),
        "plain World draft"
    );
    shell.click("Text");
    shell.press("ctrl-home ctrl-shift-right ctrl-b ctrl-s escape");
    let plain = shell.campaign().path.join("Ferry notes.md");
    let saved = std::fs::read_to_string(&plain).unwrap();
    assert_eq!(
        saved,
        format!("# Ferry notes\n\n{}", body.replacen("The", "**The**", 1))
    );
    shell.click("Timeline");
    look_up(&mut shell, "Ferry notes");
    shell.click("Text");
    shell.press("ctrl-home ctrl-e");
    shell.insert_text("Old ");
    shell.press("ctrl-e ctrl-s");
    assert_eq!(
        std::fs::read_to_string(&plain).unwrap(),
        saved.replacen("**The", "Old **The", 1)
    );
    shell.press("ctrl-z ctrl-s escape");
    assert_eq!(std::fs::read_to_string(&plain).unwrap(), saved);
    shell.update_app(|app| app.lookup.open = false);
    shell.click("World");
    // Dragging in an embedded note selects its own words inside the editor.
    let host = flat_entry(
        &mut shell,
        "NPCs/Pilot.md",
        "Pilot",
        "splat_type: npc",
        "The crossing.\n\n![[Ferry notes#History]]\n",
    );
    shell.reload_index(Some(host));
    open(&mut shell, host);
    let line = "Came upriver ten years ago.";
    let embedded = shell
        .text_bounds(|text| text == line)
        .expect("embedded history");
    shell.drag(
        gpui::point(embedded.left() + px(0.5), embedded.center().y),
        gpui::point(embedded.right(), embedded.center().y),
    );
    assert_eq!(super::super::reader::tests::copy(&mut shell), line);
    assert!(!writing(&mut shell) && !unsaved(&mut shell));
    // Issue 982: a long text builds only the rows near the view, in World and in Lookup.
    use crate::gui::kit::markdown::rows_built;
    let body = "Words on the road.\n\n".repeat(300);
    let fern = flat_entry(&mut shell, "NPCs/Fern.md", "Fern", "splat_type: npc", &body);
    shell.reload_index(Some(fern));
    shell.update_app(move |app| app.world_page.press_note(fern));
    let world = rows_built(&mut shell);
    assert!(
        world.rows >= 600 && world.built < 100,
        "World builds only the rows near its view: {world:?}"
    );
    shell.click("Timeline");
    look_up(&mut shell, "Fern");
    let lookup = rows_built(&mut shell);
    assert!(
        lookup.rows >= 600 && lookup.built < 100,
        "Lookup builds only the rows near its view: {lookup:?}"
    );
    // A period inside either file name is part of the recovery instructions.
    shell.update_app(|app| app.lookup.open = false);
    shell.click("World");
    let doctor = wren_path.with_file_name("Dr. Wren.md");
    let kept = doctor.with_file_name("Dr. Wren (kept 123456).md");
    std::fs::rename(&wren_path, &doctor).unwrap();
    shell.reload_index(Some(wren));
    open(&mut shell, wren);
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text(" Home.");
    std::fs::copy(&doctor, &kept).unwrap();
    splat_campaign::file_batch::fail_next_restore(&doctor, &kept);
    edit(&mut shell, &doctor);
    shell.capture("world-text__07-obsidian-not-restored__1200x800");
    let reason = splat_campaign::file_batch::not_restored_words(
        &doctor,
        &kept,
        &std::io::ErrorKind::PermissionDenied.into(),
    );
    assert!(
        reason.contains("Dr. Wren.md")
            && reason.contains("Dr. Wren (kept 123456).md")
            && shell.shows_text(&format!(
                "Splat could not save before opening Obsidian.\n{reason}"
            )),
        "a not-restored write keeps the entire warning with both Dr. Wren file names"
    );
}

/// A note that cannot be read: the header's count opens its repair, which saves the fixed text
/// and opens the note with `Note repaired.` (scenario `world-broken-note`).
#[test]
fn world_broken_note_repair() {
    let mut shell = world("world-broken-note", default_size());
    let path = shell.campaign().path.join("NPCs/Broken.md");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let id = splat::character::stable_id("NPCs/Broken.md");
    std::fs::write(
        &path,
        format!("---\nsplat_id: {id}\nsplat_kind: world\nsplat_name: [Broken\n---\n\n# Broken\n"),
    )
    .unwrap();
    shell.reload_index(None);
    shell.capture("world-broken-note__01-broken-note-listed__1200x800");
    shell.click("1 note cannot be read");
    assert!(shell.read_app(|app| app.world_page.repair_open("NPCs/Broken.md")));
    // Save refuses the text as it stands, changed or not: the row says Invalid, not No changes.
    assert!(
        shell.has_target("Save row: Invalid"),
        "{:?}",
        crate::gui::kit::probe::names()
    );
    shell.click("Go to line 4");
    assert!(
        shell.update(|root, _, cx| {
            let (_, handle) = root
                .pages
                .world
                .repair_editor
                .as_ref()
                .expect("the repair editor");
            handle.shown_words(cx)[handle.caret(cx)..].starts_with("splat_name:")
        }),
        "the error returns to the invalid field"
    );
    shell.capture("world-broken-note__02-broken-note-repair__1200x800");
    let fixed = splat::content::formats::fixture(
        "World.md",
        &format!(
            "splat_id: {id}\nsplat_kind: world\nsplat_name: Broken\nsplat_world:\n  type: npc\n"
        ),
        "\n# Broken\n",
    )
    .unwrap();
    shell.update_app(|app| {
        app.world_page
            .repair_mut()
            .expect("the repair")
            .set_text(&fixed);
    });
    shell.update_app(|app| {
        app.world_page
            .press_check_row(crate::world::page::View::Questions)
    });
    assert!(!shell.read_app(|app| app.world_page.repair_open("NPCs/Broken.md")));
    shell.click_through(&["Library", "World repair draft"]);
    assert!(shell.read_app(|app| app.world_page.repair_open("NPCs/Broken.md")));
    shell.press("ctrl-s");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), fixed);
    shell.reload_index(Some(id));
    assert_eq!(shell.selected_world_note(), Some(id));
    shell.capture("world-broken-note__10-broken-note-repaired__1200x800");

    // Different folders can hold repairs with the same file name.
    let campaign = shell.campaign();
    for path in ["North/Road.md", "South/Road.md"] {
        let file = campaign.path.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "---\nsplat_kind: [\n---\n").unwrap();
        shell.update_app(|app| {
            app.world_page.press_repair(&campaign, path);
            app.world_page
                .repair_mut()
                .unwrap()
                .set_text(&format!("draft in {path}"));
        });
    }
    shell.click_through(&["Library", "World repair draft"]);
    shell.expect_unclipped("South/Road.md");
    shell.click("North/Road.md");
    assert!(shell.read_app(|app| app.world_page.repair_open("North/Road.md")));
    shell.reload_index(None);
    shell.type_in("Search the world", "Broken");
    shell.click("2 notes cannot be read");
    shell.expect_unclipped("North/Road.md");
    shell.click("South/Road.md");
    assert!(shell.read_app(|app| app.world_page.repair_open("South/Road.md")));
    shell.click("Close note");
    assert!(
        shell.read_app(|app| !app.world_page.repair_open("South/Road.md")
            && app.world_page.search() == "Broken")
    );
    shell.click_through(&["2 notes cannot be read", "South/Road.md"]);
    assert!(shell.read_app(|app| app.world_page.repair_open("South/Road.md")));
}

/// A value's picker is a search (`kit::Picker`): Change opens it with the keyboard in its
/// search; Clear and Create follow the matches. Two notes of
/// one name are two rows, told apart by their folders. The arrows pick the second by its
/// id. Escape closes the picker, gives the keyboard to the row's Change, and the page keeps
/// the note.
#[test]
fn world_escape_closes_a_picker() {
    let mut shell = world("world-escape", default_size());
    entry(
        &mut shell,
        "Locations/Old Yard.md",
        "Old Yard",
        "location",
        "",
    );
    let rook = flat_entry(
        &mut shell,
        "NPCs/Rook.md",
        "Rook",
        "splat_type: npc\nsplat_in: '[[Old Yard]]'",
        "Keeps the yard.\n",
    );
    let north = entry(
        &mut shell,
        "Locations/North/Gate House.md",
        "Gate House",
        "location",
        "",
    );
    let south = entry(
        &mut shell,
        "Locations/South/Gate House.md",
        "Gate House",
        "location",
        "",
    );
    shell.reload_index(Some(rook));
    shell.update_app(|app| app.world_page.press_note(rook));
    for folder in ["North", "South"] {
        shell.expect_bounds(
            &format!("Gate House · Locations/{folder}/Gate House.md"),
            "the outline distinguishes places that share a name and filename",
        );
    }
    shell.click_starting("Things to check · ");
    for folder in ["North", "South"] {
        shell.expect_bounds(
            &format!("Gate House ({folder})"),
            "the checks identify each folder",
        );
    }
    shell.update_app(|app| app.world_page.press_note(rook));
    shell.click("Change Place");
    assert!(shell.read_app(|app| app.world_page.reader.picker_view().is_some()));
    shell.type_text("gate house");
    let rows = [
        (
            "Gate House · Location · Locations/North/Gate House.md",
            north,
        ),
        (
            "Gate House · Location · Locations/South/Gate House.md",
            south,
        ),
    ]
    .map(|(name, id)| (shell.bounds(name).map(|at| at.origin.y), id));
    let clear = shell.expect_unclipped("Clear value");
    assert!(
        rows.iter()
            .all(|(top, _)| top.is_some_and(|top| top < clear.top())),
        "both places of one name appear before Clear value: {rows:?}"
    );
    assert!(
        clear.top()
            < shell
                .expect_unclipped("Create location “gate house” · Locations/gate house.md")
                .top()
    );
    shell.capture("world-escape__01-picker-open__1200x800");
    let second = rows
        .iter()
        .max_by(|a, b| a.0.partial_cmp(&b.0).unwrap())
        .map(|(_, id)| *id)
        .unwrap();
    let path = shell.campaign().path.join("NPCs/Rook.md");
    let original = std::fs::read(&path).unwrap();
    shell.press("enter");
    shell.settle();
    shell.expect_unclipped("Find a location");
    assert_eq!(
        std::fs::read(&path).unwrap(),
        original,
        "a tie waits for a choice"
    );
    shell.press("down down enter");
    let saved = std::fs::read_to_string(&path).unwrap();
    let file = if second == south { "South" } else { "North" };
    assert!(
        saved.contains(&format!("[[Locations/{file}/Gate House|Gate House]]")),
        "Rook's place is the second Gate House, by its file: {saved}"
    );
    shell.reload_index(None);
    shell.click("Change Stat block");
    shell.expect_bounds("Find a stat block", "its search is open");
    shell.press("escape");
    assert!(shell.read_app(|app| app.world_page.reader.picker_view().is_none()));
    shell.expect_no_target("Find a stat block", "and its search");
    assert_eq!(shell.selected_world_note(), Some(rook));
    // The keyboard is on the row's Change, which opened it: Enter opens it again.
    shell.press("enter");
    shell.expect_bounds(
        "Find a stat block",
        "Escape gave the keyboard to Change Stat block",
    );
    shell.press("escape");
    // Stat block ranks as Lookup does (`Typed::creature`): the exact name first, so `wolf` and
    // Enter choose Wolf, not Dire Wolf, and a typo still finds a wolf.
    let rook_path = shell.campaign().path.join("NPCs/Rook.md");
    for typed in ["wolf", "wolff"] {
        shell.click("Change Stat block");
        shell.type_text(typed);
        shell.press("enter");
        let saved = std::fs::read_to_string(&rook_path).unwrap();
        let line = saved
            .lines()
            .find(|line| line.contains("creature"))
            .unwrap_or_default()
            .to_owned();
        // As typed, the exact name; with a typo, a wolf (`the_creature_picker_puts_a_typo_last`).
        let chosen = if typed == "wolf" {
            line.to_lowercase().ends_with("/wolf") || line.contains("|Wolf]]")
        } else {
            line.to_lowercase().contains("wolf")
        };
        assert!(chosen, "{typed} + Enter chooses a Wolf: {line}");
        shell.reload_index(Some(rook));
    }
    shell.choose_menu("Add field", "Relationships");
    for (role, folder) in [("Guards", "North"), ("Avoids", "South")] {
        shell.click("Relationships");
        shell.press("ctrl-end");
        shell.insert_text(role);
        shell.type_in("Link a note", "Gate House");
        shell.click(&format!(
            "Gate House · Location · Locations/{folder}/Gate House.md"
        ));
    }
    shell.click("Save relationships");
    let saved = std::fs::read_to_string(&rook_path).unwrap();
    assert!(
        saved.contains("Guards [[Locations/North/Gate House|Gate House]]")
            && saved.contains("Avoids [[Locations/South/Gate House|Gate House]]"),
        "{saved}"
    );
    shell.reload_index(Some(rook));
    shell.type_in("Search the world", "North");
    shell.settle();
    shell.expect_bounds(
        "Gate House · Locations/North/Gate House.md",
        "a matching folder appears once in the row",
    );
    shell.replace_in("Search the world", "Gate House");
    shell.settle();
    for folder in ["North", "South"] {
        shell.expect_bounds(
            &format!("Gate House · Location · Locations/{folder}/Gate House.md"),
            "an exact tie gives the type and path of each file",
        );
    }
    shell.press("enter");
    shell.settle();
    assert_eq!(
        shell.selected_world_note(),
        Some(rook),
        "no automatic choice between namesakes"
    );
    // A grouped list can put a passing mention ahead of an exact title.
    let gate = flat_entry(
        &mut shell,
        "Locations/Gate.md",
        "Gate",
        "splat_type: location",
        "Old stone.\n",
    );
    flat_entry(
        &mut shell,
        "NPCs/Ira.md",
        "Ira",
        "splat_type: npc",
        "Ira guards the East Gate.\n",
    );
    std::fs::write(shell.campaign().path.join("Warehouse.md"), "# Warehouse\n").unwrap();
    shell.reload_index(Some(rook));
    shell.click("Types");
    shell.replace_in("Search the world", "East Gate");
    shell.settle();
    // An exact title arrives after a prose-only search. Enter must use the
    // new result without another edit to the search field.
    assert!(row_shown(&mut shell, "Ira"));
    let east = flat_entry(
        &mut shell,
        "Locations/East Gate.md",
        "East Gate",
        "splat_type: location\naliases: [The Keep]",
        "A guard tower.\n",
    );
    shell.reload_index(Some(east));
    assert!(
        row_shown(&mut shell, "Ira"),
        "the NPC group contains a prose match"
    );
    shell.press("enter");
    shell.settle();
    assert_eq!(
        shell.selected_world_note(),
        Some(east),
        "an exact title wins across groups"
    );
    shell.update_app(|app| {
        app.world_page.set_search("");
        app.world_page.press_note(rook);
    });
    let before = std::fs::read(&path).unwrap();
    for (name, id) in [("Gate", gate), ("The Keep", east)] {
        shell.type_in("Change Place", name);
        shell.press("enter");
        shell.settle();
        shell.reload_index(Some(rook));
        let index = shell.read_app(|app| app.lookup.index().unwrap());
        assert_eq!(
            index.place_of(rook),
            Some(index.position(id).unwrap()),
            "{name} chooses its owner"
        );
        assert!(!shell.campaign().path.join("Locations/The Keep.md").exists());
        shell.click("Undo change to Place");
        assert_eq!(std::fs::read(&path).unwrap(), before);
        shell.reload_index(Some(rook));
    }
    // The field may already be open when a sync supplies a better match.
    flat_entry(
        &mut shell,
        "Locations/Upper Ford.md",
        "Upper Ford",
        "splat_type: location",
        "A bridge.\n",
    );
    shell.reload_index(Some(rook));
    shell.type_in("Change Place", "Ford");
    shell.settle();
    let ford = flat_entry(
        &mut shell,
        "Locations/Ford.md",
        "Ford",
        "splat_type: location",
        "Shallow.\n",
    );
    shell.reload_index(Some(ford));
    shell.press("enter");
    shell.settle();
    shell.reload_index(Some(rook));
    let index = shell.read_app(|app| app.lookup.index().unwrap());
    assert_eq!(index.place_of(rook), Some(index.position(ford).unwrap()));
    shell.click("Undo change to Place");
    assert_eq!(std::fs::read(&path).unwrap(), before);
    shell.reload_index(Some(rook));
    shell.type_in("Change Place", "Warehouse");
    shell.expect_no_target(
        "Create location “Warehouse” · Locations/Warehouse.md",
        "a plain note already has that name",
    );
    shell.press("enter");
    shell.settle();
    shell.expect_unclipped("Find a location");
    assert!(
        !shell
            .campaign()
            .path
            .join("Locations/Warehouse.md")
            .exists()
    );
    // The picker at the smallest window: its layer stays clear of the window's edge.
    let mut shell = world("world-escape", size(px(960.0), px(1080.0)));
    entry(
        &mut shell,
        "Locations/Old Yard.md",
        "Old Yard",
        "location",
        "",
    );
    let rook = flat_entry(
        &mut shell,
        "NPCs/Rook.md",
        "Rook",
        "splat_type: npc\nsplat_in: '[[Old Yard]]'",
        "Keeps the yard.\n",
    );
    shell.reload_index(Some(rook));
    shell.update_app(|app| app.world_page.press_note(rook));
    shell.type_in("Change Place", "old");
    assert!(
        shell
            .bounds("Create location “old” · Locations/old.md")
            .is_some()
    );
    shell.capture("world-escape__02-picker-open__960x1080");
}

/// A file renamed outside Splat: the note offers both renames; `Rename the note` writes the
/// file's name with an Undo (scenario `world-note-renamed`).
#[test]
fn world_note_renamed_takes_the_file_name() {
    let mut shell = world("world-note-renamed", default_size());
    let rook = entry(&mut shell, "NPCs/Rook Ambry.md", "Rook Ambry", "npc", "");
    let root_path = shell.campaign().path;
    std::fs::rename(
        root_path.join("NPCs/Rook Ambry.md"),
        root_path.join("NPCs/Rook Vale.md"),
    )
    .unwrap();
    // A note that links to the renamed file by its new file name, as Obsidian writes a link
    // after its own rename, and another note's link that names nothing of it.
    let links = "See [[Rook Vale]], [[NPCs/Rook Vale#Past|the rook]] and ![[rook vale]].\n";
    std::fs::write(root_path.join("Harbor.md"), format!("# Harbor\n\n{links}")).unwrap();
    std::fs::write(root_path.join("Quay.md"), "# Quay\n\n[[Rook]] waits.\n").unwrap();
    shell.reload_index(Some(rook));
    shell.update_app(|app| app.world_page.press_note(rook));
    assert!(shell.has_target("Rename the file to Rook Ambry.md"));
    shell.capture("world-note-renamed__01-renamed-npc-keeps-old-name-in-world__1200x800");
    // The press checks the files away from the frame first: the row says so, and the DM goes on
    // working. The note changes outside before the writes: the rename refuses and says why, and
    // the files check that follows lets the next press read the change.
    shell.update_app(|app| app.world_page.reader.hold_rename = true);
    shell.click("Rename the file to Rook Ambry.md");
    shell.expect_bounds("Checking the files…", "the row says the check runs");
    shell.capture("world-note-renamed__01a-checking-the-files__1200x800");
    let harbor_id = note_id(&mut shell, "Harbor");
    shell.update_app(|app| app.world_page.press_note(harbor_id));
    assert!(shell.bounds("Checking the files…").is_none());
    shell.update_app(|app| app.world_page.press_note(rook));
    shell.expect_bounds("Checking the files…", "the check is the note's");
    // Hold the finished plan until after the outside edit. The worker must
    // have read the original bytes before we replace them.
    shell.update_app(|app| assert!(app.world_page.reader.wait_for_rename()));
    let vale = root_path.join("NPCs/Rook Vale.md");
    let outside = format!(
        "{}An outside edit.\n",
        std::fs::read_to_string(&vale).unwrap()
    );
    std::fs::write(&vale, &outside).unwrap();
    let campaign = shell.campaign();
    let read_outside = |app: &crate::Splat| {
        app.world_page
            .reader
            .texts()
            .holds(&campaign, rook, &outside)
    };
    shell.update_app(|app| {
        app.world_page.reader.hold_rename = false;
        app.world_page.reader.texts().check_next_poll();
    });
    shell.expect_bounds(
        "NPCs/Rook Vale.md changed on disk. Nothing was renamed.",
        "the refusal and its reason",
    );
    assert!(vale.exists() && !root_path.join("NPCs/Rook Ambry.md").exists());
    assert!(
        shell.read_app(read_outside),
        "the shown draft took the outside edit"
    );
    shell.capture("world-note-renamed__01b-rename-refused__1200x800");
    // `Rename the file` takes the links that named the file with it, and its Undo brings both
    // back. The unrelated note keeps its bytes.
    let harbor = || std::fs::read_to_string(root_path.join("Harbor.md")).unwrap();
    shell.click("Rename the file to Rook Ambry.md");
    assert_eq!(
        harbor(),
        "# Harbor\n\nSee [[Rook Ambry]], [[NPCs/Rook Ambry#Past|the rook]] and ![[Rook Ambry]].\n"
    );
    assert!(root_path.join("NPCs/Rook Ambry.md").exists());
    assert!(
        shell.read_app(read_outside),
        "the moved note kept the outside edit"
    );
    shell.capture("world-note-renamed__02-file-renamed-with-its-links__1200x800");
    shell.click("Undo rename file");
    assert_eq!(harbor(), format!("# Harbor\n\n{links}"));
    assert!(root_path.join("NPCs/Rook Vale.md").exists());
    assert_eq!(
        std::fs::read_to_string(root_path.join("Quay.md")).unwrap(),
        "# Quay\n\n[[Rook]] waits.\n"
    );
    shell.reload_index(Some(rook));
    shell.update_app(|app| app.world_page.press_note(rook));
    shell.click("Rename the note to Rook Vale");
    let text = std::fs::read_to_string(root_path.join("NPCs/Rook Vale.md")).unwrap();
    assert!(text.contains("splat_name: Rook Vale"), "{text}");
    shell.reload_index(None);
    shell.capture("world-note-renamed__03-renamed-npc-name-updated__1200x800");
}

/// Two files with one identity: each has its repair, in World and in Lookup; the copy's repair
/// keeps the stat block and has its Undo (scenario `world-note-duplicated`, over its fixture: the
/// campaign with its Guard stat block).
#[test]
fn world_note_duplicated_offers_each_repair() {
    let mut shell = world_over("world-note-duplicated", Seed::Campaign, default_size());
    let guard = note_id(&mut shell, "Guard");
    let rook = entry(
        &mut shell,
        "NPCs/Rook Ambry.md",
        "Rook Ambry",
        "npc",
        &format!("  creature: {{id: {guard}}}\n"),
    );
    let root_path = shell.campaign().path;
    let original = root_path.join("NPCs/Rook Ambry.md");
    let copy = root_path.join("NPCs/Rook Ambry copy.md");
    shell.reload_index(Some(rook));
    let row = format!("id:world-note-{}", rook.as_u128() as u64);
    shell.click(&row);
    shell.press("f2");
    shell.replace_in("New name", "Rook Vale");
    shell.click("Keep draft");
    let before = std::fs::read_to_string(&original).unwrap();
    std::fs::copy(&original, &copy).unwrap();
    shell.reload_index(None);
    shell.click(&format!(
        "Rook Ambry.md · {} Same note in two files",
        crate::gui::icons::WARN
    ));
    shell.expect_bounds("Guard", "the note keeps its stat block");
    shell.capture("world-note-duplicated__03-duplicate-world-files-and-repair__1200x800");
    let before_count = shell.read_app(|app| app.lookup.index().unwrap().duplicate_world.len());
    assert!(before_count > 0, "the index finds the duplicate");
    shell.press("ctrl-k");
    shell.type_text("Rook Ambry");
    shell.capture("world-note-duplicated__04-duplicate-world-files-in-lookup__1200x800");
    let count = shell.read_app(|app| app.lookup.result_count());
    assert_eq!(
        shell.update(|root, _, _| root.pages.lookup.result_keys.active(count)),
        None,
        "two files have this name, so Lookup waits for a choice"
    );
    shell.press("down");
    // Each result's Copy link (Shift+F10, Enter) names its own file: the two files hold one
    // id, and each is its own result.
    let mut checked = 0;
    for _ in 0..count {
        let at = shell
            .update(|root, _, _| root.pages.lookup.result_keys.active(count))
            .expect("the active result");
        shell.update(|_, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(String::new()));
        });
        shell.press("shift-f10 enter");
        let link = shell.clipboard_text().unwrap_or_default();
        let target = link
            .trim_start_matches("[[")
            .trim_end_matches("]]")
            .split('|')
            .next()
            .unwrap_or_default()
            .to_owned();
        let (row, resolved) = shell.read(move |root| {
            let lookup = &root.app.lookup;
            let index = lookup.index().expect("the index");
            let position: usize = lookup
                .result_id(at)
                .and_then(|id| id.strip_prefix("Entry(")?.strip_suffix(')')?.parse().ok())
                .expect("an entry");
            let row = index.items[position].entry.path.clone();
            let resolved = match index.resolve_link(&target, None) {
                crate::world::Go::Item(at, _) => Some(index.items[at].entry.path.clone()),
                _ => None,
            };
            (row, resolved)
        });
        if row.contains("Rook Ambry") {
            assert_eq!(
                resolved.as_deref(),
                Some(row.as_str()),
                "the link copied from {row}'s result names its file: {link:?}"
            );
            checked += 1;
        }
        shell.press("down");
    }
    assert_eq!(checked, 2, "both files are results");
    shell.press("escape");
    shell.update_app(|app| app.lookup.close());
    shell.click("Make Rook Ambry copy.md a separate note");
    shell.wait_until("the repair gives the copy its own identity", |root| {
        root.app
            .lookup
            .index()
            .is_some_and(|index| index.duplicate_world.is_empty())
    });
    assert_eq!(
        std::fs::read_to_string(&original).unwrap(),
        before,
        "the original keeps its bytes"
    );
    shell.capture("world-note-duplicated__05-world-copy-repaired__1200x800");
    shell.click(&row);
    shell.press("f2");
    assert!(shell.read_app(|app| app.world_page.files.form().unwrap().words == "Rook Vale"));
    shell.click("Discard draft");
    let undo = "Undo separate Rook Ambry copy.md";
    shell.click("1 older result");
    assert!(
        shell.has_target(undo),
        "{:?}",
        crate::gui::kit::probe::names()
    );
    // 10. Words typed in the note's text before a second copy appears are saved to the file
    // Splat read, which still holds its bytes; while two files claim the note, its reader
    // offers no text editor.
    shell.update_app(move |app| app.world_page.press_note(rook));
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text(" Typed before the copy.");
    shell.click(undo);
    assert_eq!(
        std::fs::read_to_string(&copy).unwrap(),
        before,
        "Undo gives the copy its identity back"
    );
    shell.reload_index(None);
    shell.click(&format!(
        "Rook Ambry.md · {} Same note in two files",
        crate::gui::icons::WARN
    ));
    shell.settle();
    shell.expect_bounds("Guard", "10: the second copy's reader is open");
    assert!(
        std::fs::read_to_string(&original)
            .unwrap()
            .ends_with(" Typed before the copy."),
        "10: the typed words are saved to the file Splat read"
    );
    assert!(
        crate::gui::kit::probe::find_all("Text").is_empty(),
        "10: a second copy offers no text editor"
    );
    shell.capture("world-note-duplicated__06-world-copy-repair-undone__1200x800");
}

/// A sync tool leaves two files with one id. A link to a heading of the note it is in
/// (`[[#Ford]]`) stays in the file on screen and goes to that heading, in each of the two files:
/// in Lookup, which reads a campaign creature's two files under the one id the index finds in
/// one of them, and in World, whose second copy of a note reads its words (issue 1052).
#[test]
fn a_heading_link_in_a_sync_copy_stays_in_its_file() {
    // Tall enough to show a creature's link below its stat block.
    let mut shell = world_over(
        "world-copy-heading-link",
        Seed::Campaign,
        size(px(1200.0), px(1600.0)),
    );
    let folder = shell.campaign().path;
    let fill = "Down the bank.\n\n".repeat(70);
    let body = |link: &str| format!("\n[[#Ford|{link}]]\n\n{fill}### Ford\n\nThe ford.\n\n{fill}");
    // A result excerpt and the link's paragraph can both repeat the link label.
    let press = |shell: &mut Shell, pane: &'static str, id: Uuid, link: &str| {
        let reader = (pane, id.as_u128() as u64);
        shell.expect_text(Query::under(reader, link));
        let seen = shell.expect_unclipped(Query::under(reader, link).role(gpui::Role::Link));
        shell.click_at(seen.center());
    };
    // Lookup: a creature and its sync copy, which has another name.
    let guard = crate::library::note_text("Ford Guard", "creature", None);
    let copy = crate::content_workspace::patch_fields(
        &guard,
        &[("splat_name", Some("Ford Guard Copy".into()))],
    )
    .unwrap();
    std::fs::create_dir_all(folder.join("Creatures")).unwrap();
    std::fs::write(
        folder.join("Creatures/Ford Guard.md"),
        format!("{guard}{}", body("Guard ford")),
    )
    .unwrap();
    std::fs::write(
        folder.join("Creatures/Ford Guard (copy).md"),
        format!("{copy}{}", body("Copy ford")),
    )
    .unwrap();
    shell.reload_index(None);
    let id = note_id(&mut shell, "Ford Guard");
    assert_eq!(
        shell.read(move |root| root.app.lookup.index().unwrap().files_with_id(id).len()),
        2,
        "the two files hold one id"
    );
    for (name, link) in [
        ("Ford Guard", "Guard ford"),
        ("Ford Guard Copy", "Copy ford"),
    ] {
        look_up(&mut shell, name);
        shell.update(move |root, _, _| {
            root.pages
                .lookup
                .jump
                .scroll(id)
                .set_offset(gpui::point(px(0.0), px(0.0)));
        });
        press(&mut shell, "lookup-entry", id, link);
        let down = shell.update(move |root, _, _| root.pages.lookup.jump.scroll(id).offset().y);
        assert_eq!(
            (shell.lookup_entry_name().as_deref(), down < px(-500.0)),
            (Some(name), true),
            "Lookup: the link in {name} goes to its own Ford heading: {down:?}"
        );
        shell.click("id:lookup-back");
        assert_eq!(shell.lookup_entry_name().as_deref(), Some(name));
        assert_eq!(
            shell.update(|root, _, _| root.pages.lookup.jump.scroll(id).offset().y),
            px(0.0),
            "Back returns to the link in the same file"
        );
        shell.click("id:lookup-forward");
        assert_eq!(shell.lookup_entry_name().as_deref(), Some(name));
        assert_eq!(
            shell.update(|root, _, _| root.pages.lookup.jump.scroll(id).offset().y),
            down,
            "Forward returns to the passage"
        );
        shell.press("escape");
        shell.update_app(|app| app.lookup.close());
    }
    // World: a note and its sync copy. The index gives each file of a World note its own id.
    flat_entry(
        &mut shell,
        "Places/Ford.md",
        "Ford",
        "splat_type: place",
        "",
    );
    let written = std::fs::read_to_string(folder.join("Places/Ford.md")).unwrap();
    std::fs::write(
        folder.join("Places/Ford.md"),
        format!("{written}{}", body("Note ford")),
    )
    .unwrap();
    std::fs::write(
        folder.join("Places/Ford copy.md"),
        format!("{written}{}", body("Copy ford")),
    )
    .unwrap();
    shell.reload_index(None);
    for (file, link) in [("Ford.md", "Note ford"), ("Ford copy.md", "Copy ford")] {
        shell.click(&format!(
            "{file} · {} Same note in two files",
            crate::gui::icons::WARN
        ));
        shell.settle();
        let shown = shell
            .read(|root| root.app.world_page.selected())
            .expect("a note");
        let path = move |shell: &mut Shell| {
            shell.read_app(move |app| {
                let index = app.lookup.index().unwrap();
                index
                    .position(shown)
                    .map(|at| index.items[at].entry.path.clone())
            })
        };
        assert_eq!(path(&mut shell), Some(format!("Places/{file}")));
        press(&mut shell, "world-reader", shown, link);
        let down = shell.update(move |root, _, _| root.pages.world.jump.scroll(shown).offset().y);
        assert_eq!(
            (
                shell.read(|root| root.app.world_page.selected()),
                down < px(-500.0)
            ),
            (Some(shown), true),
            "World: the link in {file} goes to its own Ford heading: {down:?}"
        );
    }
}

/// The main states at the smallest window.
/// The World list finds a note's row in the kit's index (`kit::RowIndex`), not by a scan: with
/// the last of many notes active, a note added above it moves it to another row; the row's menu
/// (Shift+F10, from the search) then copies that note's link, and finding it reads as many ids
/// with 300 notes as with 150.
#[test]
fn world_list_finds_a_moved_note_by_its_id() {
    let visits = |count: usize| {
        let mut shell = world(&format!("world-keys-{count}"), small_size());
        let notes: Vec<Uuid> = (0..count)
            .map(|at| {
                entry(
                    &mut shell,
                    &format!("Stops/Stop {at:03}.md"),
                    &format!("Stop {at:03}"),
                    "location",
                    "",
                )
            })
            .collect();
        let last = *notes.last().expect("notes");
        shell.reload_index(Some(last));
        shell.update_app(move |app| app.world_page.press_note(last));
        // The first move from the search starts at the open note.
        shell.click("Search the world");
        shell.press("down");
        let added = entry(
            &mut shell,
            "Stops/Stop 000a.md",
            "Stop 000a",
            "location",
            "",
        );
        shell.reload_index(Some(added));
        crate::gui::kit::key_list::take_visits();
        shell.press("shift-f10");
        let found = crate::gui::kit::key_list::take_visits();
        shell.expect_bounds("Open in Lookup", "the moved note's menu is open");
        shell.press("enter");
        let link = shell.read_app(move |app| {
            let index = app.lookup.index().expect("the notes");
            index.link_to(index.position(last).expect("the note"))
        });
        let clipboard = shell.clipboard_text();
        assert_eq!(
            clipboard,
            Some(link),
            "the menu copied the moved note's link"
        );
        found
    };
    let (small, large) = (visits(150), visits(300));
    assert!(small > 0, "the keys looked the note up");
    assert_eq!(
        small, large,
        "finding the moved note reads as many ids with 300 notes"
    );
}

#[test]
fn world_at_960() {
    let mut shell = world("world-places", small_size());
    let rook = entry(
        &mut shell,
        "NPCs/Rook Ambry.md",
        "Rook Ambry",
        "npc",
        "  in: '[[Ashfall Keep]]'\n",
    );
    let keep = entry(
        &mut shell,
        "Locations/Ashfall Keep.md",
        "Ashfall Keep",
        "location",
        "",
    );
    shell.reload_index(Some(rook));
    // The list's keys (`kit::Keys`): Down from the search goes into the list, Enter opens the
    // row; a group's heading is no stop, so Down and Enter open the other note. Shift+F10 opens
    // the row's menu with Copy link on the keyboard; Enter copies the note's `[[link]]`. A
    // right-click opens the same menu, and a middle click opens the note in Lookup.
    let selected = |shell: &mut Shell| shell.selected_world_note();
    shell.click("Search the world");
    shell.press("down enter");
    let first = selected(&mut shell).expect("Enter opened a note");
    assert!(first == rook || first == keep, "a note, not a heading");
    shell.press("down enter");
    let second = selected(&mut shell).expect("a note is open");
    assert!(
        second != first && (second == rook || second == keep),
        "Down skipped the heading to the other note"
    );
    let more = shell.expect_unclipped("More actions for the selected row");
    let selected_row =
        shell.expect_unclipped(&format!("id:world-note-{}", second.as_u128() as u64));
    shell.pointer_batch(vec![crate::gui::harness::pointer::hover(more.center())]);
    let image = shell.screenshot();
    let sample = |x| {
        *image.get_pixel(
            f32::from(x) as u32,
            f32::from(selected_row.top() + px(4.)) as u32,
        )
    };
    assert_eq!(
        sample(selected_row.center().x),
        sample(more.center().x),
        "the selection continues behind the menu"
    );
    shell.click("More actions for the selected row");
    shell.expect_unclipped("Open in Lookup");
    shell.press("escape");
    shell.press("shift-f10");
    shell.expect_bounds("Open in Lookup", "the row’s menu is open");
    shell.press("enter");
    let link = shell.read_app(move |app| {
        let index = app.lookup.index().expect("the notes");
        index.link_to(index.position(second).expect("the note"))
    });
    let clipboard = shell.clipboard_text();
    assert_eq!(clipboard, Some(link), "Copy link had the keyboard");
    let row = |note: uuid::Uuid| format!("id:world-note-{}", note.as_u128() as u64);
    shell.expect_copied_on(&row(second));
    shell.right_click(&row(first));
    shell.expect_bounds("Open in Lookup", "a right-click opens it");
    shell.press("escape");
    let at = shell.scroll_into_view(&row(first));
    shell.button_at(at, gpui::MouseButton::Middle, gpui::Modifiers::default());
    let beside = shell.read_app(move |app| {let index = app.lookup.index().expect("the notes");
        let at = index.position(first).expect("the note");
        matches!(app.lookup.showing(), crate::lookup::panel_view::Showing::Entry(shown) if shown == at)});
    assert!(beside, "a middle click opens the note in Lookup");
    assert_eq!(
        selected(&mut shell),
        Some(second),
        "and the open note stays"
    );
    shell.update_app(|app| app.world_page.press_note(rook));
    shell.capture("world-places__01-npc-place__960x640");
    // A middle click on a kit link to an object opens it beside, in Lookup (`kit::Link`), and
    // the open note stays.
    let at = shell.scroll_into_view("Ashfall Keep");
    shell.button_at(at, gpui::MouseButton::Middle, gpui::Modifiers::default());
    let beside = shell.read_app(move |app| {let index = app.lookup.index().expect("the notes");
        let at = index.position(keep).expect("the place");
        matches!(app.lookup.showing(), crate::lookup::panel_view::Showing::Entry(shown) if shown == at)});
    assert!(
        beside,
        "a middle click on the place link opens it in Lookup"
    );
    assert_eq!(selected(&mut shell), Some(rook), "and Rook stays open");
    shell.click("id:world-change-status");
    shell.capture("world-edit-round-trip__04-world-edit-without-run__960x640");
    let save = shell.expect_unclipped("Save status");
    let cancel = shell.expect_unclipped("Cancel status");
    assert!(
        save.top() >= cancel.bottom() || save.left() >= cancel.right(),
        "Save and Cancel stay clear with Lookup open"
    );
    shell.press("escape");
    shell.choose_menu("New ▾", "Generate NPC");
    assert!(
        shell.read_app(|app| app.world_page.has_generated()),
        "World holds the new NPC"
    );
    assert_eq!(
        shell.lookup_entry_name().as_deref(),
        Some("Ashfall Keep"),
        "Lookup keeps the place open"
    );
    shell.capture("world-held-npc__01-held-npc-card__960x640");
}

/// A malformed value is flagged on its line, below the file line and above the values, and
/// reading never changes the file (scenario `file-formats`).
#[test]
fn file_formats_flagged_value() {
    let mut shell = Shell::with_size("file-formats", Seed::Formats, default_size());
    shell.show_page(Page::World);
    shell.expect_index();
    let path = shell.campaign().path.join("NPCs/Malformed.md");
    let before = std::fs::read(&path).unwrap();
    let id = shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        index
            .items
            .iter()
            .find(|item| item.entry.name == "Malformed")
            .map(|item| item.entry.id)
            .expect("the fixture's Malformed note")
    });
    shell.update_app(|app| app.world_page.press_note(id));
    let file = shell.expect_bounds("Show file", "the file line");
    let status = shell.expect_bounds("Change Status", "the Status row");
    assert!(file.bottom() < status.top());
    shell.capture("file-formats__01-flagged-malformed-value__1200x800");
    assert_eq!(
        std::fs::read(&path).unwrap(),
        before,
        "reading never writes"
    );
}

/// An NPC is read as every entry is (`view::show_with_related`): its dice roll for it, and a
/// note link in its words opens the note it names at the heading it names, in World and in
/// Lookup, on the note's first show: a heading World draws (`##`) and one the Reader draws
/// (`###`). Of two headings with one name, the link reaches the first one drawn; a link to a
/// heading the note does not have moves nothing, then or later.
#[test]
fn world_entry_rolls_and_links_to_a_heading() {
    links_to_a_heading("##");
    // Issue 982: the Reader places this heading only once its rows' heights are known, so the
    // request lives until the note's first complete frame.
    links_to_a_heading("###");
    repeated_and_missing_headings();
    headings_the_reader_draws_anywhere();
    a_link_reaches_the_heading_drawn_beside_the_caret();
    a_first_open_of_an_editable_note_reaches_its_heading();
    a_missing_heading_ends_with_the_complete_frame();
    a_request_for_an_unpainted_note_ends_with_another_view("World");
    a_request_for_an_unpainted_note_ends_with_another_view("Lookup");
    two_panes_of_one_note();
    a_heading_in_a_closed_section_does_not_jump();
    links_to_missing_headings_end_at_once();
    a_heading_under_the_selection_ends_the_request();
    a_link_to_the_heading_under_the_caret();
    a_section_mark_and_a_reader_heading_of_one_name();
}

/// The steps of `world_entry_rolls_and_links_to_a_heading`, with the heading at `level`.
fn links_to_a_heading(level: &str) {
    let mut shell = world("world-entry-links", default_size());
    // Each host's quiet frame, asserted together at the end.
    let mut loud = Vec::new();
    let check = splat::content::dice_text::RollLink::d20(
        splat::content::dice_text::D20::Check,
        6,
        "Strength",
    );
    let warden = splat::character::stable_id("NPCs/Gate Warden.md");
    let file = shell.campaign().path.join("NPCs/Gate Warden.md");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        &file,
        splat::content::formats::fixture(
            "World.md",
            &format!(
                "splat_id: {warden}\nsplat_kind: world\nsplat_name: Gate Warden\nsplat_world:\n  type: npc\n"
            ),
            &format!(
                "\n# Gate Warden\n\n{} to lift the gate.\n\n[[Night Watch#Later that night|Night roster]] is hers to keep.\n\n{}",
                check.markdown("+6"),
                "She walks the wall at night.\n\n".repeat(60)
            ),
        )
        .unwrap(),
    )
    .unwrap();
    std::fs::write(
        shell.campaign().path.join("Night Watch.md"),
        format!(
            "# Night Watch\n\n{}{level} Later that night\n\nThe end.\n",
            "Words on a line.\n\n".repeat(60)
        ),
    )
    .unwrap();
    // Plain notes with properties Splat did not write: one it reads, one it cannot.
    std::fs::write(
        shell.campaign().path.join("Harbor Log.md"),
        "---\naliases: Lighthouse\ntags: [harbor, night]\n---\n# Harbor Log\n\nShips came in.\n",
    )
    .unwrap();
    std::fs::write(
        shell.campaign().path.join("Tide Notes.md"),
        "---\naliases: Lighthouse\ntags: harbor: north\n---\n# Tide Notes\n\nThe tide turned.\n",
    )
    .unwrap();
    shell.reload_index(Some(warden));
    shell.update_app(|app| app.world_page.press_note(warden));
    if level == "##" {
        loud.extend(
            crate::gui::pages::reader::entry::quiet_frame(&mut shell, "World, an entry").err(),
        );
    }
    // The dice number rolls for this NPC.
    shell.click(Query::link("+6"));
    assert!(
        shell
            .read(|root| {
                assert_eq!(root.app.number_preview().unwrap().entry, "Gate Warden");
                let source = crate::rolls::RollSource::file(
                    "Gate Warden",
                    crate::lookup::Folder::Campaign,
                    crate::lookup::NoteFile::new(warden, "NPCs/Gate Warden.md"),
                );
                crate::rolls::plain::preview_words(&root.ctx, &source, &[&check])
            })
            .is_some(),
        "the dice link rolled for Gate Warden"
    );
    shell.expect_unclipped("id:rail-preview");
    assert!(shell.has_text(|words| words.ends_with(" Strength check")));
    if level == "##" {
        shell.capture("world-entry-links__01-npc-with-dice-and-link__1200x800");
    }
    // The note link opens Night Watch in World, scrolled to its heading.
    shell.click(Query::link("Night roster"));
    let night = shell.read_app(|app| {
        app.lookup
            .index()
            .and_then(|index| {
                index
                    .items
                    .iter()
                    .find(|item| item.entry.name == "Night Watch")
                    .map(|item| item.entry.id)
            })
            .expect("the Night Watch note")
    });
    assert_eq!(
        shell.selected_world_note(),
        Some(night),
        "the link opened Night Watch in World"
    );
    shell.settle();
    let offset = |shell: &mut Shell, id: Uuid| {
        shell.update(|root, _, _| root.pages.world.jump.scroll(id).offset().y)
    };
    let night_at = offset(&mut shell, night);
    assert!(
        night_at < px(-200.0),
        "the reader scrolled to Later that night: {night_at:?}"
    );
    if level == "##" {
        shell.capture("world-entry-links__02-note-at-its-heading__1200x800");
    }
    // The window's Back returns to the note the link was followed from, and Forward to the
    // note, at its place.
    shell.press("alt-left");
    assert_eq!(
        shell.selected_world_note(),
        Some(warden),
        "Alt+Left returns to Gate Warden"
    );
    shell.press("alt-right");
    assert_eq!(
        (shell.selected_world_note(), offset(&mut shell, night)),
        (Some(night), night_at),
        "Alt+Right returns to Night Watch at its heading"
    );
    // Each note keeps its own place: another long note opens at its top, and the first one
    // comes back where the DM left it.
    shell.update_app(|app| app.world_page.press_note(warden));
    assert_eq!(
        offset(&mut shell, warden),
        px(0.0),
        "Gate Warden opens at its top"
    );
    shell.update_app(|app| app.world_page.press_note(night));
    assert_eq!(
        offset(&mut shell, night),
        night_at,
        "Night Watch keeps its place"
    );
    // Lookup's search for the heading opens the note at it, on the note's first show there.
    shell.click_through(&["Timeline", "Lookup"]);
    shell.insert_text("Later that night");
    assert_eq!(
        shell.lookup_entry_name().as_deref(),
        Some("Night Watch"),
        "Lookup opened the heading's note"
    );
    let lookup_at = shell.update(|root, _, _| root.pages.lookup.jump.scroll(night).offset().y);
    assert!(
        lookup_at < px(-200.0),
        "Lookup scrolled to Later that night ({level}): {lookup_at:?}"
    );
    if level == "##" {
        loud.extend(
            crate::gui::pages::reader::entry::quiet_frame(&mut shell, "Lookup, a plain note").err(),
        );
    }
    // With Lookup open and the keyboard on the Timeline page, Alt+Left steps the window, and
    // Lookup keeps its entry.
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    shell.press("alt-left");
    assert_eq!(
        shell.read_app(|app| (app.page, app.world_page.selected())),
        (crate::Page::World, Some(night)),
        "Alt+Left goes back from Timeline to Night Watch"
    );
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Night Watch"));
    if level == "##" {
        plain_note_properties(&mut shell);
    }
    assert_eq!(loud, Vec::<String>::new(), "each host's quiet frame");
}

/// A plain note's properties wait closed above its text and open to their values; a note whose
/// properties do not parse still shows its text, under a warning that names the line.
fn plain_note_properties(shell: &mut Shell) {
    let drawn = |shell: &mut Shell, words: &str| shell.has_text(|text| text.contains(words));
    shell.click("World");
    let harbor = crate::world::note_id("Harbor Log.md");
    shell.update_app(|app| app.world_page.press_note(harbor));
    assert!(drawn(shell, "Ships came in."), "Harbor Log is open");
    assert!(
        !drawn(shell, "aliases: Lighthouse"),
        "the properties start closed"
    );
    shell.click("Properties");
    assert!(
        drawn(shell, "aliases: Lighthouse") && drawn(shell, "tags: harbor"),
        "the open properties show each value"
    );
    shell.capture("world-entry-links__03-plain-note-properties__1200x800");
    let property = shell
        .text_bounds(|text| text == "aliases: Lighthouse")
        .unwrap();
    shell.drag(
        gpui::point(property.left(), property.center().y),
        gpui::point(property.right() - px(0.5), property.center().y),
    );
    assert_eq!(
        super::super::reader::tests::copy(shell),
        "aliases: Lighthouse"
    );
    let path = shell.campaign().path.join("Harbor Log.md");
    let before = std::fs::read(&path).unwrap();
    shell.click(Query::under(
        ("world-reader", harbor.as_u128() as u64),
        "Give this note a type",
    ));
    for label in [
        "Make NPC…",
        "Make location…",
        "Make organization…",
        "Make event…",
        "Make storyline…",
    ] {
        shell.click(label);
        shell.expect_unclipped("Keep plain note");
        shell.press("enter");
        assert_eq!(
            std::fs::read(&path).unwrap(),
            before,
            "the first choice keeps the note plain"
        );
    }
    shell.type_in("Another type", "faction");
    shell.press("enter");
    shell.expect_unclipped("Make faction");
    shell.press("escape");
    assert_eq!(
        std::fs::read(&path).unwrap(),
        before,
        "Enter in Another type asks first"
    );
    let undo_type = undo_words(crate::design::outcome::Verb::Change, "Type");
    let mut board = crate::canvas::Board::create(&shell.campaign().path, "Harbor").unwrap();
    board.add("Harbor Log.md", None, 20, 40, 240, 280).unwrap();
    shell.choose_menu("Make NPC…", "Make NPC");
    shell.reload_index(None);
    let assigned = note_id(shell, "Harbor Log");
    assert_ne!(assigned, harbor);
    assert_eq!(shell.selected_world_note(), Some(assigned));
    shell.expect_unclipped(&undo_type);
    let card = board
        .add("Harbor Log.md", Some(assigned), 300, 40, 240, 280)
        .unwrap();
    shell.click(&undo_type);
    shell.settle();
    assert!(
        drawn(shell, "Harbor.canvas"),
        "the board needs the assigned ID"
    );
    board.remove_card(&card).unwrap();
    shell.click(&undo_type);
    shell.reload_index(Some(harbor));
    assert_eq!(shell.selected_world_note(), Some(harbor));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let tide = crate::world::note_id("Tide Notes.md");
    shell.update_app(|app| app.world_page.press_note(tide));
    assert!(
        drawn(shell, "The tide turned.") && drawn(shell, "cannot be read (line 3)."),
        "the note opens under its warning"
    );
    shell.capture("world-entry-links__04-plain-note-properties-unread__1200x800");
}

/// A plain note read in World and in Lookup, as Obsidian shows it (invented words). A folded
/// callout opens and closes by its fold control: by the mouse, and by Tab to it and Enter or
/// Space. A find opens it while the words it shows match (not a comment's, and across a bold
/// mark), and closes it again with the bar. A callout inside a closed one keeps the DM's state.
/// The note's embeds draw the embedded words under `From` and a link to the note; an embed of
/// the note itself, of no note, of a name two notes share and of a heading inside a comment
/// each says why it shows nothing. A link in an embed goes where the embedded note says. The
/// state is that reader's: Lookup's reader of the note starts as written. In a long note, the
/// find counts and visits an embed's match in its place, drawn or not, and Tab brings a far
/// fold control into view. Nothing is written to the note. Captures at 960 × 1080.
#[test]
fn plain_note_folds_and_embeds() {
    let mut shell = world("world-entry-links", size(px(960.0), px(1080.0)));
    let shell = &mut shell;
    for (path, words) in [
        (
            "Ferry Landing.md",
            "# Ferry Landing\n\nAn iron gate on the north road.\n",
        ),
        (
            "Gatehouse.md",
            "# Gatehouse\n\nThe gatehouse is shut.\n\n## Gate\n\nThe gatehouse gate.\n\n\
             ## Guards\n\nTwo guards stand watch at night. See [[#Gate|the gate]].\n",
        ),
        (
            "Riddle.md",
            "# Riddle\n\n%%\n## Answer\n\nThe answer is fog.\n%%\n",
        ),
        ("Places/Twin.md", "# Twin\n\nThe near twin.\n"),
        ("NPCs/Twin.md", "# Twin\n\nThe far twin.\n"),
        (
            "Vault.md",
            "# Vault\n\n> [!secret]- The vault code\n> Seven, four, nine.\n> The culprit is Ada. \
             %%needle%%\n\n> [!note]- Outer\n> A **brass** lamp.\n>\n> > [!tip]+ Inner\n> > Inner words.\n\n\
             ## Approach\n\n![[Ferry Landing]]\n\n![[Gatehouse#Guards]]\n\n![[Riddle#Answer]]\n\n![[Vault]]\n\n\
             ![[Nowhere]]\n\n![[Twin]]\n\n## Gate\n\nThe vault gate.\n",
        ),
        (
            "Long Vault.md",
            &format!(
                "# Long Vault\n\n{}![[Gatehouse#Guards]]\n\n{}The vault watch.\n\n\
                 > [!secret]- Far code\n> Far words.\n",
                (1..=100)
                    .map(|n| format!("Quiet line {n}.\n\n"))
                    .collect::<String>(),
                (101..=200)
                    .map(|n| format!("Quiet line {n}.\n\n"))
                    .collect::<String>(),
            ),
        ),
    ] {
        let file = shell.campaign().path.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, words).unwrap();
    }
    let vault = crate::world::note_id("Vault.md");
    shell.reload_index(Some(vault));
    let file = shell.campaign().path.join("Vault.md");
    let written = std::fs::read_to_string(&file).unwrap();
    shell.update_app(move |app| app.world_page.press_note(vault));
    let drawn =
        |shell: &mut Shell, words: &str| shell.texts().iter().any(|(text, _)| text.contains(words));
    let fold = "Callout: Secret \u{b7} The vault code";
    let code = "Seven, four, nine.";
    let mut loud = Vec::new();
    for host in ["World", "Lookup"] {
        if host == "Lookup" {
            shell.click("Timeline");
            look_up(shell, "Vault");
        }
        assert!(
            !drawn(shell, code),
            "{host}: a folded callout shows its title only"
        );
        for (words, why) in [
            ("An iron gate on the north road.", "the whole note"),
            ("Two guards stand watch at night.", "the note's heading"),
            ("This note embeds itself (Vault)", "the note itself"),
            ("No note is named Nowhere", "no note"),
            ("2 notes are named Twin", "two notes"),
            ("Riddle has no heading", "a heading inside a comment"),
        ] {
            assert!(
                drawn(shell, words),
                "{host}: the embed of {why}: {words}: {:?}",
                shell.texts()
            );
        }
        for (words, why) in [
            ("The gatehouse is shut.", "words above the heading"),
            ("in Write.", "a control this reader does not have"),
            ("The answer is fog.", "a comment's words"),
        ] {
            assert!(!drawn(shell, words), "{host}: an embed leaves out {why}");
        }
        loud.extend(crate::gui::pages::reader::entry::quiet_frame(shell, host).err());
        shell.click(fold);
        assert!(
            drawn(shell, code) && shell.bounds(&format!("{fold} (open)")).is_some(),
            "{host}: the fold control opens the callout"
        );
        if host == "World" {
            shell.capture("world-plain-note__01-callout-open-and-embeds__960x1080");
        }
        shell.click(fold);
        assert!(!drawn(shell, code), "{host}: and closes it");
        // Tab reaches the fold control (from the stop before it); Enter opens the callout,
        // Space closes it.
        let focused = format!("{}{fold}", crate::gui::kit::markdown::FOCUSED);
        shell.press("shift-tab");
        shell.expect_no_target(&focused, &format!("{host}: the keyboard left it"));
        let mut reached = false;
        for _ in 0..40 {
            shell.press("tab");
            if shell.bounds(&focused).is_some() {
                reached = true;
                break;
            }
        }
        assert!(reached, "{host}: Tab reaches the fold control");
        shell.press("enter");
        assert!(drawn(shell, code), "{host}: Enter opens the callout");
        shell.press("space");
        assert!(!drawn(shell, code), "{host}: Space closes it");
        // A find's words that match only inside the closed callout open it, and are counted;
        // the bar's Escape closes it again.
        shell.press("ctrl-f");
        shell.type_text("four, nine");
        assert!(
            drawn(shell, code) && drawn(shell, "1 of 1"),
            "{host}: the find opens the callout it matches in: {:?}",
            shell.texts()
        );
        shell.press("escape");
        assert!(
            !drawn(shell, code),
            "{host}: the callout closes with the bar"
        );
        // A find matches the words a reader shows: a comment's words open nothing, and words
        // across a bold mark open the callout they are in.
        let lamp = "A brass lamp.";
        shell.press("ctrl-f");
        shell.type_text("needle");
        assert!(
            drawn(shell, "No matches") && !drawn(shell, code),
            "{host}: a comment's words open no callout: {:?}",
            shell.texts()
        );
        shell.press("ctrl-f");
        shell.type_text("brass lamp");
        assert!(
            drawn(shell, lamp) && drawn(shell, "1 of 1"),
            "{host}: the find opens the callout its shown words match in: {:?}",
            shell.texts()
        );
        shell.press("escape");
        assert!(!drawn(shell, lamp), "{host}: and it closes with the bar");
        // The DM closes a callout inside a closed one: it stays closed while its outer one
        // closes and opens again.
        let (outer, inner) = ("Callout: Note \u{b7} Outer", "Callout: Tip \u{b7} Inner");
        shell.click(outer);
        assert!(
            drawn(shell, "Inner words."),
            "{host}: the inner callout is open as written"
        );
        shell.click(inner);
        assert!(!drawn(shell, "Inner words."), "{host}: the DM closes it");
        shell.click(outer);
        shell.click(outer);
        assert!(
            drawn(shell, lamp) && !drawn(shell, "Inner words."),
            "{host}: the inner callout stays closed"
        );
        shell.click(outer);
        shell.press("ctrl-f ctrl-a backspace escape");
        shell.click("Section: Approach");
        assert!(
            !drawn(shell, "An iron gate") && drawn(shell, "The vault gate."),
            "{host}: only the first section folds"
        );
        shell.capture(&format!("world-plain-note__folded-{host}__960x1080"));
        shell.press("ctrl-f");
        shell.update(|_, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("iron gate".into()));
        });
        shell.press("ctrl-v");
        assert!(
            drawn(shell, "An iron gate") && drawn(shell, "1 of 1"),
            "{host}: Find opens a fold for an embed"
        );
        shell.press("escape");
        assert!(
            !drawn(shell, "An iron gate"),
            "{host}: the embedded match folds again"
        );
        shell.click("Section: Approach");
        // Leave World's callout open. Lookup's reader of the note starts as written.
        if host == "World" {
            shell.click(fold);
            assert!(drawn(shell, code), "World: open again");
            // A link in an embed goes where the embedded note says: Gatehouse's own gate, not
            // the Vault's.
            shell.click("the gate");
            assert_eq!(
                shell.read(|root| root.app.world_page.selected()),
                Some(crate::world::note_id("Gatehouse.md")),
                "World: the embed's link opens the embedded note's heading"
            );
        }
    }
    // The embed's `From` link opens the embedded note.
    shell.click("Ferry Landing");
    assert_eq!(
        shell.lookup_entry_name().as_deref(),
        Some("Ferry Landing"),
        "the From link opens the embedded note"
    );
    shell.update_app(|app| {
        app.lookup.clear_search();
        app.lookup.open = false;
    });
    look_up(shell, "Vault");
    shell.click("the gate");
    assert_eq!(
        shell.lookup_entry_name().as_deref(),
        Some("Gatehouse"),
        "Lookup: the embed's link opens the embedded note's heading"
    );
    // Lookup shows a note with none of the long note's words.
    shell.update_app(|app| {
        app.lookup.clear_search();
        app.lookup.open = false;
    });
    look_up(shell, "Ferry Landing");
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        written,
        "a fold and a find write nothing"
    );
    // A long note in World: Tab brings a fold control far down into view; the find counts
    // and visits the match in an embed in its place, while the embed is not drawn.
    shell.click("World");
    let long = crate::world::note_id("Long Vault.md");
    shell.update_app(move |app| app.world_page.press_note(long));
    let far = format!(
        "{}Callout: Secret \u{b7} Far code",
        crate::gui::kit::markdown::FOCUSED
    );
    let mut reached = None;
    for _ in 0..40 {
        shell.press("tab");
        if let Some(bounds) = shell.bounds(&far) {
            reached = Some(bounds);
            break;
        }
    }
    let reached = reached.expect("Tab reaches the far fold control");
    assert!(
        reached.top() >= px(0.0) && reached.bottom() <= px(1080.0),
        "Tab brings the far fold control into view: {reached:?}"
    );
    let (guards, watch) = ("Two guards stand watch at night.", "The vault watch.");
    shell.press("ctrl-f");
    shell.type_text("watch");
    let query = shell.expect_unclipped("Find");
    assert!(
        query.bottom() <= shell.expect_unclipped("Find options").top(),
        "a narrow reader gives the query its own line"
    );
    shell.expect_unclipped("Close find");
    assert!(
        drawn(shell, "1 of 2") && drawn(shell, guards) && !drawn(shell, watch),
        "the first match is the embed's, counted while it was not drawn: {:?}",
        shell.texts()
    );
    shell.press("enter");
    assert!(
        drawn(shell, "2 of 2") && drawn(shell, watch) && !drawn(shell, guards),
        "Next goes on to the words below the embed: {:?}",
        shell.texts()
    );
    shell.press("escape");
    assert_eq!(loud, Vec::<String>::new(), "each host's quiet frame");
}

/// One placement for all of a plain note's sections (issue 1003): World and Lookup draw the
/// note as one document with its headings in it, so a note of many short linked sections builds
/// the rows near the view, as many at 180 sections as at 60, and a quiet frame makes no text.
/// Tab goes through every section's link in order, from the first to the last and out of the
/// note, and Shift+Tab back.
#[test]
fn plain_sections_build_their_tab_rows() {
    use crate::gui::kit::markdown::rows_built;
    // Each host's quiet frame, asserted together at the end.
    let mut loud = Vec::new();
    for host in ["World", "Lookup"] {
        let mut counts = Vec::new();
        for sections in [60, 180] {
            let mut shell = world("world-entry-links", default_size());
            let shell = &mut shell;
            let mut body = "# Roadbook\n\n".to_owned();
            for n in 0..sections {
                body.push_str(&format!(
                    "## Room {n}\n\nSee [the ford {n}](https://example.com/ford).\n\n"
                ));
            }
            std::fs::write(shell.campaign().path.join("Roadbook.md"), body).unwrap();
            shell.reload_index(None);
            let id = note_id(shell, "Roadbook");
            shell.update_app(move |app| app.world_page.press_note(id));
            if host == "Lookup" {
                shell.click("Timeline");
                look_up(shell, "Roadbook");
            }
            shell.update(|_, _, cx| cx.notify());
            let built = rows_built(shell);
            counts.push((built.documents, built.built, built.rows));
            loud.extend(crate::gui::pages::reader::entry::quiet_frame(shell, host).err());
            // Tab reaches the first section's link. At 60 sections it walks every link in order to
            // the last, one more Tab leaves the note, and Shift+Tab comes back to the last link.
            // At 180, Tab crosses one section's edge and Shift+Tab goes back across it.
            let focused = || {
                crate::gui::kit::probe::unique_name(|name| {
                    name.starts_with(crate::gui::kit::markdown::FOCUSED)
                })
            };
            let mut first = None;
            for _ in 0..40 {
                shell.press("tab");
                if let Some(name) = focused().filter(|name| name.contains("the ford")) {
                    first = Some(name);
                    break;
                }
            }
            let first = first.unwrap_or_else(|| panic!("{host}: Tab reaches a link"));
            assert!(
                first.ends_with("the ford 0"),
                "{host}: the first link: {first}"
            );
            if sections == 60 {
                for n in 1..sections {
                    shell.press("tab");
                    assert!(
                        focused().is_some_and(|name| name.ends_with(&format!("Section: Room {n}"))),
                        "{host}: Tab reaches heading {n}"
                    );
                    shell.press("tab");
                    let now = focused().unwrap_or_default();
                    assert!(
                        now.ends_with(&format!("the ford {n}")),
                        "{host}: Tab to Room {n}: {now}"
                    );
                }
                shell.press("tab");
                let after = focused();
                assert!(
                    after
                        .as_deref()
                        .is_none_or(|name| !name.contains("the ford")),
                    "{host}: Tab after the last link leaves the note: {after:?}"
                );
                shell.press("shift-tab");
                let back = focused().unwrap_or_default();
                assert!(
                    back.ends_with("the ford 59"),
                    "{host}: Shift+Tab back to the last link: {back}"
                );
            } else {
                shell.press("tab");
                assert!(
                    focused().is_some_and(|name| name.ends_with("Section: Room 1")),
                    "{host}: Tab reaches the heading"
                );
                shell.press("tab");
                let next = focused().unwrap_or_default();
                assert!(
                    next.ends_with("the ford 1"),
                    "{host}: Tab to Room 1: {next}"
                );
                shell.press("shift-tab");
                assert!(
                    focused().is_some_and(|name| name.ends_with("Section: Room 1")),
                    "{host}: Shift+Tab reaches the heading"
                );
                shell.press("shift-tab");
                let back = focused().unwrap_or_default();
                assert!(
                    back.ends_with("the ford 0"),
                    "{host}: Shift+Tab back: {back}"
                );
                // Folding with Space keeps the keyboard on the heading.
                shell.press("tab space tab");
                assert!(
                    focused().is_some_and(|name| name.ends_with("Section: Room 2")),
                    "{host}: Tab skips the folded link"
                );
                let first = shell.text_bounds(|text| text == "Room 1").unwrap();
                let last = shell.text_bounds(|text| text == "Room 2").unwrap();
                shell.drag(
                    gpui::point(first.left() + px(0.5), first.center().y),
                    gpui::point(last.right() - px(0.5), last.center().y),
                );
                let copied = crate::gui::pages::reader::tests::copy(shell);
                assert_eq!(copied, "Room 1\nRoom 2", "{host}: Copy skips hidden words");
            }
        }
        let ((documents, built, rows), (documents_180, built_180, rows_180)) =
            (counts[0], counts[1]);
        assert!(
            documents >= 1
                && documents == documents_180
                && built == built_180
                && built_180 < 60
                && rows_180 > rows,
            "{host}: a plain note builds the rows near the view, as many at 180 sections as \
             at 60 (issue 1003): (documents, rows built, rows) {counts:?}"
        );
    }
    assert_eq!(loud, Vec::<String>::new(), "each host's quiet frame");
}

/// A World note with two `Camp` headings and a link to each name it has and one it lacks: with
/// the caret in the first `Camp`, the link still reaches it. A link to `Ford`, which the note
/// does not have, ends its request, and a `Ford` the DM types later does not move the note.
fn repeated_and_missing_headings() {
    let mut shell = world("world-duplicate-camp", default_size());
    let body = format!(
        "### Camp\n\n[[Fern#Camp|Camp link]]\n\n[[Fern#Ford|Ford link]]\n\n{}### Camp\n\nSecond camp.\n\n{}",
        "On the road.\n\n".repeat(90),
        "After camp.\n\n".repeat(30)
    );
    let id = flat_entry(&mut shell, "NPCs/Fern.md", "Fern", "splat_type: npc", &body);
    // Another note with a `Ford`, far down.
    std::fs::write(
        shell.campaign().path.join("Ford Ledger.md"),
        format!(
            "# Ford Ledger\n\n{}### Ford\n\nThe other ford.\n",
            "A ledger line.\n\n".repeat(60)
        ),
    )
    .unwrap();
    shell.reload_index(Some(id));
    let ledger = note_id(&mut shell, "Ford Ledger");
    shell.update_app(move |app| app.world_page.press_note(id));
    let campaign = shell.campaign().id;
    let caret = move |shell: &mut Shell, words: &'static str| {
        shell.update(move |root, window, cx| {
            let note = root.pages.world.jump.editor(campaign, id, window, cx);
            let at = note.read(cx).words.find(words).unwrap() + 4;
            note.set_caret(at, window, cx);
            note.focus(window, cx);
        });
    };
    let offset =
        |shell: &mut Shell| shell.update(|root, _, _| root.pages.world.jump.scroll(id).offset().y);
    let press = |shell: &mut Shell, link: &str| {
        let seen = shell
            .text_bounds(|words| words.contains(link))
            .unwrap_or_else(|| panic!("{link} is drawn"));
        shell.click_at(gpui::point(seen.left() + px(5.0), seen.center().y));
    };
    caret(&mut shell, "### Camp");
    press(&mut shell, "Camp link");
    let camp = offset(&mut shell);
    assert!(
        camp > px(-500.0) && !shell.has_text(|words| words == "Second camp."),
        "the first Camp stays the target while its heading is open: {camp:?}"
    );
    // A heading the note does not have: the request ends at once, and nothing moves.
    shell.update(|root, _, _| {
        root.pages
            .world
            .jump
            .scroll(id)
            .set_offset(gpui::point(px(0.0), px(0.0)))
    });
    caret(&mut shell, "### Camp");
    press(&mut shell, "Ford link");
    assert_eq!(
        shell.read(|root| root.pages.world.jump.asked.pending()),
        None,
        "a request for a heading the note lacks ends with the note's complete frame"
    );
    let ford = offset(&mut shell);
    assert!(
        ford > px(-500.0),
        "a link to a heading the note lacks moves nothing: {ford:?}"
    );
    // A jump of World's for Fern's Ford while Lookup shows another note with a Ford: Lookup's
    // reader lands only Lookup's jump, and World's ends, as World no longer shows Fern.
    shell.click("Timeline");
    look_up(&mut shell, "Ford Ledger");
    shell.update_and_notify(move |root| {
        let column = root.pages.world.jump.scroll(id);
        root.pages
            .world
            .jump
            .asked
            .ask(id, id, Some("Ford".into()), &column);
    });
    let other = shell.update(move |root, _, _| root.pages.lookup.jump.scroll(ledger).offset().y);
    assert_eq!(
        (
            other,
            shell.read(|root| root.pages.world.jump.asked.pending())
        ),
        (px(0.0), None),
        "another pane's jump does not land in Lookup's reader"
    );
    shell.click("World");
    // The DM types that heading at the end, then moves the caret away: the note stays put.
    shell.update(move |root, window, cx| {
        let note = root.pages.world.jump.editor(campaign, id, window, cx);
        let end = note.read(cx).words.len();
        note.set_caret(end, window, cx);
        note.focus(window, cx);
    });
    shell.type_text("\n\n### Ford\n\nThe ford.\n");
    caret(&mut shell, "### Camp");
    let after = offset(&mut shell);
    assert!(
        after > px(-500.0),
        "a later typed Ford heading does not take the ended request: {after:?}"
    );
    for query in ["[[Fern#Camp", "[[#Camp"] {
        shell.press("ctrl-end enter");
        shell.type_text(query);
        let count = shell.update(move |root, window, cx| {
            root.pages
                .world
                .jump
                .editor(campaign, id, window, cx)
                .link_rows(cx)
        });
        assert_eq!(count, Some(1), "only the first Camp is linkable: {query}");
        if query == "[[#Camp" {
            shell.click_starting("#Camp · ");
        } else {
            shell.press("enter");
        }
        let written = shell.update(move |root, window, cx| {
            let note = root.pages.world.jump.editor(campaign, id, window, cx);
            let column = root.pages.world.jump.scroll(id);
            column.set_offset(gpui::point(px(0.), -column.max_offset().y));
            note.read(cx).words
        });
        assert!(
            written.trim_end().ends_with(&format!("{query}]]")),
            "the selected Camp is written: {query} in {written}"
        );
        shell.press("ctrl-enter");
        assert!(
            offset(&mut shell) > px(-500.),
            "the chosen Camp opens at the first heading: {query}"
        );
    }
}

/// A link to a heading inside a quote, inside a list item, and to a heading with inline marks
/// by its drawn words: each opens its note at the heading, in World and in Lookup, on the
/// note's first show.
fn headings_the_reader_draws_anywhere() {
    let mut shell = world("world-entry-links", default_size());
    let filler = "Words on a line.\n\n".repeat(60);
    let cases = [
        (
            "Quote Note",
            "> ### Under the bridge\n>\n> Quiet water.",
            "Under the bridge",
        ),
        (
            "List Note",
            "- ### Past the gate\n\n  The gate.",
            "Past the gate",
        ),
        (
            "Mark Note",
            "## The **old** mill\n\nThe wheel.",
            "The old mill",
        ),
        // A block id is a landing too (`[[Block Note#^ford-1]]`), and never a heading: the note
        // also opens with a heading `Ford-1`, which the link does not take.
        ("Block Note", "The ford is deep. ^ford-1", "^ford-1"),
        // A relative Markdown link to a note and its heading opens it there: the path is read
        // from the linking note's folder (`NPCs`), and of two notes with one file name the one
        // in that folder opens.
        (
            "Path Note",
            "## Over the hill\n\nThe road.",
            "Over the hill",
        ),
        (
            "Twin Note",
            "## By the ford\n\nThe near twin.",
            "By the ford",
        ),
    ];
    // Each note's file, from the campaign's root.
    let file_of = |name: &str| match name {
        "Twin Note" => format!("NPCs/{name}.md"),
        _ => format!("{name}.md"),
    };
    std::fs::create_dir_all(shell.campaign().path.join("Places")).unwrap();
    std::fs::create_dir_all(shell.campaign().path.join("NPCs")).unwrap();
    std::fs::write(
        shell.campaign().path.join("Places/Twin Note.md"),
        format!("# Twin Note\n\nThe far twin.\n\n## By the ford\n\n{filler}"),
    )
    .unwrap();
    let mut links = String::from("\n# Linker\n\n");
    for (name, heading, words) in cases {
        let top = match name {
            "Block Note" => "## Ford-1\n\nThe bank.\n\n",
            _ => "",
        };
        std::fs::write(
            shell.campaign().path.join(file_of(name)),
            format!("# {name}\n\n{top}{filler}{heading}\n\n{filler}"),
        )
        .unwrap();
        match name {
            "Path Note" => links.push_str(&format!("[To {name}](<../{name}.md#{words}>)\n\n")),
            "Twin Note" => links.push_str(&format!("[To {name}](<{name}.md#{words}>)\n\n")),
            _ => links.push_str(&format!("[[{name}#{words}|To {name}]]\n\n")),
        }
    }
    let linker = splat::character::stable_id("NPCs/Linker.md");
    let file = shell.campaign().path.join("NPCs/Linker.md");
    std::fs::write(
        &file,
        splat::content::formats::fixture(
            "World.md",
            &format!(
                "splat_id: {linker}\nsplat_kind: world\nsplat_name: Linker\nsplat_world:\n  type: npc\n"
            ),
            &links,
        )
        .unwrap(),
    )
    .unwrap();
    shell.reload_index(Some(linker));
    for (name, _, words) in cases {
        let path = file_of(name);
        let note = shell.read_app(|app| {
            let index = app.lookup.index().expect("the index");
            let found = index.items.iter().find(|item| item.entry.path == path);
            found.unwrap_or_else(|| panic!("the note {path}")).entry.id
        });
        shell.update_app(move |app| app.world_page.press_note(linker));
        shell.click(Query::link(&format!("To {name}")));
        let world = shell.update(move |root, _, _| root.pages.world.jump.scroll(note).offset().y);
        assert!(
            world < px(-200.0),
            "World opens {name} at {words}: {world:?}"
        );
        if words.starts_with('^') || name == "Twin Note" {
            // A search finds words, not a block's id; the two twins share a heading's words.
            continue;
        }
        shell.click("Timeline");
        shell.update_app(|app| {
            app.lookup.clear_search();
            app.lookup.open = false;
        });
        shell.click("Lookup");
        shell.insert_text(words);
        let lookup = shell.update(move |root, _, _| root.pages.lookup.jump.scroll(note).offset().y);
        assert!(
            lookup < px(-200.0),
            "Lookup opens {name} at {words}: {lookup:?}, {:?} {:?}",
            shell.lookup_entry_name(),
            shell.lookup_query()
        );
        shell.click("World");
    }
}

/// The held NPC's card names the campaign's table it used; the table's link opens that note,
/// and a bad table's `Open Names.md` does too (scenario `generator-tables`: the card leaves
/// a note link, which the frame logic opens in Lookup by its path).
#[test]
fn world_card_table_links_open_the_note() {
    let mut shell = world("generator-tables", default_size());
    let names = shell.campaign().path.join("Names.md");
    std::fs::write(
        &names,
        "# Names\n\n<!-- splat:rolls key=npc-name dice=1d2 -->\n\n| d2 | Name |\n|---|---|\n| 1-2 | Tally |\n",
    )
    .unwrap();
    shell.reload_index(None);
    shell.click_through(&["New ▾", "Generate NPC"]);
    assert_eq!(
        shell.read_app(|app| app.world_page.held_npc().map(str::to_owned)),
        Some("Tally".to_owned())
    );
    shell.capture("generator-tables__01-generator-campaign-table__1200x800");
    let showing = |shell: &mut Shell| {
        shell.read_app(|app| match app.lookup.showing() {
            crate::lookup::panel_view::Showing::Entry(at) => app
                .lookup
                .index()
                .map(|index| index.items[at].entry.name.clone()),
            _ => None,
        })
    };
    shell.click("Names.md");
    assert!(shell.lookup_open(), "Lookup opens");
    assert_eq!(
        showing(&mut shell).as_deref(),
        Some("Names"),
        "the table's note"
    );
    assert_eq!(
        shell.lookup_query(),
        "",
        "the note opens by its path, not by a search"
    );
    shell.press("escape");
    shell.click("Discard");
    std::fs::write(
        &names,
        "# Names\n\n<!-- splat:rolls key=npc-name dice=1d6 -->\n\n| d6 | Name |\n|---|---|\n| 1 | Tally |\n",
    )
    .unwrap();
    shell.reload_index(None);
    shell.click_through(&["New ▾", "Generate NPC"]);
    shell.capture("generator-tables__02-generator-bad-table__1200x800");
    shell.click("Open Names.md");
    assert!(shell.lookup_open(), "Lookup opens");
    assert_eq!(showing(&mut shell).as_deref(), Some("Names"));
}

/// A table whose first column is a die range rolls with no marker (row 15); its result stays
/// beside it with Copy and Add to Log (row 14); `Add to roll tables` writes its marker with a
/// key no other table has, and its Undo puts back that note's bytes alone (A, an unrelated B,
/// Undo of A).
#[test]
fn world_table_rolls_with_no_marker() {
    let mut shell = world("world-roll-table", size(px(960.0), px(1080.0)));
    let table = "\n## Gifts\n\n| d6 | Gift |\n| --- | --- |\n| 1-2 | A copper bell |\n| 3-4 | A dried flower |\n| 5-6 | A clay token |\n";
    let notes = [
        ("Factions/Bell Keepers.md", "Bell Keepers"),
        ("Factions/Mill Guild.md", "Mill Guild"),
    ]
    .map(|(path, name)| {
        let id = entry(&mut shell, path, name, "faction", "");
        let file = shell.campaign().path.join(path);
        let mut words = std::fs::read_to_string(&file).unwrap();
        words.push_str(table);
        std::fs::write(&file, words).unwrap();
        (id, file)
    });
    let [(keepers, keepers_path), (guild, guild_path)] = notes;
    // A's file also holds the same table where no reader draws it, before the drawn one: in an
    // Obsidian comment and in code. The marker must not go on either.
    let hidden = "\n%%\n| d6 | Gift |\n| --- | --- |\n| 1-2 | A copper bell |\n| 3-4 | A dried flower |\n| 5-6 | A clay token |\n%%\n\n```\n| d6 | Gift |\n| --- | --- |\n| 1-2 | A copper bell |\n| 3-4 | A dried flower |\n| 5-6 | A clay token |\n```\n";
    let words = std::fs::read_to_string(&keepers_path).unwrap();
    std::fs::write(
        &keepers_path,
        words.replacen("\n## Gifts\n", &format!("{hidden}\n## Gifts\n"), 1),
    )
    .unwrap();
    shell.reload_index(Some(guild));
    shell.update_app(move |app| app.world_page.press_note(keepers));
    let result = crate::gui::kit::markdown::ROLL_RESULT;
    shell.expect_no_target(result, "no roll before the press");
    shell.click("Roll 1d6");
    shell.expect_bounds(result, "a table with no marker rolls");
    shell.capture("world-roll-table__01-rolled-with-no-marker__960x1080");
    // Frames where the table did not change make no roll rows: they were made when the table
    // was read (`parse::Rolls::of`).
    let made = || crate::gui::kit::markdown::ROLLS_MADE.with(std::cell::Cell::get);
    shell.settle();
    let before = made();
    shell.settle();
    shell.settle();
    assert_eq!(
        made(),
        before,
        "an unchanged table makes no roll rows on a redraw"
    );
    shell.click("Your roll for Gift");
    shell.type_text("x");
    assert!(
        shell.shows_text("Enter"),
        "show how to use the physical die"
    );
    shell.press("enter");
    shell.expect_no_target(
        "Copy the roll on Gift",
        "an input error has no roll to copy",
    );
    shell.expect_no_target(
        "Add the roll on Gift to the Log",
        "an input error cannot be logged",
    );
    shell.press("ctrl-a ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some("x"));
    shell.type_text("2");
    shell.press("enter");
    shell.expect_unclipped(&format!("{result}: Typed 2 on 1d6: A copper bell"));
    // Copy gives the result's words; Add to Log opens the note's Log line with them.
    shell.click("Copy the roll on Gift");
    shell.expect_unclipped("Copied");
    let copied = shell.clipboard_text().unwrap_or_default();
    assert!(
        ["A copper bell", "A dried flower", "A clay token"]
            .iter()
            .any(|gift| copied.contains(gift)),
        "Copy gives the roll's words: {copied:?}"
    );
    let unlogged = std::fs::read_to_string(&keepers_path).unwrap();
    shell.click(Query::under("world-add-to-log", "Add to Log"));
    shell.insert_text("Keep this account");
    shell.click("Add the roll on Gift to the Log");
    shell.settle();
    assert!(
        shell.has_text(|text| text.contains("before adding this roll")),
        "a roll cannot silently replace a Log draft"
    );
    shell.click("Discard Log line");
    let undo_log = undo_words(crate::design::outcome::Verb::Discard, "Log line");
    shell.expect_unclipped(&undo_log);
    shell.click("Add the roll on Gift to the Log");
    shell.expect_no_target(&undo_log, "a new roll replaces the discarded draft");
    shell.expect_bounds(result, "the result stays while the Log line is open");
    shell.press("enter");
    let logged = std::fs::read_to_string(&keepers_path).unwrap();
    assert!(
        logged.contains(&format!("- {copied}")),
        "Add to Log writes the roll's words: {logged}"
    );
    // The result is the table's: a change elsewhere in the note (its Log line) keeps it.
    shell.settle();
    shell.expect_bounds(
        result,
        "the result stays after a change elsewhere in the note",
    );
    // A fold of its section hides the table's rows and keeps the table, its controls and its
    // result: opened again, the result is there.
    let gifts = crate::gui::kit::probe::find_all("Section: Gifts");
    let [gifts] = gifts[..] else {
        panic!("one control on Gifts: {gifts:?}");
    };
    shell.click_at(gifts.center());
    assert!(
        shell.bounds(result).is_none() && shell.bounds("Roll 1d6").is_none(),
        "the folded section's table is hidden"
    );
    shell.click_at(gifts.center());
    shell.expect_bounds(result, "the result stays through a fold");
    shell.click("Undo add Log line");
    assert_eq!(std::fs::read_to_string(&keepers_path).unwrap(), unlogged);
    // A: the table's marker goes on the line above the drawn table, not on a hidden copy.
    let roll = shell.expect_unclipped("Roll 1d6").center();
    shell.click("Add Gift to roll tables");
    shell.settle();
    assert_eq!(
        shell.expect_unclipped("Roll 1d6").center(),
        roll,
        "a saved marker keeps Roll in place"
    );
    let marked = std::fs::read_to_string(&keepers_path).unwrap();
    assert!(
        marked.contains("## Gifts\n\n<!-- splat:rolls key=gift dice=1d6 -->\n\n| d6 | Gift |"),
        "the marker is written above the drawn table: {marked}"
    );
    assert!(
        marked.contains(hidden),
        "the hidden copies stay as they were: {marked}"
    );
    assert!(
        shell.bounds("Add Gift to roll tables").is_none() && shell.bounds("Roll 1d6").is_some(),
        "a marked table rolls by its marker and offers no second one"
    );
    shell.capture("world-roll-table__02-marked__960x1080");
    // B, an unrelated note: a table with the same words takes the next free key.
    shell.update_app(move |app| app.world_page.press_note(guild));
    shell.click("Add Gift to roll tables");
    let guild_marked = std::fs::read_to_string(&guild_path).unwrap();
    assert!(
        guild_marked
            .contains("## Gifts\n\n<!-- splat:rolls key=gift_2 dice=1d6 -->\n\n| d6 | Gift |"),
        "a second table takes a key of its own: {guild_marked}"
    );
    // Undo of A, after B's change: A's bytes come back, and B keeps its marker.
    shell.update_app(move |app| app.world_page.press_note(keepers));
    shell.click("Undo add roll table");
    assert_eq!(
        std::fs::read_to_string(&keepers_path).unwrap(),
        unlogged,
        "Undo puts back the note's exact bytes"
    );
    assert_eq!(
        std::fs::read_to_string(&guild_path).unwrap(),
        guild_marked,
        "the other note keeps its marker"
    );
}

/// World and Lookup own separate edits, even while both readers are hidden.
#[test]
fn the_world_draft_link_opens_its_reader() {
    for (width, height) in [(960, 1080), (1920, 1080)] {
        let mut shell = world("world-rail", size(px(width as f32), px(height as f32)));
        let home = "The Old Watchtower Above the Narrows";
        let watch = entry(
            &mut shell,
            "Factions/Garrow Watch.md",
            "Garrow Watch",
            "faction",
            &format!("  home: '[[{home}]]'\n"),
        );
        let ferry = entry(
            &mut shell,
            "Factions/Reed Ferry.md",
            "Reed Ferry",
            "faction",
            "",
        );
        shell.reload_index(Some(watch));
        shell.update_app(|app| app.world_page.press_note(ferry));
        look_up(&mut shell, "Garrow Watch");
        shell.type_in("id:lookup-world-change-status", "Waiting");
        shell.capture(&format!("world-rail__02-lookup-edit__{width}x{height}"));
        shell.screen_reader();
        assert_eq!(
            shell.accessible("Link", "World draft")["description"],
            "Resume editing the note in Lookup."
        );
        let change = shell.expect_unclipped("id:lookup-world-change-home");
        let value = shell
            .text_bounds(|text| text.contains(home))
            .expect("Home base");
        assert!(
            value.right() <= change.left() && value.top() < change.bottom(),
            "The Home base wraps beside its action in Lookup: {value:?}, {change:?}"
        );
        shell.click_through(&["Close Lookup", "World draft"]);
        assert_eq!(shell.selected_world_note(), Some(ferry));
        assert_eq!(shell.lookup_entry_name().as_deref(), Some("Garrow Watch"));
        assert!(shell.lookup_open() && shell.has_target("Status"));
        assert!(shell.read_app(|app| {
            app.lookup
                .reader
                .field_words(crate::world::InlineField::Status)
                == Some("Waiting")
        }));
        shell.click_through(&["Close Lookup", "Change Status"]);
        shell.type_text("Docked");
        shell.capture(&format!("world-rail__03-world-edit__{width}x{height}"));
        assert_eq!(
            shell.accessible("Button", "World draft")["expanded"],
            false,
            "two readers offer a choice"
        );
        shell.click_through(&["Library", "World draft"]);
        assert_eq!(shell.accessible("Button", "World draft")["expanded"], true);
        shell.expect_unclipped("Reed Ferry · World");
        shell.expect_unclipped("Garrow Watch · Lookup");
        shell.capture(&format!("world-rail__01-choose__{width}x{height}"));
        shell.click("Garrow Watch · Lookup");
        assert_eq!(shell.page(), Page::Library);
        assert_eq!(shell.lookup_entry_name().as_deref(), Some("Garrow Watch"));
        shell.expect_unclipped("Status");
        shell.click_through(&["Close Lookup", "World draft", "Reed Ferry · World"]);
        assert_eq!(shell.page(), Page::World);
        assert_eq!(shell.selected_world_note(), Some(ferry));
        assert!(shell.read_app(
            |app| app.lookup.reader.unsaved(watch) && app.world_page.reader.unsaved(ferry)
        ));

        // Clear resets Lookup's view. Its saved Log cannot protect a conflicting prose edit.
        shell.click("Library");
        look_up(&mut shell, "Garrow Watch");
        shell.click("Discard status");
        shell.type_in("Add to Log", "The watch has returned.");
        shell.click("Text");
        shell.press("ctrl-end");
        shell.type_text(" The bridge is closed.");
        let path = shell.campaign().path.join("Factions/Garrow Watch.md");
        let outside = std::fs::read_to_string(&path).unwrap() + "\nOutside edit.\n";
        std::fs::write(path, outside).unwrap();
        shell.update_app(|app| app.lookup.reader.texts().save_pending());
        shell.click("Clear");
        assert!(
            !shell.close_window()
                && shell.has_text(|line| line.contains("Edits to “Garrow Watch” are not saved.")),
            "Lookup keeps the prose conflict after Clear"
        );
    }
}

/// Lookup owns its Log and Status. Its prose shares one history with the page.
#[test]
fn world_log_and_inline_fields_in_lookup() {
    let mut shell = world("world-log-line", default_size());
    let faction = entry(
        &mut shell,
        "Factions/Garrow Watch.md",
        "Garrow Watch",
        "faction",
        "",
    );
    // The note a link in the text goes to (D5, at the end).
    let ferry = entry(
        &mut shell,
        "Factions/Reed Ferry.md",
        "Reed Ferry",
        "faction",
        "",
    );
    shell.reload_index(Some(faction));
    let campaign = shell.campaign();
    let log_open = |shell: &mut Shell| shell.has_target("Log line for Garrow Watch");
    // Escape in Lookup's Log field ends the line, not Lookup.
    look_up(&mut shell, "Garrow Watch");
    shell.click("Add to Log");
    assert!(log_open(&mut shell), "the Log field opens");
    shell.press("enter");
    assert!(log_open(&mut shell), "an empty line stays open");
    shell.press("escape");
    assert!(shell.lookup_open(), "Escape in the field keeps Lookup open");
    assert!(!log_open(&mut shell), "Escape closes the Log field");
    shell.type_in("Add to Log", "The bridge is clear.");
    shell.press("escape");
    assert!(log_open(&mut shell), "Escape keeps a typed Log line");
    shell.click("Discard Log line");
    assert!(!log_open(&mut shell), "discard closes the field");
    shell.click(&undo_words(
        crate::design::outcome::Verb::Discard,
        "Log line",
    ));
    assert!(log_open(&mut shell));
    shell.click("Log line for Garrow Watch");
    shell.press("ctrl-a ctrl-c");
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some("The bridge is clear.")
    );
    shell.click("Discard Log line");
    shell.press("escape");
    let takes = shell.read_app(|app| app.lookup.reader.takes_escape());
    assert!(
        !shell.lookup_open(),
        "with no field, Escape closes Lookup: takes {takes}"
    );
    // A status entered in Lookup cannot commit the New NPC beneath the panel.
    shell.click_through(&["New ▾", "NPC…"]);
    shell.type_text("Never Submitted");
    look_up(&mut shell, "Garrow Watch");
    shell.expect_no_target("Edit Garrow Watch", "Inline values only");
    shell.type_in("Change Status", "Ready");
    shell.click("Discard status");
    shell.expect_no_target("Save status", "discard closes the field");
    shell.click(&undo_words(crate::design::outcome::Verb::Discard, "Status"));
    shell.press("escape");
    assert!(
        shell.lookup_open()
            && shell.read_app(|app| app
                .lookup
                .reader
                .field_words(crate::world::InlineField::Status)
                == Some("Ready"))
    );
    shell.click("Status");
    shell.press("ctrl-s");
    let path = campaign.path.join("Factions/Garrow Watch.md");
    assert!(std::fs::read_to_string(&path).unwrap().contains("Ready"));
    assert!(shell.read_app(|app| app.world_page.new_fields().0 == "Never Submitted"));
    assert!(!campaign.path.join("NPCs/Never Submitted.md").exists());
    shell.click("Undo change to Status");
    shell.click("Close Lookup");
    shell.update_app(|app| app.world_page.press_note(faction));
    shell.click("Add to Log");
    look_up(&mut shell, "Garrow Watch");
    shell.click("id:lookup-world-change-status");
    assert!(
        log_open(&mut shell),
        "World still shows its independent Log line"
    );
    shell.click("Cancel status");
    assert!(shell.read_app(|app| !app.lookup.reader.has_open_fields()));
    shell.update_app(|app| app.lookup.close());
    // 7. The note open in World and in Lookup is one note with two editors and ONE history:
    // words typed in Lookup show in World's editor at once, and Ctrl+Z in World steps the
    // note's history back, so Lookup's editor follows.
    shell.update_app(|app| app.world_page.press_note(faction));
    look_up(&mut shell, "Garrow Watch");
    let editors = |shell: &mut Shell| {
        shell.settle();
        assert_eq!(
            crate::gui::kit::probe::find_all("Text").len(),
            2,
            "7: World's text and Lookup's"
        );
        let id = faction.as_u128() as u64;
        (
            shell.expect_bounds(
                Query::under(("world-reader", id), "Text"),
                "the World editor",
            ),
            shell.expect_bounds(
                Query::under(("lookup-entry", id), "Text"),
                "the Lookup editor",
            ),
        )
    };
    let (_, lookup_text) = editors(&mut shell);
    shell.click_at(lookup_text.center());
    shell.press("ctrl-end");
    shell.type_text(" Holds the bridge.");
    let words = move |shell: &mut Shell| {
        shell.read_app(move |app| app.lookup.reader.texts().words(campaign.id, faction))
    };
    assert!(
        words(&mut shell).is_some_and(|words| words.ends_with(" Holds the bridge.")),
        "7: one draft"
    );
    // 8. Escape in Lookup's text leaves the text, and Lookup stays open.
    shell.press("escape");
    assert!(shell.lookup_open(), "8: Lookup stays open");
    assert!(
        shell.update(|root, window, cx| root.pages.lookup.jump.writing(window, cx).is_none()),
        "8: Escape leaves the text"
    );
    let world_words = shell.update(|root, window, cx| {
        root.pages
            .world
            .jump
            .editor(campaign.id, faction, window, cx)
            .read(cx)
            .words
            .to_string()
    });
    assert!(
        world_words.ends_with(" Holds the bridge."),
        "7: World's editor shows Lookup's words: {world_words:?}"
    );
    // Y6: a selection at the other end of Lookup's editor. Undo in World states its selection
    // to World only; Lookup's moves only through the bytes the step changed.
    let (_, lookup_text) = editors(&mut shell);
    shell.click_at(lookup_text.center());
    shell.press("ctrl-home shift-right");
    let lookup_selection = |shell: &mut Shell| {
        shell.update(|root, window, cx| {
            root.pages
                .lookup
                .jump
                .editor(campaign.id, faction, window, cx)
                .read(cx)
                .selection
        })
    };
    assert_eq!(lookup_selection(&mut shell), 0..1);
    let (world_text, _) = editors(&mut shell);
    shell.click_at(world_text.center());
    shell.press("ctrl-z");
    assert!(
        words(&mut shell).is_some_and(|words| !words.contains("Holds the bridge.")),
        "7: Ctrl+Z in World steps the note's one history"
    );
    assert_eq!(
        lookup_selection(&mut shell),
        0..1,
        "Y6: Undo in World keeps Lookup’s selection on its unchanged words"
    );
    let lookup_words = shell.update(|root, window, cx| {
        root.pages
            .lookup
            .jump
            .editor(campaign.id, faction, window, cx)
            .read(cx)
            .words
            .to_string()
    });
    assert!(
        !lookup_words.contains("Holds the bridge."),
        "7: Lookup's editor follows the step: {lookup_words:?}"
    );
    shell.press("ctrl-y");
    assert!(
        words(&mut shell).is_some_and(|words| words.ends_with(" Holds the bridge.")),
        "7: Ctrl+Y gives it back"
    );
    // D1, D2 and D4 in Lookup's editor and in World's (its pane's column, `scroll_in`), on words
    // long enough to scroll (invented words).
    let lines: String = (1..=40)
        .map(|n| format!("\n\nLantern line {n} of the bridge watch."))
        .collect();
    let added = format!(
        "\n\nThe ferryman waits by the reeds of [[Reed Ferry]].\n\nGulls circle the mast.{lines}"
    );
    let (_, lookup_text) = editors(&mut shell);
    shell.click_at(lookup_text.center());
    shell.press("ctrl-end");
    shell.update(move |_, _, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(added)));
    shell.press("ctrl-v");
    let long = words(&mut shell).expect("the note's words");
    assert!(long.contains("Gulls circle"), "the words went in");
    let editor = |shell: &mut Shell, lookup: bool| {
        shell.update(move |root, window, cx| {
            let jump = if lookup {
                &mut root.pages.lookup.jump
            } else {
                &mut root.pages.world.jump
            };
            let note = jump.editor(campaign.id, faction, window, cx);
            note.set_caret(0, window, cx);
            note
        })
    };
    let note = editor(&mut shell, true);
    shell.settle();
    crate::gui::kit::note_editor::tests::page_drag(
        &mut shell,
        &note,
        &long,
        "The ferryman waits",
        "Gulls circle",
    );
    // Lookup's editor follows its own note link (a press and release on it).
    let note = editor(&mut shell, true);
    shell.settle();
    let bounds = shell.inspect(|cx| note.scroll(cx).bounds());
    let link = shell.expect_bounds(
        Query::under(("lookup-entry", faction.as_u128() as u64), "Reed Ferry")
            .role(gpui::Role::Link),
        "the link in Lookup",
    );
    assert!(bounds.contains(&link.center()));
    shell.click_at(link.center());
    let showing = shell.read_app(|app| match app.lookup.showing() {
        crate::lookup::panel_view::Showing::Entry(at) => app
            .lookup
            .index()
            .map(|index| index.items[at].entry.name.clone()),
        _ => None,
    });
    assert_eq!(
        showing.as_deref(),
        Some("Reed Ferry"),
        "Lookup follows its own note link"
    );
    shell.update_app(|app| app.lookup.close());
    let note = editor(&mut shell, false);
    shell.settle();
    crate::gui::kit::note_editor::tests::page_drag(
        &mut shell,
        &note,
        &long,
        "The ferryman waits",
        "Gulls circle",
    );
    // A press in World’s pane padding around the note, or on its scroll bar, keeps the caret.
    let note = editor(&mut shell, false);
    shell.settle();
    let frame = shell.expect_bounds("Text", "World’s note editor");
    crate::gui::kit::note_editor::tests::a_press_in_the_hosts_padding_keeps_the_caret(
        &mut shell,
        &note,
        frame,
        "world",
        // The open block’s text area reaches the page’s right edge: a press there is its own.
        &["right"],
    );
    // D5: a press on a note link that moves past the slop selects, and the link is not
    // followed; a press and release on it follows it.
    let note = editor(&mut shell, false);
    shell.settle();
    let column = shell.update({
        let note = note.clone();
        move |_, _, cx| note.scroll(cx).bounds()
    });
    let link = shell.expect_bounds(
        Query::under(("world-reader", faction.as_u128() as u64), "Reed Ferry")
            .role(gpui::Role::Link),
        "the drawn link",
    );
    assert!(column.contains(&link.center()));
    let gulls = shell
        .unique_text(|drawn, bounds| {
            drawn.contains("Gulls circle") && column.contains(&bounds.center())
        })
        .expect("drawn")
        .1;
    use crate::gui::harness::MouseInput::{Down, Move, Up};
    let none = gpui::Modifiers::default();
    let to = gpui::point(gulls.left() + px(10.0), gulls.center().y);
    shell.mouse(Down, link.center(), none);
    shell.mouse(Move, to, none);
    shell.mouse(Up, to, none);
    assert_eq!(
        shell.selected_world_note(),
        Some(faction),
        "D5: a drag from the link did not follow it"
    );
    let selected = shell.update({
        let note = note.clone();
        move |_, _, cx| note.read(cx).selection
    });
    assert!(!selected.is_empty(), "D5: it selected: {selected:?}");
    // The link's block is source while the selection is in it: a caret elsewhere draws it.
    shell.update(move |_, window, cx| note.set_caret(0, window, cx));
    let link = shell.expect_bounds(
        Query::under(("world-reader", faction.as_u128() as u64), "Reed Ferry")
            .role(gpui::Role::Link),
        "the drawn link",
    );
    assert!(column.contains(&link.center()));
    shell.click_at(link.center());
    assert_eq!(
        shell.selected_world_note(),
        Some(ferry),
        "D5: a press and release follows the link"
    );
    // R1 in Lookup's editor: each control held long acts as a click. The marker stays
    // in the source without displacing the table or the link beside it.
    use crate::gui::kit::note_editor::tests::{controls_art, controls_note, long_presses_act};
    look_up(&mut shell, "Garrow Watch");
    let note = editor(&mut shell, true);
    {
        let note = note.clone();
        shell.update(move |_, window, cx| note.focus(window, cx));
    }
    shell.press("ctrl-a");
    let controls = controls_note("Reed Ferry");
    shell.update(move |_, _, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(controls)));
    shell.press("ctrl-v");
    let _art = controls_art(&mut shell);
    long_presses_act(&mut shell, &note, false);
    assert_eq!(
        shell.lookup_entry_name().as_deref(),
        Some("Reed Ferry"),
        "R1: Lookup's note link held long shows its note"
    );
    // R1: a roll table in Lookup, its own view or pinned, rolls at a click and at a press held
    // long.
    let rolled = |shell: &mut Shell| shell.has_target(crate::gui::kit::markdown::ROLL_RESULT);
    for pinned in [false, true] {
        for long in [false, true] {
            let mut shell = world("world-lookup-roll", default_size());
            look_up(&mut shell, "Gate Mechanics");
            if pinned {
                shell.press("enter");
            }
            let at = shell.scroll_into_view("Roll 1d20");
            assert!(!rolled(&mut shell), "no roll before the press");
            shell.mouse(Down, at, gpui::Modifiers::default());
            if long {
                shell.wait(std::time::Duration::from_millis(1300));
            }
            shell.mouse(Up, at, gpui::Modifiers::default());
            assert!(
                rolled(&mut shell),
                "R1: Lookup's roll table rolls (pinned: {pinned}, held long: {long})"
            );
        }
    }
}

/// Null, blank and whitespace links offer the first change inline. A status save and Undo
/// preserve the exact link bytes.
#[test]
fn world_empty_links() {
    let mut shell = world("world-empty-links", default_size());
    for (step, (label, value)) in [("null", "null"), ("empty", "''"), ("whitespace", "'   '")]
        .into_iter()
        .enumerate()
    {
        let name = format!("Optional {label}");
        let path = format!("NPCs/{name}.md");
        let id = flat_entry(
            &mut shell,
            &path,
            &name,
            &format!("splat_type: npc\nsplat_in: {value}\nsplat_stat_block: {value}"),
            "Keeps the gate.\n",
        );
        let file = shell.campaign().path.join(&path);
        let before = std::fs::read(&file).unwrap();
        shell.reload_index(Some(id));
        shell.click_starting(&format!("{name} · "));
        assert!(shell.has_target("Change Stat block"));
        shell.expect_no_target(
            &format!("Edit {name}"),
            "The empty fields are already available",
        );
        let order = [
            "Change Stat block",
            "Change Place",
            "Change Home base",
            "Change Part of",
            "Change Status",
            "Text",
        ]
        .map(|name| shell.expect_unclipped(name).top());
        assert!(
            order.windows(2).all(|pair| pair[0] <= pair[1]) && order[4] < order[5],
            "Filled values, then compact actions for empty values, then text: {order:?}"
        );
        shell.type_in("Change Status", "ready");
        shell.capture(&format!(
            "world-empty-links__{:02}-{label}-links-in-edit__1200x800",
            step + 1
        ));
        shell.click("Save status");
        let saved = std::fs::read_to_string(&file).unwrap();
        assert!(
            saved.contains(&format!("splat_in: {value}\n"))
                && saved.contains(&format!("splat_stat_block: {value}\n")),
            "an unrelated save keeps both raw values: {saved}"
        );
        shell.reload_index(None);
        shell.click("Undo change to Status");
        assert_eq!(
            std::fs::read(&file).unwrap(),
            before,
            "Undo restores the bytes"
        );
    }
}

#[test]
fn linked_note_drafts_survive_a_detour_and_restart() {
    const NAME: &str = "world-link-drafts";
    let mut shell = world_over(NAME, Seed::Campaign, default_size());
    let guild = |shell: &mut Shell, name| {
        flat_entry(
            shell,
            &format!("Organizations/{name}.md"),
            name,
            "splat_type: organization\nsplat_leader: '[[Reed]]'",
            "",
        )
    };
    let watch = guild(&mut shell, "Bridge Watch");
    let guard = guild(&mut shell, "Gate Guard");
    let quay = entry(&mut shell, "Locations/Quay.md", "Quay", "location", "");
    let dir = shell.campaign().path.clone();
    let source = dir.join("Organizations/Bridge Watch.md");
    let current = || std::fs::read_to_string(&source).unwrap();
    let original = current();
    let show = |shell: &mut Shell, id| shell.update_app(|app| app.world_page.press_note(id));
    let propose = |shell: &mut Shell, field, name| {
        shell.type_in(field, name);
        shell.choose_menu("Create by type…", "Another type…");
        shell.insert_text("captain");
        shell.press("enter");
    };
    shell.reload_index(Some(watch));
    show(&mut shell, watch);
    propose(&mut shell, "Change Leader", "Nerava");
    shell.type_in("Place for new note", "Quay");
    shell.press("enter");
    show(&mut shell, guard);
    propose(&mut shell, "Change Leader", "Mara");
    show(&mut shell, watch);
    assert!(shell.has_target("Resume Leader"), "Back offers Resume");
    propose(&mut shell, "Change Place", "Beacon Hall");
    shell.update_and_notify(|root| root.app.lookup.open_id(watch));
    propose(&mut shell, "Change Leader", "Ira");
    shell.update_and_notify(|root| root.app.lookup.open_id(guard));
    shell.advance_clock(std::time::Duration::from_secs(2));
    shell.settle();
    shell.update_app(|app| app.recovery.finish_writes(true));
    let mut shell = shell.restart(NAME, crate::gui::harness::Exit::Crash);
    shell.show_page(Page::World);
    shell.reload_index(Some(watch));
    show(&mut shell, watch);
    shell.click("Resume Leader");
    shell.press("escape");
    shell.click_through(&["Resume Leader", "Discard draft"]);
    assert!(shell.has_target("Change Leader"), "Discard ends the draft");
    shell.click("Resume Place");
    assert!(
        shell.shows_text("Beacon Hall · Captain"),
        "Place keeps its draft"
    );
    shell.click(&undo_words(crate::design::outcome::Verb::Discard, "Nerava"));
    assert!(
        shell.shows_text("Nerava · Captain"),
        "Undo restores the leader"
    );
    assert_eq!(current(), original, "Resume leaves the source alone");
    let made = dir.join("Captains/Nerava.md");
    assert!(!made.exists(), "only Create and link can make the note");
    let outside = original.replace("Reed", "Finch");
    std::fs::write(&source, &outside).unwrap();
    shell.click("Create and link");
    assert_eq!(current(), outside, "keep the outside leader");
    shell.reload_index(Some(watch));
    shell.click("Create and link");
    shell.reload_index(Some(watch));
    let captain = note_id(&mut shell, "Nerava");
    let place = shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        index.place_of(captain).map(|at| index.items[at].entry.id)
    });
    assert_eq!(place, Some(quay), "the chosen place reaches the file");
    assert!(shell.has_target("Change Leader"), "Creation ends the draft");
    shell.click("Resume Place");
    assert!(
        shell.shows_text("Beacon Hall · Captain"),
        "Create keeps Place"
    );
    show(&mut shell, guard);
    shell.click("Resume Leader");
    assert!(shell.shows_text("Mara · Captain"), "Gate Guard keeps Mara");
    shell.update_and_notify(|root| root.app.lookup.open_id(watch));
    shell.click("Resume Leader");
    shell.press("escape");
    shell.click("Resume Leader");
    assert!(shell.shows_text("Ira · Captain"), "Lookup keeps Ira");
}

/// Pending fields survive a crash before the field timer runs. The body has its own timer.
#[test]
fn world_status_survives_a_crash_while_the_body_saves() {
    use std::time::Duration;
    const NAME: &str = "world-status-autosave";
    let mut shell = world(NAME, default_size());
    let id = entry(&mut shell, "NPCs/Finch.md", "Finch", "npc", "");
    let file = shell.campaign().path.join("NPCs/Finch.md");
    let show = |shell: &mut Shell| {
        shell.show_page(Page::World);
        shell.reload_index(Some(id));
        shell.update_app(|app| app.world_page.press_note(id));
    };
    show(&mut shell);
    shell.type_in("Change Status", "Watching");
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text(" Waits by the gate.");
    shell.advance_clock(Duration::from_secs(2));
    // The harness holds the body's autosave timer until this explicit tick.
    shell.update_app(|app| app.world_page.reader.texts().save_pending());
    shell.settle();
    shell.update_app(|app| app.recovery.finish_writes(true));
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(
        saved.contains("Waits by the gate.") && !saved.contains("Watching"),
        "{saved}"
    );
    let mut shell = shell.restart(NAME, crate::gui::harness::Exit::Crash);
    show(&mut shell);
    assert!(shell.read_app(|app| {
        app.world_page
            .reader
            .field_words(crate::world::InlineField::Status)
            == Some("Watching")
    }));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), saved);
    shell.click("Status");
    shell.press("enter");
    assert!(std::fs::read_to_string(&file).unwrap().contains("Watching"));
    shell.click("Undo change to Status");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), saved);

    // The draft also records which field was open.
    let event = flat_entry(
        &mut shell,
        "Events/The crossing.md",
        "The crossing",
        "splat_type: event\nsplat_status: over",
        "The river froze.\n",
    );
    let path = shell.campaign().path.join("Events/The crossing.md");
    let open = |shell: &mut Shell| {
        shell.show_page(Page::World);
        shell.reload_index(Some(event));
        shell.update_app(|app| app.world_page.press_note(event));
    };
    open(&mut shell);
    shell.type_in("Change When", "12 years ago");
    shell.press("ctrl-s");
    let dated = std::fs::read_to_string(&path).unwrap();
    assert!(
        dated.contains("splat_when: 12 years ago") && dated.contains("splat_status: over"),
        "{dated}"
    );
    open(&mut shell);
    shell.type_in("Change Until", "9 years ago");
    shell.type_in("Change When", "14 years ago");
    shell.advance_clock(Duration::from_secs(2));
    shell.settle();
    shell.update_app(|app| app.recovery.finish_writes(true));
    let mut shell = shell.restart(NAME, crate::gui::harness::Exit::Crash);
    open(&mut shell);
    shell.expect_unclipped("Save until");
    shell.expect_unclipped("Save when");
    assert!(shell.read_app(|app| {
        let reader = &app.world_page.reader;
        reader.next_field_save().is_none()
            && reader.field_words(crate::world::InlineField::When) == Some("14 years ago")
            && reader.field_words(crate::world::InlineField::Until) == Some("9 years ago")
    }));
    shell.click("Discard when");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), dated);
    shell.click("Save until");
    let span = std::fs::read_to_string(&path).unwrap();
    assert!(
        span.contains("splat_until: 9 years ago") && span.contains("splat_when: 12 years ago"),
        "{span}"
    );
    show(&mut shell);
    shell.type_in("Change Status", "Away");
    shell.press("enter");
    open(&mut shell);
    shell.click("Change Until");
    shell.expect_unclipped("Save until");
    assert!(shell.read_app(|app| {
        app.world_page
            .reader
            .field_words(crate::world::InlineField::Until)
            == Some("9 years ago")
    }));
    shell.click("Undo change to Until");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), dated);
    shell.reload_index(Some(event));
    shell.expect_unclipped("Change Until");
    shell.expect_no_target("Save until", "Undo closes the stale date editor");
    assert!(shell.read_app(|app| !app.world_page.reader.has_open_fields()));
    assert!(std::fs::read_to_string(&file).unwrap().contains("Away"));
    open(&mut shell);
    shell.type_in("Change When", "8 years ago");
    let outside = dated.replace("12 years ago", "10 years ago");
    std::fs::write(&path, &outside).unwrap();
    shell.press("ctrl-s");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), outside);
    shell.click("Overwrite with my draft");
    let corrected = std::fs::read_to_string(&path).unwrap();
    assert!(
        corrected.contains("splat_when: 8 years ago") && corrected.contains("splat_status: over"),
        "{corrected}"
    );
}

/// A place link with two matching files, chosen in World and in Lookup; two link faults on one
/// row; a note moved with its place keeps it, and a Change writes the moved file (scenario
/// `world-note-moved`).
#[test]
fn world_note_moved() {
    let mut shell = world("world-note-moved", default_size());
    let folder = shell.campaign().path;
    std::fs::create_dir_all(folder.join("Locations")).unwrap();
    std::fs::create_dir_all(folder.join("Other")).unwrap();
    std::fs::write(
        folder.join("Locations/Watch House.md"),
        "# Watch House\n\nThe original watch house.\n",
    )
    .unwrap();
    std::fs::copy(
        folder.join("Locations/Watch House.md"),
        folder.join("Other/Watch House.md"),
    )
    .unwrap();
    let npc = entry(
        &mut shell,
        "NPCs/Rook Ambry.md",
        "Rook Ambry",
        "npc",
        "  in: '[[Watch House]]'\n",
    );
    entry(
        &mut shell,
        "Locations/North Gate.md",
        "North Gate",
        "location",
        "",
    );
    shell.reload_index(Some(npc));
    shell.click_starting("Rook Ambry · ");
    // The place link's warning, icon and words, stays on one line.
    let one_line = |shell: &mut Shell, step: &str| {
        let link = shell.expect_bounds("Watch House · 2 matches", "the place link");
        assert!(
            link.size.height < crate::gui::theme::Type::Body.line_px() * 2.0,
            "{step}: the place link is on one line: {link:?}"
        );
    };
    one_line(&mut shell, "01");
    shell.click("Watch House · 2 matches");
    for path in ["Locations/Watch House.md", "Other/Watch House.md"] {
        shell.expect_unclipped(&format!("Watch House · {path}"));
        assert!(shell.has_target(&format!("Always use {path}")));
    }
    assert!(shell.has_target("1 note needs fixing"));
    let chooser_in_column = |shell: &mut Shell| {
        let change = shell.expect_bounds("Change Place", "Change Place");
        let places: Vec<_> = ["Locations/Watch House.md", "Other/Watch House.md"]
            .iter()
            .map(|path| {
                let link = shell.expect_bounds(path, "the file link");
                let action = shell
                    .bounds(&format!("Always use {path}"))
                    .expect("its action");
                (link, action)
            })
            .collect();
        let fits = places.iter().all(|(link, action)| {
            (action.left() - change.left()).abs() <= px(1.0) && action.left() > link.right()
        });
        (
            fits,
            format!("Change {change:?}, (file, action) {places:?}"),
        )
    };
    let (fits, places) = chooser_in_column(&mut shell);
    assert!(
        fits,
        "each action stands in the Change column, clear of its file: {places}"
    );
    shell.capture("world-note-moved__01-duplicate-place-chooser-in-world__1200x800");
    shell.click("Always use Locations/Watch House.md");
    assert!(shell.has_target("Undo change to Place"));
    shell.reload_index(None);
    shell.capture("world-note-moved__02-place-choice-kept-with-undo__1200x800");
    shell.click("Undo change to Place");
    shell.reload_index(None);
    // The header count's menu opens the note that needs fixing.
    shell.click_starting("North Gate · ");
    assert_eq!(
        shell.selected_world_note(),
        Some(note_id(&mut shell, "North Gate"))
    );
    shell.expect_unclipped("Change Place");
    shell.click_through(&["1 note needs fixing", "Rook Ambry"]);
    assert_eq!(shell.selected_world_note(), Some(npc));
    let npc_path = folder.join("NPCs/Rook Ambry.md");
    let original = std::fs::read_to_string(&npc_path).unwrap();
    std::fs::write(
        &npc_path,
        format!(
            "---\nsplat_schema: 2\nsplat_id: {npc}\nsplat_kind: world\nsplat_name: Rook Ambry\nsplat_type: npc\nsplat_in: '[[Watch House]]'\nsplat_part_of: ['[[Lost Guild]]']\n---\n\n# Rook Ambry\n\nA note for tonight.\n"
        ),
    )
    .unwrap();
    shell.reload_index(None);
    shell.click_starting("Rook Ambry · ");
    let names = crate::gui::kit::probe::names();
    assert!(
        names
            .iter()
            .any(|name| name.starts_with("Rook Ambry · ") && name.contains("2 links need fixing")),
        "the row names both link faults: {names:?}"
    );
    one_line(&mut shell, "03");
    shell.capture("world-note-moved__03-mixed-link-problems-need-fixing__1200x800");
    std::fs::write(&npc_path, &original).unwrap();
    shell.reload_index(None);
    shell.click_through(&["Watch House · 2 matches", "Locations/Watch House.md"]);
    look_up(&mut shell, "Rook Ambry");
    shell.click("Watch House · 2 matches");
    assert!(shell.has_target("Always use Locations/Watch House.md"));
    // Lookup's panel is narrower: each action stays in the panel, clear of its file.
    let edge = shell.expect_bounds("Close Lookup", "Close Lookup").right();
    for path in ["Locations/Watch House.md", "Other/Watch House.md"] {
        let link = shell.expect_bounds(path, "the file link");
        let action = shell
            .bounds(&format!("Always use {path}"))
            .expect("its action");
        let clear = action.left() > link.right() || action.top() >= link.bottom();
        assert!(
            clear && action.right() <= edge,
            "in Lookup, {path}'s action is clear of it and in the panel: {link:?} {action:?} edge {edge:?}"
        );
    }
    one_line(&mut shell, "04");
    shell.capture("world-note-moved__04-duplicate-place-chooser-in-lookup__1200x800");
    // The DM follows a file from Lookup's chooser (a step on Lookup's Back trail), then closes
    // Lookup.
    shell.click("Locations/Watch House.md");
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Watch House"));
    shell.update_app(|app| app.lookup.close());
    // World's chooser is open on Rook Ambry when Obsidian takes the other copy away.
    shell.click_starting("Rook Ambry · ");
    shell.click("Watch House · 2 matches");
    assert!(shell.has_target("Always use Other/Watch House.md"));
    // Obsidian moves the place and the NPC; the other copy goes.
    std::fs::remove_file(folder.join("Other/Watch House.md")).unwrap();
    std::fs::create_dir_all(folder.join("Locations/Moved")).unwrap();
    std::fs::rename(
        folder.join("Locations/Watch House.md"),
        folder.join("Locations/Moved/Watch House.md"),
    )
    .unwrap();
    std::fs::rename(&npc_path, folder.join("Locations/Moved/Rook Ambry.md")).unwrap();
    shell.reload_index(Some(npc));
    shell.click_starting("Rook Ambry · ");
    shell.expect_bounds("Watch House", "the place is kept");
    shell.expect_unclipped("Watch House · ");
    // One match left: no chooser, and no words that ask for a choice, in either reader.
    let chooser_open = |shell: &mut Shell, host: crate::gui::pages::world::reader::Host| {
        shell.update(|root, _, _| {
            let index = root.app.lookup.index().expect("the notes");
            let item = &index.items[index.position(npc).expect("Rook Ambry")];
            host.reader(root).place_chooser_open(item, &index)
        })
    };
    assert!(
        !chooser_open(&mut shell, crate::gui::pages::world::reader::Host::World),
        "World's chooser ends with the duplicate"
    );
    shell.capture("world-note-moved__05-moved-note-keeps-place-in-world__1200x800");
    look_up(&mut shell, "Rook Ambry");
    assert!(
        !chooser_open(&mut shell, crate::gui::pages::world::reader::Host::Lookup),
        "Lookup's chooser ends with the duplicate"
    );
    shell.expect_bounds("id:lookup-back", "Lookup can go Back to Watch House");
    shell.capture("world-note-moved__06-moved-note-keeps-place-in-lookup__1200x800");
    shell.update_app(|app| app.lookup.close());
    let moved = folder.join("Locations/Moved/Rook Ambry.md");
    let external = format!(
        "{}\n## Patrol after the move\n\nRook keeps the east gate key in the watch room. The relief patrol leaves at midnight and checks the bridge before it returns to the north gate.\n\nKeep this note from Obsidian when the place changes.\n",
        std::fs::read_to_string(&moved).unwrap()
    );
    std::fs::write(&moved, &external).unwrap();
    shell.reload_index(None);
    shell.type_in("Change Place", "North Gate");
    shell.click("North Gate");
    let written = std::fs::read_to_string(&moved).unwrap();
    assert!(
        written.contains("Keep this note from Obsidian"),
        "{written}"
    );
    assert!(!npc_path.exists(), "the Change writes the moved file");
    shell.reload_index(None);
    shell.capture("world-note-moved__07-change-writes-moved-npc__1200x800");
}

/// An NPC whose place and stat block are deleted outside Splat: each says `Not found`, in World
/// and in Lookup (scenario `world-note-deleted`).
#[test]
fn world_note_deleted() {
    let mut shell = world("world-note-deleted", default_size());
    entry(
        &mut shell,
        "Locations/Watch House.md",
        "Watch House",
        "location",
        "",
    );
    let block_text = crate::library::note_text("Watchkeeper Guard", "creature", None);
    let block = splat::content::Entry::parse("Watchkeeper Guard.md", &block_text).unwrap();
    std::fs::write(
        shell.campaign().path.join("Watchkeeper Guard.md"),
        block_text,
    )
    .unwrap();
    let npc = entry(
        &mut shell,
        "NPCs/Watchkeeper.md",
        "Watchkeeper",
        "npc",
        &format!(
            "  in: '[[Watch House]]'\n  creature: {{id: {}, link: '[[Watchkeeper Guard]]'}}\n",
            block.id
        ),
    );
    shell.reload_index(Some(npc));
    shell.click_starting("Watchkeeper · ");
    assert!(shell.has_target("Watch House"));
    shell.capture("world-note-deleted__01-npc-before-place-deleted__1200x800");
    // The window's history: the NPC, its link to Watch House, Timeline; then Back twice.
    let house = note_id(&mut shell, "Watch House");
    let selected = |shell: &mut Shell| shell.selected_world_note();
    shell.click("Watch House");
    assert_eq!(
        selected(&mut shell),
        Some(house),
        "the link opens Watch House"
    );
    shell.click("Timeline");
    shell.press("alt-left alt-left");
    assert_eq!(
        selected(&mut shell),
        Some(npc),
        "Back twice returns to the NPC"
    );
    let menu_open = |shell: &mut Shell| shell.read_window(crate::gui::kit::menu::any_open);
    shell.right_click("id:nav-forward");
    assert!(menu_open(&mut shell), "Watch House is still available");
    std::fs::remove_file(shell.campaign().path.join("Locations/Watch House.md")).unwrap();
    shell.reload_index(None);
    assert!(!menu_open(&mut shell), "the focused visit went away");
    shell.capture("world-note-deleted__02-npc-place-deleted-in-world__1200x800");
    // A deleted note is no place: Forward goes past it, with no error, and Back past it too.
    shell.click("id:nav-forward");
    assert_eq!(
        shell.page(),
        crate::Page::Timeline,
        "Forward skips the deleted Watch House"
    );
    shell.press("alt-left");
    assert_eq!(
        shell.read_app(|app| (app.page, app.world_page.selected())),
        (crate::Page::World, Some(npc)),
        "Back returns to the NPC"
    );
    look_up(&mut shell, "Watchkeeper");
    shell.capture("world-note-deleted__03-npc-place-deleted-in-lookup__1200x800");
    shell.update_app(|app| app.lookup.close());
    std::fs::remove_file(shell.campaign().path.join("Watchkeeper Guard.md")).unwrap();
    shell.reload_index(None);
    shell.type_in("Search the world", "Watchkeeper");
    shell.expect_bounds("Clear world search", "the search offers Clear");
    shell.capture("world-note-deleted__04-npc-stat-block-deleted-in-world__1200x800");
    look_up(&mut shell, "Watchkeeper");
    // Lookup opened again on its last words keeps the result list: the one match, with its
    // problem count.
    let names = crate::gui::kit::probe::names();
    assert!(
        shell.read_app(|app| app.lookup.results_shown())
            && names
                .iter()
                .any(|name| name.starts_with("Watchkeeper") && name.contains("2 broken links")),
        "the result row names its problems: {names:?}"
    );
    shell.capture("world-note-deleted__05-npc-stat-block-deleted-in-lookup__1200x800");
    // Clear empties World's search and goes; so does Escape in the field.
    shell.update_app(|app| app.lookup.close());
    shell.click("Clear world search");
    assert_eq!(shell.read_app(|app| app.world_page.search().to_owned()), "");
    assert!(!shell.has_target("Clear world search"));
    shell.type_in("Search the world", "Watch");
    shell.press("escape");
    assert_eq!(
        shell.read_app(|app| app.world_page.search().to_owned()),
        "",
        "Escape in the field clears its words"
    );
    // 9, 10. A text's file that moves, goes, or becomes unreadable under unsaved words: a move
    // keeps the words with the note; a file that went or cannot be read leaves them waiting in
    // the footer, with `Copy draft text` and `Discard draft`, whose Undo gives them back.
    let gate = entry(&mut shell, "NPCs/Gatekeeper.md", "Gatekeeper", "npc", "");
    entry(&mut shell, "Locations/Gate.md", "Gate", "location", "");
    shell.reload_index(Some(gate));
    let campaign = shell.campaign().id;
    let unsaved = move |shell: &mut Shell| {
        shell.read_app(move |app| app.world_page.reader.texts().unsaved(campaign).len())
    };
    let type_in = |shell: &mut Shell, id: Uuid, words: &str| {
        shell.update_app(move |app| app.world_page.press_note(id));
        shell.click("Text");
        shell.press("ctrl-end");
        shell.type_text(words);
    };
    type_in(&mut shell, gate, " Moved in Obsidian.");
    let old = shell.campaign().path.join("NPCs/Gatekeeper.md");
    let moved = shell.campaign().path.join("Locations/Gatekeeper.md");
    std::fs::rename(&old, &moved).unwrap();
    shell.reload_index(Some(gate));
    shell.update_app(move |app| app.world_page.press_note(gate));
    shell.press("ctrl-s");
    shell.update_app(|app| app.world_page.reader.texts().save_pending());
    assert!(
        std::fs::read_to_string(&moved)
            .unwrap()
            .ends_with(" Moved in Obsidian."),
        "9: the words follow the moved note"
    );
    assert!(!old.exists(), "9: no file where the note was");
    // Gone: the words wait in the footer, one notice per note.
    type_in(&mut shell, gate, " Then deleted.");
    std::fs::remove_file(&moved).unwrap();
    let bell = entry(&mut shell, "NPCs/Bellkeeper.md", "Bellkeeper", "npc", "");
    shell.reload_index(Some(bell));
    type_in(&mut shell, bell, " Bell words.");
    let bell_path = shell.campaign().path.join("NPCs/Bellkeeper.md");
    let bell_file = std::fs::read_to_string(&bell_path).unwrap();
    std::fs::remove_file(&bell_path).unwrap();
    let gate_place = note_id(&mut shell, "Gate");
    shell.update_app(move |app| app.world_page.press_note(gate_place));
    shell.reload_index(None);
    assert_eq!(unsaved(&mut shell), 2, "9: the words wait");
    let gone = "The note for your unsaved text of Gatekeeper is gone from its folder. It was deleted or moved out of the campaign.";
    assert!(
        shell.has_text(|words| words.contains(gone)),
        "9: the footer says so: {:?}",
        crate::gui::kit::probe::names()
    );
    // The waiting messages are sorted by note name. Each has its own choices.
    let choice = |at: usize, name| Query::child("world-footer", format!("line-{at}"), name);
    assert_eq!(crate::gui::kit::probe::find_all("Copy draft text").len(), 2);
    for (at, (note, typed)) in [(bell, " Bell words."), (gate, " Then deleted.")]
        .into_iter()
        .enumerate()
    {
        let copy = shell.expect_unclipped(choice(at, "Copy draft text"));
        let expected = shell
            .read_app(|app| app.world_page.reader.texts().words_of(campaign, note))
            .unwrap();
        assert!(expected.contains(typed));
        shell.click_at(copy.center());
        assert_eq!(shell.expect_unclipped("Copied"), copy);
        assert_eq!(shell.clipboard_text(), Some(expected));
        shell.expect_unclipped(choice(1 - at, "Copy draft text"));
    }
    assert_eq!(unsaved(&mut shell), 2, "Copy keeps both drafts");
    shell.capture("world-note-deleted__06-text-of-a-deleted-note-waits__1200x800");
    // X4: discard A (Bellkeeper, first by name), then B (Gatekeeper): each keeps its own Undo,
    // and the Undo of A gives A's words back and leaves B's Undo.
    shell.click(choice(0, "Discard draft"));
    shell.click("Discard draft");
    assert_eq!(unsaved(&mut shell), 0, "9: Discard lets the words go");
    shell.click("1 older result");
    shell.click(&undo_words(
        crate::design::outcome::Verb::Discard,
        "Bellkeeper",
    ));
    assert_eq!(unsaved(&mut shell), 1, "X4: A's Undo gives A's words back");
    shell.click(&undo_words(
        crate::design::outcome::Verb::Discard,
        "Gatekeeper",
    ));
    assert_eq!(unsaved(&mut shell), 2, "9: its Undo gives them back");
    // X4: the missing file comes back at the same path with its bytes: the waiting words save.
    std::fs::write(&bell_path, &bell_file).unwrap();
    shell.reload_index(Some(bell));
    shell.update_app(move |app| app.world_page.press_note(bell));
    shell.click("Text");
    shell.press("ctrl-s");
    assert!(
        std::fs::read_to_string(&bell_path)
            .unwrap()
            .contains(" Bell words."),
        "X4: the words are saved to the note that came back"
    );
    // Unreadable: the file changed on disk and cannot be read; the words wait, named so.
    let keep = entry(&mut shell, "NPCs/Keep Warden.md", "Keep Warden", "npc", "");
    shell.reload_index(Some(keep));
    type_in(&mut shell, keep, " Unreadable next.");
    std::fs::write(
        shell.campaign().path.join("NPCs/Keep Warden.md"),
        "---\nsplat_schema: 2\nsplat_id: [\n---\n",
    )
    .unwrap();
    shell.update_app(move |app| app.world_page.press_note(gate_place));
    shell.reload_index(None);
    assert!(
        shell.has_text(|words| words.contains(
            "Your unsaved text of Keep Warden waits: its note changed on disk and cannot be written now."
        )),
        "10: an unreadable note's words wait"
    );
    // Y4: a discard, then the file comes back and its note is shown again with a clean text,
    // and only then the Undo: the words come in as unsaved words of that text.
    let verb = crate::design::outcome::Verb::Discard;
    let ferry = entry(&mut shell, "NPCs/Ferrykeeper.md", "Ferrykeeper", "npc", "");
    shell.reload_index(Some(ferry));
    type_in(&mut shell, ferry, " Ferry words.");
    let ferry_path = shell.campaign().path.join("NPCs/Ferrykeeper.md");
    let ferry_file = std::fs::read_to_string(&ferry_path).unwrap();
    std::fs::remove_file(&ferry_path).unwrap();
    shell.update_app(move |app| app.world_page.press_note(gate_place));
    shell.reload_index(None);
    // Each waiting note's notice in turn, until Ferrykeeper's draft is discarded.
    for _ in 0..3 {
        if shell.has_target(&undo_words(verb, "Ferrykeeper")) {
            break;
        }
        shell.click(choice(0, "Discard draft"));
    }
    std::fs::write(&ferry_path, &ferry_file).unwrap();
    shell.reload_index(Some(ferry));
    shell.update_app(move |app| app.world_page.press_note(ferry));
    shell.click(&undo_words(verb, "Ferrykeeper"));
    let words = move |shell: &mut Shell, id: Uuid| {
        shell.read_app(move |app| app.world_page.reader.texts().words(campaign, id))
    };
    assert!(
        words(&mut shell, ferry).is_some_and(|words| words.ends_with(" Ferry words.")),
        "Y4: the Undo after the note came back gives its words"
    );
    // Z3: the file comes back with other words before the Undo: the draft comes back whole,
    // with the bytes it was based on, so the save meets the returned words as a conflict, and
    // the DM chooses with both in view.
    std::fs::remove_file(&ferry_path).unwrap();
    shell.update_app(move |app| app.world_page.press_note(gate_place));
    shell.reload_index(None);
    for _ in 0..3 {
        if shell.has_target(&undo_words(verb, "Ferrykeeper")) {
            break;
        }
        shell.click(choice(0, "Discard draft"));
    }
    let returned = format!("{ferry_file}The toll from the other map.\n");
    std::fs::write(&ferry_path, &returned).unwrap();
    shell.reload_index(Some(ferry));
    shell.update_app(move |app| app.world_page.press_note(ferry));
    shell.click(&undo_words(verb, "Ferrykeeper"));
    shell.update_app(|app| app.world_page.reader.texts().save_pending());
    assert_eq!(
        std::fs::read_to_string(&ferry_path).unwrap(),
        returned,
        "Z3: the returned words are not replaced"
    );
    shell.click("Overwrite with my draft");
    let chosen = std::fs::read_to_string(&ferry_path).unwrap();
    assert!(
        chosen.ends_with(" Ferry words.") && !chosen.contains("The toll from the other map."),
        "Z3: Overwrite writes the chosen words: {chosen}"
    );
    let tide = entry(&mut shell, "NPCs/Tidekeeper.md", "Tidekeeper", "npc", "");
    let lamp = entry(&mut shell, "NPCs/Lampkeeper.md", "Lampkeeper", "npc", "");
    let root = shell.campaign().path;
    let first = root.join("NPCs/Tidekeeper.md");
    let other = root.join("NPCs/Lampkeeper.md");
    shell.reload_index(Some(tide));
    shell.update_app(|app| app.world_page.press_note(tide));
    let saved = std::fs::read(&first).unwrap();
    shell.click_through(&["More actions for Tidekeeper", "Delete note"]);
    shell.wait_until("Delete removes Tidekeeper", |_| !first.exists());
    let updated = std::fs::read_to_string(&other).unwrap() + "New words.\n";
    std::fs::write(&other, &updated).unwrap();
    shell.reload_index(Some(lamp));
    shell.click(&undo_words(
        crate::design::outcome::Verb::Delete,
        "Tidekeeper",
    ));
    shell.wait_until("Undo restores Tidekeeper", |_| first.exists());
    assert_eq!(
        std::fs::read(&first).unwrap(),
        saved,
        "Undo restores the deleted World note"
    );
    assert_eq!(
        std::fs::read_to_string(other).unwrap(),
        updated,
        "Undo leaves Lampkeeper changed"
    );
    // Y4: a reload of a second note keeps the first note's `Undo reload`.
    let verb = crate::design::outcome::Verb::Reload;
    shell.reload_index(None);
    for (id, path) in [(tide, "NPCs/Tidekeeper.md"), (lamp, "NPCs/Lampkeeper.md")] {
        type_in(&mut shell, id, " Mine.");
        let file = shell.campaign().path.join(path);
        let outside = std::fs::read_to_string(&file).unwrap() + "Theirs.\n";
        std::fs::write(&file, outside).unwrap();
        shell.press("ctrl-s");
        shell.click("Use disk version");
    }
    shell.update_app(move |app| app.world_page.press_note(tide));
    shell.click(&undo_words(verb, "Tidekeeper"));
    assert!(
        words(&mut shell, tide).is_some_and(|words| words.ends_with(" Mine.")),
        "Y4: the first note's Undo reload stays through the second's reload"
    );
}

/// Part of keeps what Splat did not read and what Obsidian changed: a missing group on one line,
/// a pick refused over an unread list, a disk conflict that names each change, an Overwrite the
/// note already held, and an Overwrite that keeps the unread groups (scenario
/// `world-part-of-safety`).
#[test]
fn world_part_of_safety() {
    let mut shell = world("world-part-of-safety", default_size());
    flat_entry(
        &mut shell,
        "Factions/Added Guild.md",
        "Added Guild",
        "splat_type: faction",
        "A new group.\n",
    );
    flat_entry(
        &mut shell,
        "Factions/Outside Guild.md",
        "Outside Guild",
        "splat_type: faction",
        "A group added in Obsidian.\n",
    );
    let path = shell.campaign().path.join("NPCs/Safe Rook.md");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let id = splat::character::stable_id("NPCs/Safe Rook.md");
    let readable = format!(
        "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: world\nsplat_name: Safe Rook\nsplat_type: npc\nsplat_part_of: # Keep the stored groups.\n- \"[[Zarel|the Archdevil]]\" # Keep the alias.\nsplat_status: alive\n---\n\n# Safe Rook\n\nKeeps the gate.\n"
    );
    let unread_groups = format!(
        "splat_part_of: # Keep the stored groups.\n- '[[Zarel|the Archdevil]]'\n- {{id: {}, link: '[[Lost Guild|the lost]]'}}\n",
        splat::character::stable_id("Factions/Lost Guild.md")
    );
    let unread = readable.replace(
        "splat_part_of: # Keep the stored groups.\n- \"[[Zarel|the Archdevil]]\" # Keep the alias.\n",
        &unread_groups,
    );
    assert_ne!(unread, readable, "fixture: an unread group list");
    let write = |text: &str| std::fs::write(&path, text).unwrap();
    write(&readable);
    shell.reload_index(Some(id));
    shell.click_starting("Safe Rook · ");
    assert!(shell.has_target("Change Part of"));
    shell.capture("world-part-of-safety__01-missing-group-on-one-line__1200x800");
    // A pick over a list that turned unread on disk writes nothing.
    shell.type_in("Change Part of", "Added Guild");
    write(&unread);
    shell.click("Added Guild");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        unread,
        "nothing written"
    );
    shell.reload_index(None);
    shell.capture("world-part-of-safety__02-read-picker-unread-disk-kept__1200x800");
    // The draft adds a group while Obsidian adds another: the choice names each change.
    write(&readable);
    shell.reload_index(None);
    let zarel = "- \"[[Zarel|the Archdevil]]\" # Keep the alias.\n";
    let outside = readable.replace(
        zarel,
        &format!("{zarel}- '[[Outside Guild]]' # Added in Obsidian.\n"),
    );
    let recover = |shell: &mut Shell, status: Option<&str>| {
        shell.update_app(|app| {
            let campaign = app.campaigns.active_campaign().unwrap();
            let index = app.lookup.index().unwrap();
            app.world_page.reader.restore_group_draft(
                &campaign,
                &index.items[index.position(id).unwrap()],
                "Added Guild",
                status,
            );
        });
        shell.expect_unclipped("Apply draft");
    };
    recover(&mut shell, None);
    write(&outside);
    shell.click("Apply draft");
    assert!(shell.has_target("Overwrite with my draft"));
    shell.capture("world-part-of-safety__03-readable-group-conflict-names-each-change__1200x800");
    shell.click("Overwrite with my draft");
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(
        saved.contains("Added Guild") && saved.contains("Outside Guild"),
        "Overwrite adds the draft's group and keeps the outside one: {saved}"
    );
    // The draft adds a group that Obsidian added in another spelling: the note has it already.
    write(&readable);
    shell.reload_index(None);
    let other = readable.replace(
        zarel,
        &format!("{zarel}- \"[[Factions/Added Guild|Guild]]\" # Added in Obsidian.\n"),
    );
    recover(&mut shell, None);
    write(&other);
    shell.click_through(&["Apply draft", "Overwrite with my draft"]);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        other,
        "the note already held the change"
    );
    // The save reads the note again: Part of shows the group the note holds, and the form is closed
    // with nothing to undo.
    shell.wait_until("Part of shows Added Guild", |_| {
        crate::gui::kit::probe::names()
            .iter()
            .any(|name| name == "Added Guild")
    });
    assert!(
        !shell.has_target("Apply draft")
            && !shell.has_target("Overwrite with my draft")
            && !shell.has_target("Undo change to Safe Rook"),
        "{:?}",
        crate::gui::kit::probe::names()
    );
    shell.capture("world-part-of-safety__04-overwrite-already-in-note__1200x800");
    // A changed draft over a list that turned unread on disk.
    write(&readable);
    shell.reload_index(None);
    recover(&mut shell, Some("ready"));
    write(&unread);
    shell.click("Apply draft");
    assert!(shell.has_target("Use disk version"));
    // The save reads the note again, so its list row names the unread list, not the old
    // missing group; the choice still waits.
    shell.wait_until("the row says 1 value not read", |_| {
        crate::gui::kit::probe::names().iter().any(|name| {
            name.starts_with("Safe Rook · ")
                && name.contains("1 value not read")
                && !name.contains("Group not found")
        })
    });
    assert!(shell.has_target("Use disk version"));
    shell.capture("world-part-of-safety__05-group-draft-disk-conflict__1200x800");
    shell.click("Overwrite with my draft");
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(
        saved.contains(&unread_groups),
        "Overwrite keeps the whole unread Part of: {saved}"
    );
    assert!(saved.contains("splat_status: ready"), "{saved}");
    shell.reload_index(None);
    shell.capture("world-part-of-safety__06-overwrite-keeps-unread-disk-groups__1200x800");
    shell.click("Undo change to Safe Rook");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), unread);
    shell.reload_index(None);
    assert!(shell.has_target("Edit in Obsidian"));
    shell.capture("world-part-of-safety__07-unread-groups-edit-repair-link__1200x800");
    shell.click("Change Part of");
    shell.expect_no_target("Find a group", "An unread group list cannot be changed");
    shell.press("enter");
    shell.expect_no_target("Find a group", "Enter also respects the blocked row");
    let warning = shell
        .visible_words()
        .filter(|text| text.contains("was not read"))
        .count();
    assert_eq!(
        warning, 2,
        "The focused row repeats the repair message in its tooltip"
    );
    // Create organization makes the note, then sets Part of to it by its link, worked out before the
    // file is made: a folder whose name a link cannot hold (`#`) is refused and nothing is made,
    // so Rook never joins `District` by a cut link. The bare name links when no other note has it.
    let mut shell = world("world-part-of-safety", default_size());
    flat_entry(&mut shell, "District.md", "District", "", "A note.\n");
    flat_entry(
        &mut shell,
        "District #2/Old Guard.md",
        "Old Guard",
        "splat_type: faction",
        "A faction.\n",
    );
    flat_entry(
        &mut shell,
        "District #2/Old Company.md",
        "Old Company",
        "splat_type: organization",
        "A company.\n",
    );
    let rook = flat_entry(
        &mut shell,
        "NPCs/Rook.md",
        "Rook",
        "splat_type: npc\nsplat_part_of:\n- '[[Old Guard]]'",
        "Keeps the yard.\n",
    );
    shell.reload_index(Some(rook));
    let base = shell.campaign().path;
    let rook_path = base.join("NPCs/Rook.md");
    let rook_before = std::fs::read_to_string(&rook_path).unwrap();
    let made = |name: &str| base.join(format!("District #2/{name}.md"));
    shell.update_app(move |app| app.world_page.press_note(rook));
    shell.type_in("Change Part of", "District");
    shell.click("Create organization “District” · District #2/District.md");
    assert!(
        !made("District").exists(),
        "a cut link is refused before the file"
    );
    assert_eq!(std::fs::read_to_string(&rook_path).unwrap(), rook_before);
    assert!(
        shell.has_text(|words| words.contains("A link cannot name District #2/District.md")),
        "The refusal says why"
    );
    shell.expect_unclipped("Create organization “District” · District #2/District.md");
    shell.replace_in("Find a group", "Watch");
    shell.click("Create organization “Watch” · District #2/Watch.md");
    let saved = std::fs::read_to_string(&rook_path).unwrap();
    assert!(made("Watch").exists(), "the organization note is made");
    assert!(
        std::fs::read_to_string(made("Watch"))
            .unwrap()
            .contains("splat_type: organization"),
        "a new group offers the built-in organization fields"
    );
    assert!(
        saved.contains("[[Watch]]"),
        "Rook joins Watch by its name: {saved}"
    );
    // One Undo takes back the value and the note it made.
    shell.click("Undo change to Part of");
    assert_eq!(std::fs::read_to_string(&rook_path).unwrap(), rook_before);
    assert!(!made("Watch").exists(), "Undo removes the note it made");
    // A search is not a commit. Escape or Cancel leaves both files alone.
    shell.reload_index(Some(rook));
    shell.type_in("Change Part of", "Ward");
    shell.expect_unclipped("Create organization “Ward” · District #2/Ward.md");
    assert!(!made("Ward").exists(), "Typing a name makes no file");
    shell.press("escape");
    shell.expect_unclipped("Find a group");
    shell.expect_no_target(
        "Create organization “Ward” · District #2/Ward.md",
        "Escape clears the group name",
    );
    shell.press("escape");
    shell.expect_no_target("Find a group", "The empty search closes");
    shell.click("Cancel");
    assert!(!made("Ward").exists(), "Cancel keeps the folder unchanged");
    assert_eq!(std::fs::read_to_string(&rook_path).unwrap(), rook_before);
    shell.type_in("Change Part of", "Ward");
    shell.click("Create organization “Ward” · District #2/Ward.md");
    let saved = std::fs::read_to_string(&rook_path).unwrap();
    assert!(
        made("Ward").exists() && saved.contains("[[Ward]]"),
        "Save makes Ward and Rook joins it: {saved}"
    );
    shell.click("Undo change to Part of");
    assert_eq!(std::fs::read_to_string(&rook_path).unwrap(), rook_before);
    assert!(
        !made("Ward").exists(),
        "the save's Undo removes the note it made"
    );
    // Clear value takes every shown group away, in either reader.
    shell.reload_index(Some(rook));
    shell.click_through(&["Change Part of", "Clear value"]);
    let saved = std::fs::read_to_string(&rook_path).unwrap();
    assert!(
        !saved.contains("Old Guard"),
        "Clear takes Old Guard away: {saved}"
    );
    shell.click("Undo change to Part of");
    assert_eq!(std::fs::read_to_string(&rook_path).unwrap(), rook_before);
    shell.reload_index(Some(rook));
    look_up(&mut shell, "Rook");
    shell.click_through(&["id:lookup-world-change-part_of", "Clear value"]);
    let saved = std::fs::read_to_string(&rook_path).unwrap();
    assert!(
        !saved.contains("Old Guard"),
        "Lookup also clears the group: {saved}"
    );
    shell.click("Close Lookup");
    shell.reload_index(Some(rook));
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text(" A draft in progress.");
    let external = format!("{saved}Outside words.\n");
    std::fs::write(&rook_path, &external).unwrap();
    shell.type_in("Change Part of", "Night Watch");
    shell.click("Create organization “Night Watch” · District #2/Night Watch.md");
    assert_eq!(std::fs::read_to_string(&rook_path).unwrap(), external);
    assert!(
        !made("Night Watch").exists(),
        "A blocked field makes no organization"
    );
    shell.expect_unclipped("Create organization “Night Watch” · District #2/Night Watch.md");
}

/// A second heading with the same name cannot steal the jump from the open heading.
fn a_link_reaches_the_heading_drawn_beside_the_caret() {
    let mut shell = world("world-duplicate-camp", default_size());
    let body = format!(
        "### Camp\n\n[[Fern#Camp|Camp link]]\n\n{}### Camp\n\nSecond camp.\n\n{}",
        "On the road.\n\n".repeat(90),
        "After camp.\n\n".repeat(30)
    );
    let id = flat_entry(&mut shell, "NPCs/Fern.md", "Fern", "splat_type: npc", &body);
    shell.reload_index(Some(id));
    shell.update_app(move |app| app.world_page.press_note(id));
    let campaign = shell.campaign().id;
    shell.update(move |root, window, cx| {
        let note = root.pages.world.jump.editor(campaign, id, window, cx);
        let at = note.read(cx).words.find("### Camp").unwrap() + 4;
        note.set_caret(at, window, cx);
        note.focus(window, cx);
    });
    let seen = shell
        .text_bounds(|words| words.contains("Camp link"))
        .expect("link visible");
    shell.click_at(gpui::point(seen.left() + px(5.0), seen.center().y));
    let offset = shell.update(|root, _, _| root.pages.world.jump.scroll(id).offset().y);
    assert!(
        offset > px(-500.0) && !shell.has_text(|words| words == "Second camp."),
        "the World link goes to the first Camp: {offset:?}"
    );
}

/// An editable note opened for the first time by a link reaches the Reader's far heading.
fn a_first_open_of_an_editable_note_reaches_its_heading() {
    let mut shell = world("world-entry-links", default_size());
    let from = flat_entry(
        &mut shell,
        "NPCs/Linker.md",
        "Linker",
        "splat_type: npc",
        "[[Fern#Ford|Find Ford]]\n",
    );
    let to = flat_entry(
        &mut shell,
        "NPCs/Fern.md",
        "Fern",
        "splat_type: npc",
        &format!(
            "[[#Ford|Ford again]]\n\n## Road\n\n{}### Ford\n\n{}",
            "On the road.\n\n".repeat(65),
            "More words.\n\n".repeat(50)
        ),
    );
    shell.reload_index(Some(to));
    shell.update_app(|app| app.world_page.press_note(from));
    let link = shell
        .text_bounds(|words| words.contains("Find Ford"))
        .unwrap();
    shell.click_at(gpui::point(link.left() + px(5.), link.center().y));
    assert_eq!(shell.selected_world_note(), Some(to));
    let offset = shell.update(|root, _, _| root.pages.world.jump.scroll(to).offset().y);
    assert!(
        offset < px(-500.),
        "first visit to a typed NPC linked at its H3: {offset:?}"
    );
    // A jump to a heading inside a folded section: `Road` folded, its words hidden, the link at
    // the note's top lands on `Ford` inside it. The jump finds the heading in the whole note,
    // opens the fold around it, and then scrolls.
    shell.update(move |root, _, _| {
        root.pages
            .world
            .jump
            .scroll(to)
            .set_offset(gpui::point(px(0.), px(0.)))
    });
    let road = crate::gui::kit::probe::find_all("Section: Road");
    let [road] = road[..] else {
        panic!("one control on Road: {road:?}");
    };
    shell.click_at(road.center());
    let shown =
        |shell: &mut Shell, words: &str| shell.texts().iter().any(|(text, _)| text == words);
    assert!(
        !shown(&mut shell, "On the road."),
        "Road is folded: {:?}",
        shell.texts()
    );
    let link = shell
        .unique_text(|words, _| words.contains("Ford again"))
        .expect("the link at the top")
        .1;
    shell.click_at(gpui::point(link.left() + px(5.), link.center().y));
    let offset = shell.update(|root, _, _| root.pages.world.jump.scroll(to).offset().y);
    assert!(
        offset < px(-500.) && shown(&mut shell, "More words."),
        "the jump opens Road and lands on Ford: {offset:?}"
    );
    shell.press("alt-left");
    shell.settle();
    assert_eq!(shell.selected_world_note(), Some(to), "Back stays in Fern");
    assert!(
        shell.has_text(|words| words.contains("Ford again")),
        "Back returns to the source sentence"
    );
    shell.press("alt-right");
    shell.settle();
    assert_eq!(shell.selected_world_note(), Some(to));
    assert_eq!(
        shell.update(|root, _, _| root.pages.world.jump.scroll(to).offset().y),
        offset
    );
    shell.insert_text("Fog.");
    let campaign = shell.campaign().id;
    let words = shell.update(|root, window, cx| {
        root.pages
            .world
            .jump
            .editor(campaign, to, window, cx)
            .read(cx)
            .words
    });
    assert!(
        words.contains("### Ford\nFog.\n"),
        "typing after a jump leaves the heading intact: {words}"
    );
}

/// A request for a heading the note lacks ends with the note's complete frame: after the DM
/// leaves World and a sync adds the heading, Lookup opens the note at its top.
fn a_missing_heading_ends_with_the_complete_frame() {
    let mut shell = world("world-entry-links", default_size());
    let from = flat_entry(
        &mut shell,
        "NPCs/Linker.md",
        "Linker",
        "splat_type: npc",
        "[[Trailbook#Ford|Find Ford]]\n",
    );
    let path = shell.campaign().path.join("Trailbook.md");
    let before = format!("# Trailbook\n\n{}", "On the road.\n\n".repeat(70));
    std::fs::write(&path, &before).unwrap();
    shell.reload_index(None);
    let id = note_id(&mut shell, "Trailbook");
    shell.update_app(|app| app.world_page.press_note(from));
    let link = shell
        .text_bounds(|words| words.contains("Find Ford"))
        .unwrap();
    shell.click_at(gpui::point(link.left() + px(5.), link.center().y));
    assert_eq!(shell.selected_world_note(), Some(id));
    crate::gui::pages::sessions::tests::new_session_on_page(&mut shell, "Night crossing");
    shell.click("Timeline");
    shell.press("ctrl-j");
    assert!(shell.notes_open());
    shell.click("Close Notes");
    std::fs::write(
        &path,
        format!("{before}### Ford\n\n{}", "After the ford.\n\n".repeat(70)),
    )
    .unwrap();
    shell.reload_index(Some(id));
    look_up(&mut shell, "Trailbook");
    let y = shell.update(|root, _, _| root.pages.lookup.jump.scroll(id).offset().y);
    assert_eq!(
        y,
        px(0.),
        "opening a note by name after sync must start Lookup at its top"
    );
}

/// A note that holds only its title paints no Reader, so a link's request for its heading lives
/// until the host ends it. The host ends it when it shows a view that is not that note's reader,
/// though that view draws no Reader either: in World the repair editor of another file, in
/// Lookup a session's text. A sync then adds the heading, and the DM selects the note by name:
/// it opens at its top.
fn a_request_for_an_unpainted_note_ends_with_another_view(host: &str) {
    let mut shell = world("world-entry-links", default_size());
    let dir = shell.campaign().path;
    let file = dir.join("Hollow ledger.md");
    std::fs::write(&file, "# Hollow ledger\n\n").unwrap();
    let from = flat_entry(
        &mut shell,
        "NPCs/Guide.md",
        "Guide",
        "splat_type: npc",
        "A route.\n\n[[Hollow ledger#Beacon|Find beacon]]\n",
    );
    if host == "World" {
        // A file that does not parse, for the repair editor.
        let broken = splat::character::stable_id("NPCs/Broken.md");
        std::fs::write(
            dir.join("NPCs/Broken.md"),
            format!(
                "---\nsplat_id: {broken}\nsplat_kind: world\nsplat_name: [Broken\n---\n\n# Broken\n"
            ),
        )
        .unwrap();
    }
    shell.reload_index(Some(from));
    let ledger = note_id(&mut shell, "Hollow ledger");
    if host == "Lookup" {
        crate::gui::pages::sessions::tests::new_session_on_page(&mut shell, "Amethyst chronicles");
        shell.update_and_notify(|root| {
            root.app
                .sessions
                .gv_note_set("An amethyst watchtower marked the pass.");
            root.app.sessions.flush();
        });
        shell.click_through(&["Timeline", "Lookup"]);
        shell.update_and_notify(|root| root.app.lookup.open_id(from));
    } else {
        shell.update_app(|app| app.world_page.press_note(from));
    }
    let link = shell.text_bounds(|words| words == "Find beacon").unwrap();
    shell.click_at(gpui::point(link.left() + px(5.), link.center().y));
    let scroll = shell.update(|root, _, _| {
        if host == "Lookup" {
            root.pages.lookup.jump.scroll(ledger)
        } else {
            root.pages.world.jump.scroll(ledger)
        }
    });
    let shows = |shell: &mut Shell| {
        if host == "Lookup" {
            shell.lookup_entry_name() == Some("Hollow ledger".to_owned())
        } else {
            shell.selected_world_note() == Some(ledger)
        }
    };
    assert!(shows(&mut shell), "{host} shows the ledger");
    assert_eq!(
        (
            scroll.offset().y,
            shell.read(|root| if host == "Lookup" {
                root.pages.lookup.jump.asked.pending()
            } else {
                root.pages.world.jump.asked.pending()
            })
        ),
        (px(0.), Some((ledger, "Beacon".to_owned()))),
        "{host}: the ledger opens at its top, and no Reader of it ends the request"
    );
    assert!(
        shell.has_text(|text| text.contains("no heading “Beacon”")),
        "{host}: even a title-only note reports the missing heading"
    );
    // Another view, which draws no Reader.
    if host == "Lookup" {
        shell.update_and_notify(|root| root.app.lookup.set_query("amethyst watchtower"));
        assert!(shell.read_app(|app| matches!(
            app.lookup.showing(),
            crate::lookup::panel_view::Showing::Written(_)
        )));
        assert!(shell.has_text(|words| words.contains("watchtower marked the pass")));
    } else {
        shell.click("1 note cannot be read");
        assert!(shell.read_app(|app| app.world_page.repair_open("NPCs/Broken.md")));
    }
    let filler = "On the road.\n\n".repeat(75);
    std::fs::write(
        &file,
        format!("# Hollow ledger\n\n{filler}### Beacon\n\n{filler}"),
    )
    .unwrap();
    shell.reload_index(Some(ledger));
    // The ledger by its name alone: no link asks for a heading.
    if host == "Lookup" {
        shell.update_and_notify(|root| root.app.lookup.set_query("Hollow ledger"));
    } else {
        shell.update_app(|app| app.world_page.press_note(ledger));
    }
    shell.settle();
    assert!(shows(&mut shell), "{host} shows the ledger again");
    let beacon = shell.shows_text("Beacon");
    assert_eq!(
        (scroll.offset().y, beacon),
        (px(0.), false),
        "{host}: the request ended with the other view, so the ledger opens at its top"
    );
}

/// One note in World and in Lookup at once: the pane that paints first lands the request.
fn two_panes_of_one_note() {
    let mut shell = world("world-entry-links", default_size());
    let path = shell.campaign().path.join("Trailbook.md");
    std::fs::write(
        &path,
        format!(
            "# Trailbook\n\n{}### Lantern ford\n\n{}",
            "On the road.\n\n".repeat(70),
            "After the ford.\n\n".repeat(70)
        ),
    )
    .unwrap();
    shell.reload_index(None);
    let id = note_id(&mut shell, "Trailbook");
    shell.update_app(|app| app.world_page.press_note(id));
    shell.click("Lookup");
    shell.insert_text("Lantern ford");
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Trailbook"));
    let (world, lookup) = shell.update(|root, _, _| {
        (
            root.pages.world.jump.scroll(id).offset().y,
            root.pages.lookup.jump.scroll(id).offset().y,
        )
    });
    // Issue 1004: the jump is the pane's that navigated. Lookup's search asked it, so Lookup
    // lands it, and World, which shows the same note and is painted first, does not move.
    assert!(
        world == px(0.) && lookup < px(-500.),
        "only the pane that asked lands its jump: World {world:?}, Lookup {lookup:?}"
    );
}

/// A chooser is valid only on the source note and index that resolved it.
#[test]
fn ambiguous_links_end_when_either_reader_changes() {
    for lookup in [false, true] {
        let mut shell = world("world-changing-choices", default_size());
        let dir = shell.campaign().path;
        let source = flat_entry(
            &mut shell,
            "Road.md",
            "Road",
            "splat_type: location",
            "[[Zzzzzz]]",
        );
        let other = flat_entry(
            &mut shell,
            "Ford.md",
            "Ford",
            "splat_type: location",
            "A boat.",
        );
        for folder in ["North", "South"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
            std::fs::write(dir.join(folder).join("Zzzzzz.md"), "A road.").unwrap();
        }
        shell.reload_index(Some(source));
        if lookup {
            shell.click("Lookup");
        }
        let open = |shell: &mut Shell, id| {
            shell.update_and_notify(|root| {
                if lookup {
                    root.app.lookup.open_id(id);
                } else {
                    root.app.world_page.press_note(id);
                }
            })
        };
        open(&mut shell, source);
        let count = |shell: &mut Shell| {
            shell.read_app(|app| {
                let reader = if lookup {
                    &app.lookup.reader
                } else {
                    &app.world_page.reader
                };
                reader.link_choices().len()
            })
        };
        for change in ["source", "insert", "delete"] {
            shell.update_and_notify(|root| {
                let index = root.app.lookup.index().unwrap();
                let to = index.note_link("Zzzzzz", None);
                if lookup {
                    root.app.lookup.open_destination(&to);
                } else {
                    root.app.world_page.reader.follow_to(&index, &to);
                }
            });
            assert_eq!(
                count(&mut shell),
                2,
                "Lookup {lookup} offers both files before {change}"
            );
            match change {
                "source" => open(&mut shell, other),
                "insert" => {
                    std::fs::write(dir.join("Aardvark.md"), "The first file.").unwrap();
                    shell.reload_index(Some(source));
                }
                _ => {
                    std::fs::remove_file(dir.join("South/Zzzzzz.md")).unwrap();
                    shell.reload_index(Some(source));
                }
            }
            assert_eq!(
                count(&mut shell),
                0,
                "Lookup {lookup} dismisses the old choice on {change}"
            );
            open(&mut shell, source);
        }
    }
}

#[test]
fn the_second_heading_survives_refresh_and_open() {
    let mut shell = world("lookup-duplicate-heading", default_size());
    let body = format!(
        "## Nightwatch\n\nThe ford.\n\n{}## Nightwatch\n\nThe quay.\n",
        "A road.\n\n".repeat(70)
    );
    let id = flat_entry(
        &mut shell,
        "Watch.md",
        "Watch",
        "splat_type: location",
        &body,
    );
    shell.reload_index(Some(id));
    shell.click("Lookup");
    shell.insert_text("Nightwatch");
    let row = shell.read_app(|app| {
        app.lookup
            .result_rows()
            .iter()
            .position(|row| row.detail.starts_with("Section 2"))
            .expect("second section labelled")
    });
    assert!(
        shell.read_app(|app| app.lookup.result_file(row).is_none()),
        "a repeated heading has no copyable link"
    );
    shell.click(&format!("id:lookup-result-{row}"));
    shell.reload_index(Some(id));
    assert_eq!(
        shell.read_app(|app| app.lookup.highlighted()),
        Some(row),
        "reload keeps the occurrence"
    );
    shell.expect_no_target("Pin section…", "a repeated heading cannot be pinned");
    shell.click("Open in World");
    let campaign = shell.campaign().id;
    let caret = shell.update(|root, window, cx| {
        root.pages
            .world
            .jump
            .editor(campaign, id, window, cx)
            .caret(cx)
    });
    assert_eq!(
        caret,
        body.rfind("Nightwatch").unwrap(),
        "the second section opens in World"
    );
}

/// Two passages with the same words. Open the second through either search.
#[test]
fn a_search_excerpt_keeps_its_occurrence_in_world() {
    for lookup in [false, true] {
        let mut shell = world("world-search-passage", default_size());
        let body = format!(
            "## Quay\n\nA vesperbell rings.\n\n{}## Ford\n\nA vesperbell rings.\n\n{}",
            "Beside the road.\n\n".repeat(70),
            "After the crossing.\n\n".repeat(60)
        );
        let expected = body.rfind("vesperbell").unwrap();
        let id = flat_entry(&mut shell, "Road.md", "Road", "splat_type: location", &body);
        shell.reload_index(Some(id));
        if lookup {
            shell.click("Lookup");
        } else {
            shell.click("Search the world");
        }
        shell.insert_text("vesperbell");
        if !lookup {
            shell.press("enter");
        }
        shell.click(if lookup {
            "id:lookup-world-sections"
        } else {
            "id:world-sections"
        });
        shell.click_starting("Ford · Line ");
        if lookup {
            shell.click("Open in World");
        }
        shell.settle();
        assert_eq!(shell.selected_world_note(), Some(id));
        let campaign = shell.campaign().id;
        let (offset, caret) = shell.update(|root, window, cx| {
            let reader = &mut root.pages.world.jump;
            (
                reader.scroll(id).offset().y,
                reader.editor(campaign, id, window, cx).caret(cx),
            )
        });
        assert_eq!(caret, expected, "Lookup {lookup}: second occurrence");
        assert!(
            offset < px(-500.),
            "Lookup {lookup}: passage in view {offset:?}"
        );
        if !lookup {
            for heading in ["Quay", "Ford"] {
                shell.choose_menu("Sections", heading);
            }
            crate::gui::tests::history_pair(
                &mut shell,
                "Road",
                [
                    ("Section 1 · Quay", body.find("Quay").unwrap()),
                    ("Section 2 · Ford", body.find("Ford").unwrap()),
                ],
                |shell| {
                    shell.update(|root, window, cx| {
                        root.pages
                            .world
                            .jump
                            .editor(campaign, id, window, cx)
                            .caret(cx)
                    })
                },
            );
            shell.right_click("id:nav-back");
            assert!(
                shell.has_text(
                    |line| line.starts_with("Line ") && line.contains("A vesperbell rings.")
                ),
                "show the original excerpt"
            );
            shell.press("escape");
        }
        let stale = shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            let item = &index.items[index.position(id).unwrap()];
            item.lines
                .iter()
                .rev()
                .find_map(|line| line.search_excerpt(&["vesperbell".into()]))
                .unwrap()
                .1
        });
        shell.update_app(|app| {
            app.world_notes.texts().edited(
                campaign,
                id,
                crate::world::texts::Place::World,
                &body.replace("vesperbell", "wind chime"),
            );
            app.world_page.open_passage(id, Some(stale));
        });
        shell.settle();
        assert!(shell.has_text(|words| words.contains("The passage changed.")));
    }
}

/// One source appears in both groups. Its fourth excerpt leads to the actual paragraph.
#[test]
fn expand_mentions_and_open_the_source_line() {
    let mut shell = world("world-from-other-notes", default_size());
    let id = flat_entry(
        &mut shell,
        "Quay.md",
        "Quay",
        "splat_type: location",
        "By the sea.",
    );
    let body = format!(
        "[[Quay]] sent a letter.\n\nQuay is near.\n\nQuay is quiet.\n\nQuay is small.\n\n{}Quay has lights.\n\n{}",
        "Beside the road.\n\n".repeat(70),
        "After the crossing.\n\n".repeat(60)
    );
    let source = flat_entry(&mut shell, "Road.md", "Road", "splat_type: location", &body);
    shell.reload_index(Some(id));
    shell.update_app(|app| app.world_page.press_note(id));
    shell.target_starting("Backlinks · ");
    shell.target_starting("Mentions · ");
    shell.expect_no_target("Quay has lights.", "only three mentions initially");
    shell.click("Show all 4 excerpts");
    shell.click(Query::link("Quay has lights."));
    shell.settle();
    assert_eq!(shell.selected_world_note(), Some(source));
    let campaign = shell.campaign().id;
    let caret = shell.update(|root, window, cx| {
        root.pages
            .world
            .jump
            .editor(campaign, source, window, cx)
            .caret(cx)
    });
    assert_eq!(caret, body.find("Quay has lights.").unwrap());
    shell.press("alt-left");
    shell.settle();
    shell.expect_bounds("Show fewer excerpts", "Back keeps Road expanded");
    let source_at = shell.read_app(|app| app.lookup.index().unwrap().position(source).unwrap());
    let number = body[..caret].lines().count();
    shell.click(&format!("id:world-link-mention-{source_at}-{number}"));
    shell.settle();
    let linked = shell.update(|root, window, cx| {
        root.pages
            .world
            .jump
            .editor(campaign, source, window, cx)
            .caret(cx)
    });
    assert_eq!(
        linked,
        caret + "[[".len(),
        "Link mention opens the edited occurrence"
    );
    shell.press("alt-left");
    shell.settle();
    let path = shell.campaign().path.join("Road.md");
    let short = std::fs::read_to_string(&path).unwrap();
    let mut long = short.clone();
    for n in 1..=42 {
        long.push_str(&format!("\n\nQuay beacon {n}."));
    }
    std::fs::write(&path, long).unwrap();
    shell.reload_index(Some(id));
    shell.update_app(|app| app.world_page.press_note(id));
    if shell.has_target("Show all 45 excerpts") {
        shell.click("Show all 45 excerpts");
    }
    shell.click("Next");
    shell.click(Query::link("Quay beacon 42."));
    shell.press("alt-left");
    shell.settle();
    shell.expect_bounds(
        Query::link("Quay beacon 42."),
        "Back keeps the later excerpt page",
    );
    std::fs::write(&path, short).unwrap();
    shell.reload_index(Some(id));
    shell.expect_bounds(
        Query::link("Quay is near."),
        "clamp the old page to the shorter source",
    );
}

/// The two identical links are far apart under one heading. Recent play
/// shows the last one first. Neither the heading nor a text search suffices.
#[test]
fn a_session_excerpt_opens_the_actual_occurrence() {
    use crate::gui::pages::sessions::tests::{new_session_on_page, session_file};

    let mut shell = world_over("world-session-passage", Seed::Campaign, default_size());
    let id = flat_entry(
        &mut shell,
        "Quay.md",
        "Quay",
        "splat_type: location",
        "By the sea.",
    );
    new_session_on_page(&mut shell, "The crossing");
    let file = session_file(&mut shell);
    let source = crate::world::note_id(&crate::world::indexed_path(&shell.campaign().path, &file));
    let body = format!(
        "# The crossing\n\n## What happened\n\n[[Quay|The pier]] was empty.\n\n{}[[Quay|The pier]] was empty.\n\nA vesperbell rang.\n\n{}The foxfireglyph glowed.\n\nBeyond the ford.\n\n{}",
        "Along the road.\n\n".repeat(70),
        "The road grew dark. ".repeat(180),
        "After the crossing.\n\n".repeat(60)
    );
    shell.update_and_notify(|root| {
        root.app.sessions.gv_note_set(&body);
        root.app.sessions.flush();
    });
    let before = std::fs::read(&file).unwrap();
    shell.show_page(Page::World);
    shell.reload_index(Some(id));
    shell.update_and_notify(|root| root.app.world_page.press_note(id));
    shell.click("id:world-play-0");
    shell.settle();
    assert_eq!(shell.selected_world_note(), Some(source));
    let scroll = shell.update(|root, _, _| root.pages.world.jump.scroll(source));
    let landed = scroll.offset().y;
    assert!(
        landed < px(-500.) && shell.shows_text("A vesperbell rang."),
        "Recent play opened the second link at {landed:?}"
    );
    shell.click("id:nav-back");
    assert_eq!(shell.selected_world_note(), Some(id));
    shell.click("id:nav-forward");
    shell.settle();
    assert_eq!(shell.selected_world_note(), Some(source));
    assert_eq!(
        shell.update(|root, _, _| root.pages.world.jump.scroll(source).offset().y),
        landed
    );
    shell.click("Open this session");
    shell.settle();
    let caret = shell.update(|root, _, cx| {
        crate::gui::pages::sessions::note::visible_editor(root)
            .unwrap()
            .caret(cx)
    });
    assert_eq!(
        caret,
        body.rfind("[[Quay").unwrap(),
        "the editable session opens at the second link"
    );
    shell.press("alt-left");
    shell.settle();
    assert_eq!(
        shell.selected_world_note(),
        Some(source),
        "Back returns to the session preview"
    );
    let stale = shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        let item = &index.items[index.position(source).unwrap()];
        item.lines
            .iter()
            .find_map(|line| line.search_excerpt(&["vesperbell".into()]))
            .unwrap()
            .1
    });
    shell.update(|root, _, _| {
        root.pages
            .world
            .jump
            .scroll(source)
            .set_offset(gpui::point(px(0.), px(0.)))
    });
    assert!(shell.shows_text("Along the road."));
    shell.click("Section: What happened");
    assert!(!shell.shows_text("Along the road."));
    shell.update_and_notify(|root| {
        root.app
            .world_page
            .open_passage(source, Some(stale.clone()))
    });
    shell.settle();
    assert!(
        shell.shows_text("A vesperbell rang."),
        "the hidden paragraph opened"
    );
    shell.update_and_notify(|root| root.app.world_page.press_note(id));
    shell.click("Lookup");
    shell.insert_text("vesperbell");
    shell.settle();
    let y = shell.read(|root| {
        root.pages
            .lookup
            .written
            .as_ref()
            .expect("the session hit")
            .scroll
            .offset()
            .y
    });
    assert!(
        y < px(-500.) && shell.shows_text("A vesperbell rang."),
        "Lookup shows the matching sentence at {y:?}"
    );
    shell.press("enter");
    shell.update_and_notify(|root| root.app.lookup.set_query("foxfireglyph"));
    shell.settle();
    assert!(
        shell.shows_text("Beyond the ford."),
        "Lookup shows the end of the wrapped paragraph"
    );
    shell.press("enter");
    let at = |shell: &mut Shell| {
        shell.read(|root| {
            root.pages
                .lookup
                .written
                .as_ref()
                .unwrap()
                .scroll
                .offset()
                .y
        })
    };
    let later = at(&mut shell);
    shell.press("alt-left");
    assert_eq!(
        shell.lookup_query(),
        "vesperbell",
        "Back returns to the first query"
    );
    assert_eq!(at(&mut shell), y, "Back returns to the first paragraph");
    shell.press("alt-right");
    assert_eq!(
        shell.lookup_query(),
        "foxfireglyph",
        "Forward restores the second query"
    );
    assert_eq!(at(&mut shell), later, "Forward restores its scroll");
    shell.press("escape");
    assert_eq!(
        std::fs::read(&file).unwrap(),
        before,
        "the session stays read-only"
    );

    shell.update_and_notify(|root| {
        root.app
            .sessions
            .gv_note_set(&body.replace("vesperbell", "wind chime"));
        root.app.sessions.flush();
    });
    shell.reload_index(Some(id));
    shell.update_and_notify(|root| root.app.world_page.open_passage(source, Some(stale)));
    shell.settle();
    assert!(shell.has_text(|text| text.contains("The passage changed.")));
}

/// A link to a heading in a rule's closed Source text section does not jump, and opening the
/// section later shows its start.
fn a_heading_in_a_closed_section_does_not_jump() {
    let mut shell = world("world-entry-links", default_size());
    let from = flat_entry(
        &mut shell,
        "NPCs/Linker.md",
        "Linker",
        "splat_type: npc",
        "[[Lantern rule#Ford|Find Ford]]\n",
    );
    let target = Uuid::from_u128(0xf0ad);
    let file = shell.campaign().path.join("Lantern rule.md");
    let filler = "Trail conditions.\n\n".repeat(90);
    std::fs::write(&file,format!("---\nsplat_schema: 2\nsplat_id: {target}\nsplat_kind: rule\nsplat_name: Lantern rule\nsplat_reading:\n  title: Lantern rule\n  summary: Rain on the trail.\n---\n\n# Lantern rule\n\n## Source text\n\n{filler}### Ford\n\n{filler}")).unwrap();
    shell.reload_index(Some(target));
    shell.update_app(|app| app.world_page.press_note(from));
    let link = shell.text_bounds(|s| s.contains("Find Ford")).unwrap();
    shell.click_at(gpui::point(link.left() + px(5.), link.center().y));
    assert_eq!(shell.selected_world_note(), Some(target));
    let before = shell.update(|root, _, _| root.pages.world.jump.scroll(target).offset().y);
    shell.click("Source text");
    let after = shell.update(|root, _, _| root.pages.world.jump.scroll(target).offset().y);
    assert_eq!(before, px(0.), "the link moved nothing");
    assert!(
        after > px(-500.),
        "opening Source text should show its start"
    );
}

/// Links to headings the note lacks, pressed one after another, leave no request.
fn links_to_missing_headings_end_at_once() {
    let mut shell = world("world-entry-links", default_size());
    let from = flat_entry(
        &mut shell,
        "NPCs/Linker.md",
        "Linker",
        "splat_type: npc",
        "[[Road Log#Ford|Find ford]]\n",
    );
    let dir = shell.campaign().path;
    // Following the first link focuses the destination's opening paragraph.
    // Leave both subsequent links in rendered paragraphs for the mouse.
    std::fs::write(
        dir.join("Road Log.md"),
        "# Road Log\n\nRoad notes.\n\n[[Road Log#Mill|Find mill]] here.\n\n[[Other book|Other book without heading]] here.\n",
    )
    .unwrap();
    std::fs::write(dir.join("Other book.md"), "# Other book\n\nOther words.\n").unwrap();
    shell.reload_index(None);
    let id = note_id(&mut shell, "Road Log");
    shell.update_app(|app| app.world_page.press_note(from));
    let press = |shell: &mut Shell, words: &str| {
        let link = shell
            .text_bounds(|s| s.contains(words))
            .unwrap_or_else(|| panic!("no text {words}"));
        shell.click_at(gpui::point(link.left() + px(5.), link.center().y));
    };
    let wanted = |shell: &mut Shell| shell.read(|root| root.pages.world.jump.asked.pending());
    // Road Log has neither heading: each request ends with the note's complete frame.
    press(&mut shell, "Find ford");
    assert_eq!(shell.selected_world_note(), Some(id));
    assert_eq!(wanted(&mut shell), None, "Ford");
    assert!(shell.has_text(|words| words.contains("no heading “Ford”")));
    press(&mut shell, "Find mill");
    assert_eq!(wanted(&mut shell), None, "Mill");
    assert!(shell.has_text(|words| words.contains("no heading “Mill”")));
    press(&mut shell, "Other book without heading");
    assert_eq!(wanted(&mut shell), None);
    shell.update_app(|app| app.world_page.press_note(id));
    assert_eq!(wanted(&mut shell), None);
    assert_eq!(
        shell.update(|root, _, _| root.pages.world.jump.scroll(id).offset().y),
        px(0.)
    );
}

/// A heading only under the open selection is not drawn: the request ends with the frame, and a
/// quiet frame then looks at no heading.
fn a_heading_under_the_selection_ends_the_request() {
    let mut totals = Vec::new();
    for count in [16, 48] {
        let mut shell = world("world-duplicate-camp", default_size());
        let body = format!(
            "[[Fern#Camp|Camp link]]\n\n{}After the camps.\n",
            "### Camp\n\n".repeat(count)
        );
        let id = flat_entry(&mut shell, "NPCs/Fern.md", "Fern", "splat_type: npc", &body);
        shell.reload_index(Some(id));
        shell.update_app(|app| app.world_page.press_note(id));
        shell.update(|root, window, cx| {
            let campaign = root.app.campaigns.active_campaign().unwrap().id;
            let note = root.pages.world.jump.editor(campaign, id, window, cx);
            let words = note.read(cx).words;
            note.select_with_direction(
                words.find("### Camp").unwrap()..words.find("After the camps").unwrap() - 1,
                true,
                window,
                cx,
            );
            note.focus(window, cx);
        });
        let link = shell
            .text_bounds(|s| s.contains("Camp link"))
            .expect("link is visible near selection start");
        shell.click_at(gpui::point(link.left() + px(5.), link.center().y));
        assert_eq!(
            shell.read(|root| root.pages.world.jump.asked.pending()),
            None,
            "{count} Camps: the request ended with the note's complete frame"
        );
        crate::gui::kit::markdown::HEADING_VISITS.set(0);
        shell.frame_cost(2);
        totals.push(crate::gui::kit::markdown::HEADING_VISITS.get());
    }
    assert_eq!(totals, [0, 0], "a quiet frame looks at no heading");
}

/// A link, from another note, to the heading under the note's open block.
fn a_link_to_the_heading_under_the_caret() {
    let mut shell = world("world-duplicate-camp", default_size());
    let body = format!(
        "Start of the road.\n\n{}### Camp\n\n{}",
        "On the road.\n\n".repeat(60),
        "After the camp.\n\n".repeat(60)
    );
    let id = flat_entry(&mut shell, "NPCs/Fern.md", "Fern", "splat_type: npc", &body);
    let path = shell.campaign().path.join("Trailbook.md");
    std::fs::write(path, "# Trailbook\n\n[[Fern#Camp|Find camp]] here.\n").unwrap();
    shell.reload_index(Some(id));
    let from = note_id(&mut shell, "Trailbook");
    shell.update_app(|app| app.world_page.press_note(id));
    shell.update(|root, window, cx| {
        let campaign = root.app.campaigns.active_campaign().unwrap().id;
        let note = root.pages.world.jump.editor(campaign, id, window, cx);
        let at = note.read(cx).words.find("### Camp").unwrap() + 4;
        note.set_caret(at, window, cx);
        note.focus(window, cx);
    });
    shell.update(|root, _, _| {
        root.pages
            .world
            .jump
            .scroll(id)
            .set_offset(gpui::point(px(0.), px(0.)))
    });
    shell.update_app(|app| app.world_page.press_note(from));
    let link = shell.text_bounds(|s| s.contains("Find camp")).unwrap();
    shell.click_at(gpui::point(link.left() + px(5.), link.center().y));
    assert_eq!(shell.selected_world_note(), Some(id));
    let pending = shell.read(|root| root.pages.world.jump.asked.pending());
    let early = shell.update(|root, _, _| root.pages.world.jump.scroll(id).offset().y);
    shell.update(|root, window, cx| {
        let campaign = root.app.campaigns.active_campaign().unwrap().id;
        let note = root.pages.world.jump.editor(campaign, id, window, cx);
        note.set_caret(1, window, cx);
        note.focus(window, cx);
    });
    let after = shell.update(|root, _, _| root.pages.world.jump.scroll(id).offset().y);
    assert_eq!(pending, None, "the jump ended");
    assert!(
        early < px(-500.),
        "Camp under the earlier caret is visible: {early:?}"
    );
    assert!(
        after > px(-500.),
        "moving the caret returns to the start: {after:?}"
    );
}

/// A `##` section mark that World draws and an earlier `###` heading of the same name that the
/// Reader draws, on the note's first show.
fn a_section_mark_and_a_reader_heading_of_one_name() {
    let mut shell = world("world-entry-links", default_size());
    let from = flat_entry(
        &mut shell,
        "NPCs/Linker.md",
        "Linker",
        "splat_type: npc",
        "[[Fern#Camp|Find camp]]\n",
    );
    let to = flat_entry(
        &mut shell,
        "NPCs/Fern.md",
        "Fern",
        "splat_type: npc",
        &format!(
            "{}### Camp\n\nFirst camp.\n\n{}## Camp\n\nSecond camp.\n\n{}",
            "On the road.\n\n".repeat(40),
            "Between camps.\n\n".repeat(60),
            "After camp.\n\n".repeat(60)
        ),
    );
    shell.reload_index(Some(to));
    shell.update_app(|app| app.world_page.press_note(from));
    let link = shell
        .text_bounds(|words| words.contains("Find camp"))
        .unwrap();
    shell.click_at(gpui::point(link.left() + px(5.), link.center().y));
    let (offset, top) = shell.update(|root, _, _| {
        let scroll = root.pages.world.jump.scroll(to);
        (scroll.offset().y, scroll.bounds().top())
    });
    let texts = shell.texts();
    let at = |words: &str| {
        texts
            .iter()
            .find(|(w, _)| w.contains(words))
            .map(|(_, b)| b.top() - top)
    };
    // The Reader lands it on the earlier `###` heading before World's section mark: the view
    // shows the first Camp at its top, as on `main`.
    assert!(offset < px(-500.), "the link moved the view: {offset:?}");
    assert!(
        at("First camp.").is_some_and(|y| y > px(0.) && y < px(100.)),
        "the first Camp is at the view's top: {:?}",
        at("First camp.")
    );
    assert_eq!(
        at("Second camp."),
        None,
        "the section's Camp is out of view"
    );
    assert_eq!(
        shell.read(|root| root.pages.world.jump.asked.pending()),
        None
    );
}

/// Leaving the table must not bind a thread or a decision to the next session or note.
#[test]
fn world_unfinished_answers_and_threads_after_play() {
    use crate::gui::pages::sessions::tests::{new_session_on_page, session_file};
    const NAME: &str = "world-after-play";
    for (width, height) in [(960, 1080), (1200, 800), (1920, 1080)] {
        let mut shell = Shell::sized(NAME, Seed::Campaign, width as f32, height as f32);
        let ira = flat_entry(
            &mut shell,
            "Ira.md",
            "Ira",
            "splat_type: npc",
            "- [ ] Who sent Ira?\n",
        );
        let esen = flat_entry(
            &mut shell,
            "Esen.md",
            "Esen",
            "splat_type: npc",
            "- [ ] Has Esen arrived?\n",
        );
        shell.click_through(&["Session", "New session"]);
        shell.type_text("Fog");
        shell.replace_in("Date", "2001-01-01");
        shell.click("Create session");
        let first = session_file(&mut shell);
        let first_words = std::fs::read(&first).unwrap();
        let session = shell.selected_session().unwrap();
        assert!(shell.update_app(|app| app.sessions.gv_start_play(session)));
        let show = |shell: &mut Shell, id| {
            shell.show_page(Page::World);
            shell.reload_index(Some(id));
            shell.update_and_notify(|root| root.app.world_page.press_note(id));
        };
        show(&mut shell, ira);
        shell.click("Add thread…");
        shell.press("escape");
        shell.expect_no_target(
            "Thread",
            "an untouched thread needs no discard confirmation",
        );
        shell.click("Add thread…");
        let thread = "[[Ira]] owes a chart.";
        shell.replace_in("Thread", thread);
        shell.press("escape");
        shell.expect_bounds("Thread", "Escape leaves the unfinished task in place");
        shell.click("Hide connections");
        shell.show_page(Page::Sessions);
        shell.advance_clock(std::time::Duration::from_secs(2));
        shell.settle();
        shell.update_app(|app| app.recovery.finish_writes(true));
        shell.click("Draft saved locally");
        shell.click_starting("Thread · Ira · ");
        shell.settle();
        shell.press("ctrl-a ctrl-c");
        assert_eq!(
            shell.clipboard_text().as_deref(),
            Some(thread),
            "return to the hidden thread with its keyboard focus"
        );
        shell.click_starting("Questions ·");
        shell.click("Answer Who sent Ira?");
        show(&mut shell, esen);
        shell.expect_no_target(
            "Answer Has Esen arrived?",
            "a new note starts with its questions closed",
        );
        shell.scroll_into_view("Answer questions (1)");
        shell.click("Answer questions (1)");
        shell.scroll_into_view("Answer Has Esen arrived?");
        shell.click("Answer Has Esen arrived?");
        shell.expect_unclipped("Back to note");
        shell.press("escape");
        shell.click_starting("Questions ·");
        shell.click("Answer Who sent Ira?");
        shell.insert_text("A false lead");
        shell.click("Discard answer draft");
        shell.expect_no_target("Resume answer", "the answer was discarded");
        shell.click("Answer Who sent Ira?");
        shell.insert_text("  The ferryman");
        shell.click("All questions");
        shell.expect_no_target(
            "Resolve: Who sent Ira?",
            "an unfinished answer owns its tick",
        );
        shell.click("Answer Has Esen arrived?");
        shell.insert_text("At dusk");
        shell.press("escape");
        shell.expect_unclipped("Resume answer to Who sent Ira?");
        shell.expect_unclipped("Resume answer to Has Esen arrived?");
        shell.capture(&format!("{NAME}__07-two-drafts__{width}x{height}"));
        shell.click("Resume answer to Who sent Ira?");
        assert!(
            shell.read_app(|app| app.world_page.answer().unwrap().words().2 == "  The ferryman")
        );
        shell.press("escape");
        shell.click("Resume answer to Has Esen arrived?");
        assert!(shell.read_app(|app| app.world_page.answer().unwrap().words().2 == "At dusk"));
        shell.click("Discard answer draft");
        shell.click(&undo_words(
            crate::design::outcome::Verb::Discard,
            "Has Esen arrived?",
        ));
        assert!(shell.read_app(|app| app.world_page.answer().unwrap().words().2 == "At dusk"));
        shell.click("Discard answer draft");
        shell.click("Answer Has Esen arrived?");
        shell.insert_text("At dawn");
        shell.press("escape");
        shell.settle();
        let mut shell = shell.reopen(NAME);
        show(&mut shell, esen);
        shell.scroll_into_view("Answer questions (1)");
        shell.click("Answer questions (1)");
        shell.click("Resume answer to Has Esen arrived?");
        shell.press("ctrl-a ctrl-c");
        assert_eq!(shell.clipboard_text().as_deref(), Some("At dawn"));
        shell.click("Discard answer draft");
        shell.click_starting("Questions ·");
        shell.click("Resolve: Has Esen arrived?");
        shell.reload_index(None);
        let esen_file = shell.campaign().path.join("Esen.md");
        assert!(
            std::fs::read_to_string(&esen_file)
                .unwrap()
                .contains("- [x] Has Esen arrived?")
        );
        shell.click_starting("Resolved ");
        assert!(shell.has_target("Has Esen arrived?"));
        shell.expect_no_target("Resume answer", "Ira is outside the resolved questions");
        shell.expect_unclipped("All unfinished answers (1)");
        shell.capture(&format!("{NAME}__01-resume__{width}x{height}"));
        show(&mut shell, esen);
        shell.expect_no_target("Thread", "Ira's thread is private to Ira");
        let mut shell = shell.reopen(NAME);
        show(&mut shell, ira);
        assert!(shell.update_app(|app| app.sessions.gv_played().is_none()));
        shell.expect_no_target("Save thread", "the old session is no longer in play");
        shell.click_starting("Copy thread from Session 1");
        assert_eq!(shell.clipboard_text().as_deref(), Some(thread));
        shell.capture(&format!("{NAME}__02-no-play__{width}x{height}"));
        shell.click_starting("Questions ·");
        shell.click("Resume answer");
        shell.press("escape");
        shell.click("Resume answer");
        shell.click("Discard answer draft");
        let undo_answer = undo_words(crate::design::outcome::Verb::Discard, "Who sent Ira?");
        shell.expect_unclipped(&undo_answer);
        shell.capture(&format!("{NAME}__05-answer-discard__{width}x{height}"));
        shell.click(&undo_answer);
        assert!(
            shell.read_app(|app| app.world_page.answer().map(|draft| draft.words())
                == Some(("Ira", "Who sent Ira?", "  The ferryman")))
        );
        let path = shell.campaign().path.join("Ira.md");
        let old = std::fs::read_to_string(&path).unwrap();
        let replace = |question: &str| {
            old.replace(
                "- [ ] Who sent Ira?",
                &format!("From the bridge.\n\n{question}"),
            )
        };
        for question in [
            "- [ ] Where is Ira?",
            "- [ ] Who sent Ira?\n- [ ] Who sent Ira?",
        ] {
            let outside = replace(question);
            std::fs::write(&path, &outside).unwrap();
            shell.click("Save answer");
            shell.settle();
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                outside,
                "keep {question}"
            );
            shell.expect_no_target("id:world-answer-reconnect", "do not guess the question");
        }
        let moved = replace("- [ ] Who sent Ira?");
        std::fs::write(&path, &moved).unwrap();
        shell.click("Save answer");
        shell.settle();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            moved,
            "confirm the moved question"
        );
        shell.capture(&format!("{NAME}__reconnect__{width}x{height}"));
        shell.click_starting("Answer moved question on line");
        shell.reload_index(None);
        assert!(
            std::fs::read_to_string(shell.campaign().path.join("Ira.md"))
                .unwrap()
                .contains("- [x] Who sent Ira? The ferryman")
        );
        assert!(
            std::fs::read_to_string(esen_file)
                .unwrap()
                .contains("- [x] Has Esen arrived?")
        );
        new_session_on_page(&mut shell, "Daybreak");
        let session = shell.selected_session().unwrap();
        assert!(shell.update_app(|app| app.sessions.gv_start_play(session)));
        let second = session_file(&mut shell);
        let second_words = std::fs::read(&second).unwrap();
        show(&mut shell, ira);
        shell.expect_bounds("Add thread…", "the current session can accept its own task");
        shell.update(|_, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(String::new()))
        });
        shell.click_starting("Copy thread from Session 1");
        assert_eq!(shell.clipboard_text().as_deref(), Some(thread));
        assert_eq!(std::fs::read(&second).unwrap(), second_words);
        assert_eq!(std::fs::read(&first).unwrap(), first_words);
        shell.capture(&format!("{NAME}__03-new-play__{width}x{height}"));

        // Keep the current draft while discarding only the earlier draft.
        let old = shell.target_starting("Copy thread from Session 1");
        let discard = shell.target_starting("Discard thread draft from Session 1");
        shell.click("Add thread…");
        let current = "[[Ira]] mends the sail.";
        shell.replace_in("Thread", current);
        let active = shell.target_starting("Discard thread draft from Session 2");
        let undo = |name: &str| {
            undo_words(
                crate::design::outcome::Verb::Discard,
                &name.replace("Discard thread draft from", "thread from"),
            )
        };
        shell.click(&active);
        shell.expect_unclipped(&undo(&active));
        shell.capture(&format!("{NAME}__06-active-discard__{width}x{height}"));
        shell.click(&undo(&active));
        shell.click("Thread");
        shell.press("ctrl-a ctrl-c");
        assert_eq!(shell.clipboard_text().as_deref(), Some(current));
        shell.click(&active);
        shell.expect_no_target("Thread", "only the current draft was discarded");
        shell.click(&old);
        assert_eq!(shell.clipboard_text().as_deref(), Some(thread));
        shell.click("Add thread…");
        shell.replace_in("Thread", current);
        shell.expect_unclipped(&discard);
        shell.click(&discard);
        shell.expect_unclipped(&undo(&discard));
        shell.capture(&format!("{NAME}__04-discard__{width}x{height}"));
        shell.click(&undo(&discard));
        shell.expect_unclipped(&old);
        shell.click(&discard);
        shell.expect_no_target(&old, "the earlier draft is gone");
        shell.click("Thread");
        shell.press("ctrl-a ctrl-c");
        assert_eq!(shell.clipboard_text().as_deref(), Some(current));
        let mut shell = shell.reopen(NAME);
        show(&mut shell, ira);
        shell.expect_no_target(&old, "the discarded draft stays gone after restart");
        assert_eq!(std::fs::read(&second).unwrap(), second_words);
        assert_eq!(std::fs::read(&first).unwrap(), first_words);
        if width == 1200 {
            let pier = flat_entry(
                &mut shell,
                "Pier.md",
                "Pier",
                "splat_type: location",
                "- [ ] Where is Ira?\n- [ ] Where is Esen?\n",
            );
            show(&mut shell, pier);
            shell.click_starting("Questions ·");
            for (question, words) in [
                ("Where is Ira?", "At the gate"),
                ("Where is Esen?", "At the inn"),
            ] {
                shell.click(&format!("Answer {question}"));
                shell.insert_text(words);
                shell.press("escape");
            }
            let mut shell = shell.reopen(NAME);
            show(&mut shell, pier);
            shell.click_starting("Questions ·");
            shell.click("Resume answer to Where is Esen?");
            shell.click("Save answer");
            shell.reload_index(Some(pier));
            shell.click("Resume answer to Where is Ira?");
            assert!(
                shell.read_app(|app| app.world_page.answer().unwrap().words().2 == "At the gate")
            );
            let file = std::fs::read_to_string(shell.campaign().path.join("Pier.md")).unwrap();
            assert!(file.contains("- [ ] Where is Ira?\n- [x] Where is Esen? At the inn"));
        }
    }
}

/// The window menu has room for a long trail even when the rail is narrow.
#[test]
fn window_history_layout() {
    #[derive(Debug)]
    struct History {
        visits: usize,
        settings: gpui::Pixels,
    }
    let views = crate::gui::harness::layout(
        "window-history",
        Seed::Campaign,
        |shell| {
            let stops: Vec<_> = (1..=48)
                .map(|n| {
                    let name = format!("Beacon district · Pier {n}");
                    flat_entry(
                        shell,
                        &format!("Places/Pier {n}.md"),
                        &name,
                        "splat_type: location",
                        "The harbour watch patrols this pier.",
                    )
                })
                .collect();
            shell.show_page(Page::World);
            shell.reload_index(Some(stops[0]));
            // Keep each jump within the list's measured rows so that the list
            // follows the selection. Visit the last two notes in separate frames.
            let (earlier, last) = stops.split_at(stops.len() - 2);
            for batch in earlier.chunks(8) {
                shell.update_and_notify(|root| {
                    for &id in batch {
                        root.app.world_page.press_note(id);
                        crate::gui::places::observe(root);
                    }
                });
            }
            for &id in last {
                shell.update_and_notify(|root| root.app.world_page.press_note(id));
            }
            assert_eq!(shell.selected_world_note(), stops.last().copied());
            let current = shell.target_starting("Beacon district · Pier 48 ·");
            shell.expect_unclipped(&current);
            shell.right_click("id:nav-back");
        },
        |shell| {
            let back = shell.expect_unclipped("id:nav-back");
            let forward = shell.expect_unclipped("id:nav-forward");
            let first = shell.expect_unclipped("Beacon district · Pier 47");
            let mut piers = Vec::new();
            crate::gui::kit::probe::for_each_target(|name, _| {
                if let Some(number) = name.strip_prefix("Beacon district · Pier ")
                    && let Ok(number) = number.parse::<usize>()
                {
                    piers.push(number);
                }
            });
            assert_eq!(
                piers,
                (1..=47).rev().collect::<Vec<_>>(),
                "all earlier visits, newest first"
            );
            let scroll = shell
                .read_window(crate::gui::kit::menu::layer_scroll)
                .unwrap();
            assert!(scroll.bounds().size.height <= shell.size().height / 2.);
            assert!(scroll.max_offset().y > gpui::px(0.));
            let headings = shell
                .texts()
                .into_iter()
                .filter(|(name, at)| {
                    name == "World"
                        && at.left() >= first.left()
                        && at.left() < first.left() + crate::gui::theme::L
                })
                .map(|(_, at)| at)
                .collect::<Vec<_>>();
            assert!(
                headings.len() == 1 && headings[0].bottom() <= first.top(),
                "one World heading above the visits: {headings:?}"
            );
            let settings = shell.expect_unclipped("id:nav-settings");
            let keys = shell.expect_unclipped("id:nav-keys");
            assert_eq!(back.right(), forward.left());
            assert!(first.left() >= back.left() && first.right() > forward.right());
            assert!(settings.right() <= keys.left());
            let visits = shell.whole_rows("nav-back-menu");
            let page = (f32::from(scroll.bounds().size.height) / f32::from(first.size.height))
                .floor() as usize
                - 1;
            shell.press("pagedown");
            let destination = format!("Beacon district · Pier {}", 47 - page);
            let row = shell.expect_unclipped(&destination);
            assert!(
                crate::gui::kit::probe::focused()
                    .is_some_and(|(focus, _)| focus.contains(&row.center())),
                "Page Down focuses {destination} with one row of overlap"
            );
            shell.press("pageup enter");
            assert_eq!(
                shell.selected_world_note(),
                Some(note_id(shell, "Beacon district · Pier 47")),
                "Page Up returns to the first visit before Enter"
            );
            // Moving the wheel leaves the keyboard on its visit. Show it again
            // before letting a key take the DM away from the current note.
            for (key, pier) in [("enter", 46), ("space", 45)] {
                shell.right_click("id:nav-back");
                let choice = format!("Beacon district · Pier {pier}");
                let target = shell.expect_unclipped(&choice);
                let menu = shell
                    .read_window(crate::gui::kit::menu::layer_scroll)
                    .unwrap();
                shell.scroll(
                    target.center(),
                    gpui::ScrollDelta::Pixels(gpui::point(px(0.), -target.size.height * 5.)),
                    gpui::Modifiers::default(),
                );
                shell.settle();
                assert!(target.bottom() + menu.offset().y < menu.bounds().top());
                shell.press(key);
                shell.expect_unclipped(&choice);
                shell.press(key);
                assert_eq!(shell.selected_world_note(), Some(note_id(shell, &choice)));
            }
            History {
                visits,
                settings: settings.size.width,
            }
        },
    );
    let wider = views.desktop.settings > views.narrow.settings
        && views.desktop.settings > views.compact.settings
        && views.full_4k.settings >= views.desktop.settings;
    let taller = views.minimum.visits > 0
        && views.compact.visits > views.minimum.visits
        && views.desktop.visits > views.compact.visits
        && views.tall.visits > views.desktop.visits
        && views.full_4k.visits == views.tall.visits;
    assert!(
        wider && taller,
        "wider Settings target {wider}, more whole visits {taller}: {views:?}"
    );
}

/// World reads the played session's tasks even while that note holds unsaved words.
/// The source of a carry stays history when the carried copy is completed.
#[test]
fn world_continuity() {
    use crate::gui::pages::sessions::tests::{fixture_session, session_file};
    for (width, height) in [(960, 1080), (1200, 800), (1920, 1080)] {
        let mut shell = Shell::sized(
            "world-continuity",
            Seed::Campaign,
            width as f32,
            height as f32,
        );
        let outside = (width == 960)
            .then(|| crate::gui::pages::sessions::tests::external_sessions(&mut shell));
        let town = flat_entry(
            &mut shell,
            "Places/Bellhaven.md",
            "Bellhaven",
            "splat_type: location",
            "A port below the cliffs.\n",
        );
        let hall = flat_entry(
            &mut shell,
            "Places/Beacon Hall.md",
            "Beacon Hall",
            "splat_type: location\nsplat_in: '[[Bellhaven]]'",
            "The pilots meet here.\n\n- [ ] Who owns the light?\n",
        );
        let keeper = flat_entry(
            &mut shell,
            "Pilots/Ira.md",
            "Ira",
            "splat_type: pilot\naliases: [Nightjar]\nsplat_home: '[[Beacon Hall]]'\nsplat_in: '[[Bellhaven]]'\nsplat_part_of: ['[[Beacon Hall]]']",
            "Keeps watch on the southern channel.\n",
        );
        let pilot = flat_entry(
            &mut shell,
            "Pilots/Esen.md",
            "Esen",
            "splat_type: npc\nsplat_in: '[[Beacon Hall]]'",
            "An apprentice with an old chart.\n",
        );
        shell.click("Session");
        for title in ["Arrival", "Fog", "The promise"] {
            fixture_session(&mut shell, title);
        }
        let third = session_file(&mut shell);
        let prep = shell.selected_session().unwrap();
        let task = "[[Ira]] promised [[Esen]] a chart.";
        shell.update_app(|app| {
            assert_eq!(app.sessions.gv_selected_note().unwrap().number, 3);
            app.sessions.gv_note_set(&format!("# The promise\n\n## What happened\n\n[[Ira]] met [[Esen]].\n\n## Next time\n\n- [ ] {task}\n"));
            app.sessions.flush();
        });
        let original = std::fs::read(&third).unwrap();
        fixture_session(&mut shell, "The chart");
        let fourth = session_file(&mut shell);
        if let Some(folder) = &outside {
            assert!(
                fourth.starts_with(folder.path()),
                "using an external session folder"
            );
        }
        shell.click("Carry over");
        let carried = std::fs::read_to_string(&fourth).unwrap();
        let session = shell.selected_session().unwrap();
        assert!(shell.update_app(|app| app.sessions.gv_start_play(session)));
        assert!(
            carried.contains(&format!("- [ ] {task}")),
            "the promise travelled"
        );
        shell.show_page(Page::World);
        shell.reload_index(Some(hall));
        let show = |shell: &mut Shell, id| {
            shell.update_and_notify(|root| root.app.world_page.press_note(id));
            shell.settle();
        };
        let capture = |shell: &mut Shell, step: &str| {
            shell.capture(&format!("world-continuity__{step}__{width}x{height}"));
        };
        show(&mut shell, hall);
        shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            let facts = crate::world::related::related_facts(
                &index.items[index.position(hall).unwrap()],
                &index,
            );
            assert_eq!(
                facts.residents[0].detail, "Now at Bellhaven",
                "residence survives travel"
            );
            assert_eq!(facts.members[0].1[0].name, "Ira");
            assert!(matches!(facts.here.as_slice(), [only] if only.name == "Esen"));
            assert_eq!(index.contents(town, false).len(), 2);
            assert_eq!(
                index.contents(town, true).len(),
                3,
                "nested locations include the apprentice"
            );
        });
        capture(&mut shell, "01-outline");
        // Window history stays beside Splat, including on the first World visit.
        let buttons = |shell: &mut Shell| {
            ["id:nav-back", "id:nav-forward"].map(|name| shell.expect_unclipped(name))
        };
        let start = buttons(&mut shell);
        let keys = shell.expect_unclipped("id:nav-keys");
        let settings = shell.expect_unclipped("id:nav-settings");
        assert_eq!(keys.center().y, settings.center().y);
        assert!(settings.right() <= keys.left());
        assert_eq!(start[0].right(), start[1].left(), "history arrows touch");
        assert_eq!(start[1].right(), keys.right(), "aligned in the rail");
        assert!(
            start.iter().all(|b| b.size.width == b.size.height),
            "two square arrows"
        );
        shell.click("id:nav-back");
        assert_eq!(shell.page(), Page::Sessions, "Back crosses pages");
        assert_eq!(buttons(&mut shell), start);
        capture(&mut shell, "18-session");
        shell.click("id:nav-forward");
        assert_eq!(shell.page(), Page::World);
        assert_eq!(shell.selected_world_note(), Some(hall));
        shell.click_starting("Esen · ");
        assert_eq!(shell.selected_world_note(), Some(pilot));
        capture(&mut shell, "07-esen");
        shell.click_starting("Bellhaven · ");
        assert_eq!(shell.selected_world_note(), Some(town));
        capture(&mut shell, "08-bellhaven");
        let hover = crate::gui::harness::pointer::hover;
        shell.pointer_batch(vec![hover(start[0].center())]);
        capture(&mut shell, "16-hover-back");
        shell.right_click("id:nav-back");
        assert_eq!(shell.selected_world_note(), Some(town));
        let nearest = shell.expect_unclipped(Query::menu("Esen"));
        let oldest = shell.expect_unclipped(Query::menu("Beacon Hall"));
        assert!(nearest.top() < oldest.top(), "nearest visit first");
        let rail = shell.update(|root, window, cx| root.rail_width(window, cx));
        assert!(
            oldest.right() > rail,
            "the visit names have room beyond the rail"
        );
        capture(&mut shell, "12-back-menu");
        shell.pointer_batch(vec![hover(oldest.center())]);
        shell.click_at(oldest.center());
        assert_eq!(
            shell.selected_world_note(),
            Some(hall),
            "jump back two visits"
        );
        capture(&mut shell, "13-jump-back");
        shell.pointer_batch(vec![hover(start[1].center())]);
        capture(&mut shell, "17-hover-forward");
        shell.right_click("id:nav-forward");
        let nearest = shell.expect_unclipped(Query::menu("Esen"));
        let last = shell.expect_unclipped(Query::menu("Bellhaven"));
        assert!(nearest.top() < last.top(), "skipped visit stays first");
        capture(&mut shell, "14-forward-menu");
        shell.pointer_batch(vec![hover(last.center())]);
        shell.click_at(last.center());
        assert_eq!(
            shell.selected_world_note(),
            Some(town),
            "jump forward two visits"
        );
        capture(&mut shell, "15-jump-forward");
        shell.right_click("id:nav-back");
        shell.click("4 · The chart");
        assert_eq!(shell.page(), Page::Sessions, "jump across pages");
        capture(&mut shell, "19-jump-session");
        shell.right_click("id:nav-forward");
        capture(&mut shell, "20-session-forward-menu");
        shell.click(Query::menu("Beacon Hall"));
        assert_eq!(shell.page(), Page::World);
        assert_eq!(shell.selected_world_note(), Some(hall));
        shell.right_click("id:nav-forward");
        shell.press("escape");
        assert_eq!(shell.selected_world_note(), Some(hall));
        let menu_open = |shell: &mut Shell| shell.read_window(crate::gui::kit::menu::any_open);
        assert!(!menu_open(&mut shell), "Escape closes history");
        shell.click("id:active-campaign");
        shell.press("escape shift-tab");
        assert!(
            crate::gui::kit::probe::focused()
                .is_some_and(|(bounds, _)| bounds.center() == start[1].center()),
            "Shift+Tab reaches Forward from the campaign switcher, focus {:?}",
            crate::gui::kit::probe::focused()
        );
        assert!(
            shell.has_text(
                |words| words.starts_with("Go forward to World") && words.contains("Shift+F10")
            ),
            "the focused arrow names its destination and its keyboard menu"
        );
        shell.press("shift-f10");
        assert!(menu_open(&mut shell), "Shift+F10 opens Forward");
        shell.press("end enter");
        assert_eq!(
            shell.selected_world_note(),
            Some(town),
            "End and Enter choose the last visit"
        );
        shell.click("id:nav-back");
        assert_eq!(shell.selected_world_note(), Some(pilot), "Back opens Esen");
        assert_eq!(buttons(&mut shell), start, "the history buttons stay put");
        capture(&mut shell, "09-back");
        shell.click("id:nav-forward");
        assert_eq!(
            shell.selected_world_note(),
            Some(town),
            "Forward reopens Bellhaven"
        );
        capture(&mut shell, "10-forward");
        shell.press("alt-left");
        assert_eq!(shell.selected_world_note(), Some(pilot));
        shell.click_starting("Ira · ");
        shell.click("id:nav-forward");
        assert_eq!(
            shell.selected_world_note(),
            Some(keeper),
            "a new visit clears Forward"
        );
        capture(&mut shell, "11-new-path");
        shell.right_click("id:nav-forward");
        assert!(!menu_open(&mut shell), "no menu on a disabled arrow");
        // Beacon Hall, Esen, Ira, Esen, Bellhaven. Both visits to Esen are choices.
        show(&mut shell, pilot);
        show(&mut shell, town);
        shell.right_click("id:nav-back");
        shell.press("down down enter");
        assert_eq!(shell.selected_world_note(), Some(pilot));
        shell.click("id:nav-forward");
        assert_eq!(
            shell.selected_world_note(),
            Some(keeper),
            "the older Esen leads to Ira"
        );
        shell.click_through(&["id:nav-back", "id:nav-back"]);
        assert_eq!(shell.selected_world_note(), Some(hall));
        let check_tree_count = |shell: &mut Shell| {
            let groups = shell.update_app(|app| {
                let index = app.lookup.index().unwrap();
                app.world_page.list_groups(&index)
            });
            let tree = groups.iter().find(|group| group.title == "Places").unwrap();
            assert_eq!(
                tree.count, 4,
                "the branch counts people and places even when folded"
            );
            shell.expect_no_target("Places 4", "the sole tree does not repeat the tab");
        };
        check_tree_count(&mut shell);
        shell.click("Collapse Bellhaven");
        assert!(!row_shown(&mut shell, "Esen"), "the branch folds");
        check_tree_count(&mut shell);
        shell.click("Expand Bellhaven");
        assert!(row_shown(&mut shell, "Esen"), "the branch opens again");
        shell.click("Types");
        assert!(row_shown(&mut shell, "Ira"), "the custom type has a row");
        shell.click("Places");
        show(&mut shell, town);
        shell.click("Directory");
        shell.click("Only here");
        assert!(row_shown(&mut shell, "Ira") && !row_shown(&mut shell, "Esen"));
        show(&mut shell, pilot);
        shell.expect_bounds("Show in list", "the apprentice is in a nested place");
        capture(&mut shell, "06-outside-place");
        shell.click_through(&["More actions for Esen", "Copy link"]);
        assert_eq!(shell.clipboard_text().as_deref(), Some("[[Esen]]"));
        assert!(
            shell.shows_text("Copied"),
            "the title confirms a hidden row’s link"
        );
        assert!(
            !row_shown(&mut shell, "Esen"),
            "copying preserves Only here"
        );
        shell.click("Show in list");
        assert!(row_shown(&mut shell, "Esen"));
        shell.click("id:nav-back");
        assert_eq!(shell.selected_world_note(), Some(pilot));
        assert!(!row_shown(&mut shell, "Esen"), "Back restores Only here");
        shell.click("Include nested locations");
        assert!(row_shown(&mut shell, "Esen"));
        if width == 1200 {
            assert!(
                !shell.read(|root| root.pages.world.separate_connections),
                "Directory keeps room for the note"
            );
        }
        capture(&mut shell, "02-directory");
        shell.click("Show all places");
        show(&mut shell, hall);
        shell.type_in("Search the world", "nightjar");
        shell.settle();
        assert!(
            crate::gui::kit::probe::names()
                .iter()
                .any(|name| name.contains("Alias · Nightjar")),
            "the alias explains the match"
        );
        shell.replace_in("Search the world", "pilots/");
        shell.settle();
        assert!(
            crate::gui::kit::probe::names()
                .iter()
                .any(|name| name.contains("File · Pilots/Ira.md")),
            "the path explains the match"
        );
        shell.click("Clear world search");
        shell.click("Outline");
        shell.click_through(&["New ▾", "NPC…"]);
        shell.type_text("Esen");
        assert!(shell.has_text(|text| text.contains("Esen.md already exists")));
        shell.expect_unclipped("Open existing note");
        shell.press("enter");
        assert!(shell.read_app(|app| app.world_page.error_words().is_some()));
        shell.replace_in("Name", "Esen Two");
        assert!(shell.read_app(|app| app.world_page.error_words().is_none()));
        assert!(!shell.has_text(|text| text.contains("Esen.md already exists")));
        shell.replace_in("Name", "Esen");
        shell.click_starting("Ira · ");
        assert!(shell.read_app(|app| app.world_page.row_selected(keeper)));
        shell.click_through(&["New ▾", "NPC…"]);
        shell.read_app(|app| {
            assert_eq!(app.world_page.new_fields(), ("Esen", ""));
            assert_eq!(app.world_page.proposed_place(), Some("Beacon Hall"));
            assert!(app.world_page.error_words().is_none());
        });
        shell.click("Discard new note");
        show(&mut shell, hall);
        shell.click_through(&["New ▾", "Generate NPC"]);
        assert_eq!(
            shell
                .read_app(|app| app.world_page.proposed_place().map(str::to_owned))
                .as_deref(),
            Some("Beacon Hall")
        );
        shell.click("Clear place");
        shell.click("Place for new note");
        shell.type_text("Esen");
        shell.settle();
        assert!(
            shell.shows_text(&crate::design::no_matches("choices")),
            "an exact NPC name cannot become a parent"
        );
        shell.replace_in("Find a location", "Bellhaven");
        shell.press("enter");
        assert!(shell.read_app(|app| app.world_page.proposed_place() == Some("Bellhaven")));
        shell.click("Clear place");
        show(&mut shell, keeper);
        shell.click("Show");
        assert!(
            shell.read_app(|app| app.world_page.proposed_place().is_none()),
            "a held card keeps the cleared place"
        );
        show(&mut shell, pilot);
        let complete = "Complete Ira promised Esen a chart.";
        shell.expect_bounds(complete, "the carried task on the recipient");
        shell.update_app(|app| {
            assert_eq!(app.sessions.gv_selected_note().unwrap().number, 4);
            let (_, body) = crate::sessions::split_note(&carried).unwrap();
            let body = body.replace(
                task,
                &format!("{task}\n- [ ] Ask [[Ira]] %% [[Esen]] knows %%"),
            );
            app.sessions
                .gv_note_set(&format!("{body}\nA gull stole the key.\n"));
        });
        shell.settle();
        shell.update_app(|app| {
            let threads = app
                .sessions
                .open_threads(&app.lookup.index().unwrap())
                .unwrap();
            assert_eq!(threads.on(pilot).len(), 1, "a hidden link adds no thread");
            assert_eq!(
                threads.on(keeper)[1].words,
                "Ask Ira",
                "only visible words are offered"
            );
        });
        assert_eq!(
            std::fs::read_to_string(&fourth).unwrap(),
            carried,
            "the fourth session still has unsaved text"
        );
        capture(&mut shell, "03-thread");
        shell.click(complete);
        shell.settle();
        let saved = std::fs::read_to_string(&fourth).unwrap();
        assert!(
            saved.contains("A gull stole the key.") && saved.contains(&format!("- [x] {task}")),
            "completion keeps the live draft: {saved}"
        );
        shell.reload_index(None);
        for id in [keeper, pilot] {
            show(&mut shell, id);
            shell.expect_no_target(complete, "the old promise stays behind");
        }
        assert_eq!(
            std::fs::read(&third).unwrap(),
            original,
            "Session 3 stays unchanged"
        );
        shell.click_starting("Undo tick thread");
        shell.settle();
        assert_eq!(
            std::fs::read_to_string(&fourth).unwrap(),
            saved.replace("- [x]", "- [ ]"),
            "Undo keeps unrelated typing"
        );
        shell.click(complete);
        shell.settle();
        shell.click("Add to Log");
        shell.insert_text("[[Ira]] heard from [[Esen]] that the lantern is gone.");
        shell.press("enter");
        shell.reload_index(None);
        show(&mut shell, keeper);
        shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            let source = &index.items[index.position(pilot).unwrap()];
            assert!(
                !crate::world::related::recent_play(source, &index)
                    .iter()
                    .any(|line| line.words.contains("lantern is gone")),
                "the own Log already shows it"
            );
        });
        assert!(
            shell.read_app(|app| {
                let index = app.lookup.index().unwrap();
                crate::world::related::recent_play(
                    &index.items[index.position(keeper).unwrap()],
                    &index,
                )
                .iter()
                .any(|line| {
                    line.name == "Esen"
                        && line.words.contains("Session 4")
                        && line.words.contains("lantern")
                })
            }),
            "the listener sees the sourced account"
        );
        capture(&mut shell, "04-recent");
        shell.click("id:world-play-0");
        assert_eq!(
            shell.read_app(|app| app.world_page.selected()),
            Some(pilot),
            "a Log line opens its source"
        );
        shell.click("id:nav-back");
        assert_eq!(
            shell.read_app(|app| app.world_page.selected()),
            Some(keeper),
            "Back returns to the listener"
        );
        shell.press("alt-right");
        shell.settle();
        assert_eq!(
            shell.read_app(|app| app.world_page.selected()),
            Some(pilot),
            "the window can go forward after clicking Back"
        );
        shell.press("alt-left");
        shell.settle();
        assert_eq!(
            shell.read_app(|app| app.world_page.selected()),
            Some(keeper)
        );
        shell.click("Add thread…");
        shell.replace_in("Thread", "[[Ira]] will take [[Esen]] to the beacon.");
        if width == 1200 {
            shell.click("Save thread");
        } else {
            shell.press("ctrl-s");
        }
        let added = "Complete Ira will take Esen to the beacon.";
        show(&mut shell, pilot);
        shell.expect_bounds(added, "a new thread appears on both entries");
        shell.click_through(&["More actions for Esen", "Open in Lookup"]);
        shell.scroll_into_view("id:lookup-world-thread-source");
        shell.expect_text(Query::under(
            "lookup-panel",
            "Ira will take Esen to the beacon.",
        ));
        capture(&mut shell, "thread-in-lookup");
        for lookup in [true, false] {
            shell.update_and_notify(|root| root.app.sessions.open(prep));
            shell.click(if lookup {
                "id:lookup-world-thread-source"
            } else {
                "id:world-thread-source"
            });
            capture(
                &mut shell,
                if lookup {
                    "preview-lookup"
                } else {
                    "preview-world"
                },
            );
            shell.click("Open this session");
            shell.settle();
            assert_eq!(
                shell.selected_session(),
                Some(session),
                "open the played session from the thread"
            );
            let (words, caret) = shell.update(|root, _, cx| {
                let editor = crate::gui::pages::sessions::note::visible_editor(root).unwrap();
                (
                    root.app.sessions.gv_note_snapshot().unwrap().words.clone(),
                    editor.caret(cx),
                )
            });
            assert!(
                crate::sessions::THREAD_HEADINGS
                    .iter()
                    .any(|heading| words[caret..].starts_with(heading)),
                "open the editable thread heading at {caret} in {words}"
            );
            shell.press("alt-left");
            shell.settle();
            if shell.read_app(|app| app.lookup.open) {
                shell.press("escape");
            }
            show(&mut shell, pilot);
        }
        shell.click_starting("Undo add thread");
        shell.settle();
        shell.expect_no_target(added, "the addition was undone");
        assert_eq!(std::fs::read_to_string(&fourth).unwrap(), saved);
        assert_eq!(std::fs::read(&third).unwrap(), original);
        show(&mut shell, hall);
        let answer = "Answer Who owns the light?";
        shell.expect_no_target(answer, "the note does not repeat tasks in Connections");
        shell.scroll_into_view("Answer questions (1)");
        shell.click("Answer questions (1)");
        let row = format!("world-question-{hall}-0");
        shell.scroll_into_view(Query::under(row.clone(), answer));
        let tick =
            shell.expect_unclipped(Query::under(row.clone(), "Resolve: Who owns the light?"));
        let bounds = shell.expect_text(Query::under(row.clone(), "Who owns the light?"));
        assert!(
            bounds.left() >= tick.right()
                && bounds.top() < tick.bottom()
                && bounds.bottom() > tick.top(),
            "the expanded note controls name even a single question"
        );
        shell.click(Query::under(row, answer));
        shell.expect_unclipped("Back to note");
        shell.insert_text("The pilots do.");
        capture(&mut shell, "05-answer");
        shell.click("Open task: Who owns the light?");
        shell.settle();
        assert!(
            std::fs::read_to_string(shell.campaign().path.join("Places/Beacon Hall.md"))
                .unwrap()
                .ends_with("- [ ] Who owns the light?\n"),
            "checkbox keeps the decision open"
        );
        shell.expect_bounds(
            "Text",
            "the source remains in the reader during the decision",
        );
        shell.press("ctrl-s");
        shell.settle();
        assert_eq!(
            shell.selected_world_note(),
            Some(hall),
            "Answer returns to its source"
        );
        let hall_file = shell.campaign().path.join("Places/Beacon Hall.md");
        assert!(
            std::fs::read_to_string(&hall_file)
                .unwrap()
                .contains("- [x] Who owns the light? The pilots do."),
            "the answer stays on its own task"
        );
        shell.reload_index(None);
        shell.click_starting("Undo answer");
        assert!(
            std::fs::read_to_string(&hall_file)
                .unwrap()
                .ends_with("- [ ] Who owns the light?\n"),
            "Undo restores the original question"
        );
        // Keep the second page of Lookup open through a save, a one-word edit and its reversal.
        // At the narrowest width the session lives outside the campaign folder.
        let sailor = |shell: &mut Shell, at, fields| {
            flat_entry(
                shell,
                &format!("Crew/Sailor {at}.md"),
                &format!("Sailor {at}"),
                fields,
                "Keeps watch.\n",
            )
        };
        // Larger windows fit more than 24 rows on a page.
        for at in 1..=42 {
            sailor(
                &mut shell,
                at,
                "splat_type: npc\nsplat_part_of: ['[[Ira]]']",
            );
        }
        shell.reload_index(Some(keeper));
        // The sailors belong to Ira's crew but have no place. They form a second group.
        // Reload keeps the first visible note in place. Scroll up to the new heading.
        let list = shell.scroll_into_view(Query::from("No place 42").role(gpui::Role::Button));
        shell.scroll(
            list,
            gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(height as f32))),
            gpui::Modifiers::default(),
        );
        shell.expect_bounds(
            Query::from("Places 4").role(gpui::Role::Button),
            "the tree has its own count beside other groups",
        );
        shell.update_app(|app| app.lookup.open_id(keeper));
        shell.click("id:lookup-world-Members-next");
        let (_, body) = crate::sessions::split_note(&saved).unwrap();
        for when in ["dusk", "dawn", "dusk"] {
            let note = body.replace(
                "A gull stole the key.",
                &format!("[[Ira]] sailed at {when}."),
            );
            shell.update_app(|app| {
                app.sessions.gv_note_set(&note);
                app.sessions.gv_save_note();
            });
            shell.settle();
            assert!(std::fs::read_to_string(&fourth).unwrap().contains(&note));
            assert_eq!(shell.lookup_entry_name().as_deref(), Some("Ira"));
            // Previous is present on every page. Only the second shows member 42.
            let last_member = shell.read_app(|app| app.lookup.index().unwrap().members(keeper)[41]);
            shell.expect_bounds(
                &format!("id:lookup-world-member-{last_member}"),
                "Lookup kept page two",
            );
            shell.read_app(|app| {
                let index = app.lookup.index().unwrap();
                let ira = &index.items[index.position(keeper).unwrap()];
                let recent = crate::world::related::recent_play(ira, &index);
                assert!(
                    recent
                        .iter()
                        .any(|line| line.words.contains(&format!("sailed at {when}"))),
                    "Recent play follows saved words without a window focus change"
                );
            });
        }
        // Leave one full page or less, including on the shortest window.
        for at in 25..=42 {
            sailor(&mut shell, at, "splat_type: npc");
        }
        shell.reload_index(Some(keeper));
        shell.expect_no_target(
            "id:lookup-world-Members-next",
            "only one member page remains",
        );
        let first_member = shell.read_app(|app| app.lookup.index().unwrap().members(keeper)[0]);
        shell.expect_bounds(
            &format!("id:lookup-world-member-{first_member}"),
            "the last remaining page is visible",
        );
        shell.update_app(|app| {
            app.lookup.close();
            app.sessions.gv_note_set(body);
            app.sessions.gv_save_note();
        });
        // Two visits to Esen with different searches. Jump from another page to the older one.
        show(&mut shell, pilot);
        shell.replace_in("Search the world", "es");
        show(&mut shell, hall);
        show(&mut shell, pilot);
        shell.replace_in("Search the world", "esen");
        assert!(shell.read_app(|app| app.world_page.search() == "esen"));
        shell.click("Timeline");
        shell.right_click("id:nav-back");
        shell.press("down down enter");
        assert_eq!(shell.page(), Page::World);
        assert_eq!(shell.selected_world_note(), Some(pilot));
        assert_eq!(
            shell.read_app(|app| app.world_page.search().to_owned()),
            "es",
            "the older World visit restores its own search"
        );
        shell.click("Clear world search");
        // A new draft and a concurrent external change both stay intact on refusal.
        show(&mut shell, pilot);
        let outside = format!("{saved}\nA bell rang.\n");
        shell.update_app(|app| {
            let (_, body) = crate::sessions::split_note(&saved).unwrap();
            app.sessions
                .gv_note_set(&format!("{body}\nA lamp went out.\n"));
        });
        std::fs::write(&fourth, &outside).unwrap();
        shell.click("Add thread…");
        shell.replace_in("Thread", "[[Esen]] must check the bell.");
        shell.click("Save thread");
        assert_eq!(std::fs::read_to_string(&fourth).unwrap(), outside);
        shell.expect_bounds("Thread", "the refused words stay editable");
        assert_eq!(std::fs::read(&third).unwrap(), original);
        if width == 1200 {
            let mut board = crate::canvas::Board::create(&shell.campaign().path, "Hall").unwrap();
            board
                .add("Places/Beacon Hall.md", Some(hall), 20, 40, 300, 300)
                .unwrap();
            shell.click_starting("Questions ·");
            shell.click("Answer Who owns the light?");
            shell.insert_text("The pilots do.");
            shell.click("All questions");
            shell.update_and_notify(|root| root.app.lookup.open_id(hall));
            shell.click(Query::under(
                "lookup-panel",
                "Open task: Who owns the light?",
            ));
            shell.settle();
            shell.press("ctrl-a ctrl-c");
            assert_eq!(
                shell.clipboard_text().as_deref(),
                Some("The pilots do."),
                "the Lookup task resumes the typed answer"
            );
            assert!(
                std::fs::read_to_string(&hall_file)
                    .unwrap()
                    .ends_with("- [ ] Who owns the light?\n"),
                "the Lookup press leaves the question open"
            );
            shell.click("All questions");
            shell.update(|_, _, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(String::new()))
            });
            shell.click_through(&[
                "Canvases",
                "Reload canvases",
                "Edit Beacon Hall",
                "Open task: Who owns the light?",
            ]);
            shell.settle();
            shell.press("ctrl-a ctrl-c");
            assert_eq!(
                shell.clipboard_text().as_deref(),
                Some("The pilots do."),
                "the Canvas task resumes the typed answer"
            );
            assert!(
                std::fs::read_to_string(&hall_file)
                    .unwrap()
                    .ends_with("- [ ] Who owns the light?\n"),
                "the Canvas press leaves the question open"
            );
        }
    }
}

#[test]
fn storylines_keep_private_reminders_after_the_party_moves_on() {
    for (width, height) in [(960, 1080), (1200, 800), (1920, 1080)] {
        let mut shell = Shell::sized("storylines", Seed::Campaign, width as f32, height as f32);
        let place = flat_entry(
            &mut shell,
            "Places/Court.md",
            "Court",
            "splat_type: location",
            "A busy court.\n",
        );
        for path in ["East/Twin.md", "West/Twin.md"] {
            flat_entry(&mut shell, path, "Twin", "splat_type: location", "");
        }
        let file = "Storylines/The seal.md";
        let story = flat_entry(
            &mut shell,
            file,
            "The seal",
            "splat_type: storyline\nsplat_status: pursuing",
            "The party has a writ.\n\n## Party plan\n\nFind the clerk at [[Court]].\n\n## Reminders\n\n- [[Court]]: A clerk might warn the judge.\n- [[North Gate]]: Wait here.\n- [[Twin]]: Send a letter.\n\n## Log\n",
        );
        let path = shell.campaign().path.join(file);
        shell.show_page(Page::World);
        shell.reload_index(Some(story));
        shell.click("Storylines");
        shell.settle();
        assert_eq!(
            shell.read_app(|a| a.world_page.selected()),
            Some(story),
            "the journal opens its first story"
        );
        shell.capture(&format!("storylines__01-journal__{width}x{height}"));
        shell.click("Log outcome…");
        for (cue, warning) in [
            ("North Gate · Wait here.", "No note matches [[North Gate]]"),
            ("Twin · Send a letter.", "Several notes match [[Twin]]"),
        ] {
            shell.expect_unclipped(cue);
            assert!(
                !shell.shows_text(&format!("Log outcome for The seal · {cue}")),
                "the story name appears once above the choices"
            );
            assert!(shell.has_text(|text| text.contains(warning)), "{warning}");
        }
        shell.capture(&format!("storylines__01-outcomes__{width}x{height}"));
        shell.press("escape");
        shell.click("Change Party status");
        shell.capture(&format!("storylines__02-status__{width}x{height}"));
        shell.click("Set aside");
        shell.wait_until("status changed", |root| {
            root.app.lookup.index().is_some_and(|i| {
                crate::world::status(&i.items[i.position(story).unwrap()].entry) == "set aside"
            })
        });
        let before = std::fs::read_to_string(&path).unwrap();
        shell.click("New ▾");
        shell.capture(&format!("storylines__05-menu__{width}x{height}"));
        shell.click("Storyline…");
        shell.type_text("The debt");
        shell.settle();
        assert!(
            shell.has_text(|words| words.contains("Storylines/The debt.md")),
            "the form names the destination file"
        );
        shell.click("Create storyline");
        shell.wait_until("the new lead opens", |root| {
            let Some(id) = root.app.world_page.selected() else {
                return false;
            };
            root.app.lookup.index().is_some_and(|index| {
                index.position(id).is_some_and(|at| {
                    let note = &index.items[at];
                    note.entry.name == "The debt"
                        && crate::world::stories::is_story(note)
                        && crate::world::status(&note.entry) == "lead"
                        && note.entry.body.contains("## Reminders")
                })
            })
        });
        assert!(
            shell.shows_text(crate::world::stories::SECTION_HELP),
            "empty story sections explain what to write"
        );
        shell.capture(&format!("storylines__06-new-lead__{width}x{height}"));
        let previous = shell.selected_world_note();
        shell.click("Reminders");
        shell.settle();
        assert_eq!(
            shell.selected_world_note(),
            previous,
            "Switching lists keeps the open note"
        );
        shell.click(&format!("id:world-note-{}", place.as_u128() as u64));
        shell.settle();
        assert_eq!(
            shell.read_app(|a| a.world_page.selected()),
            Some(place),
            "setting aside does not suppress the cue"
        );
        let check_connections = |shell: &mut Shell| {
            shell.read_app(|app| {
                let index = app.lookup.index().unwrap();
                let facts = crate::world::related::related_facts(
                    &index.items[index.position(place).unwrap()],
                    &index,
                );
                let lines: Vec<_> = facts
                    .from
                    .iter()
                    .flat_map(|group| &group.pages)
                    .filter(|page| page.0 == index.position(story).unwrap())
                    .flat_map(|page| page.2.iter().map(|line| line.text.as_str()))
                    .collect();
                assert_eq!(
                    lines,
                    ["Find the clerk at Court."],
                    "only the prompt is omitted"
                );
            });
        };
        check_connections(&mut shell);
        shell.capture(&format!("storylines__03-place__{width}x{height}"));
        let outcome = "Log outcome for The seal · Court · A clerk might warn the judge.";
        shell.click(outcome);
        shell.insert_text("The judge left.");
        shell.capture(&format!("storylines__04-record__{width}x{height}"));
        shell.press("escape");
        shell.expect_unclipped("Discard Log line");
        shell.click("Discard Log line");
        let undo = undo_words(crate::design::outcome::Verb::Discard, "Log line");
        shell.expect_unclipped(&undo);
        shell.capture(&format!("storylines__05-discard__{width}x{height}"));
        shell.click(&undo);
        shell.click("Log line for The seal");
        shell.press("enter");
        shell.settle();
        let after = std::fs::read_to_string(&path).unwrap();
        assert!(
            after.contains("The judge left. · [[Court]]") && !after.contains("might warn"),
            "recorded outcome replaces the cue: {after}"
        );
        shell.wait_until("the reminder leaves the place", |root| {
            root.app
                .lookup
                .index()
                .is_some_and(|i| i.stories.at(i.position(place).unwrap()).next().is_none())
        });
        assert_eq!(
            shell.selected_world_note(),
            Some(place),
            "Log returns to the triggering place"
        );
        assert!(shell.has_text(|text| text.contains("cleared the reminder")));
        shell.click("Undo log and clear");
        shell.settle();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        shell.wait_until("Undo restored the cue", |root| {
            root.app
                .lookup
                .index()
                .is_some_and(|i| i.stories.at(i.position(place).unwrap()).next().is_some())
        });
        check_connections(&mut shell);
        shell.click(outcome);
        shell.insert_text("An old answer.");
        shell.update_and_notify(|root| root.app.world_page.press_note(place));
        shell.settle();
        shell.click(outcome);
        shell.settle();
        assert!(!shell.has_text(|text| text.contains("Finish or discard the open Log line")));
        shell.expect_no_target("Log outcome…", "one composer for the selected reminder");
        shell.press("end");
        shell.insert_text(" Still mine.");
        shell.click("Log and clear");
        shell.settle();
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("An old answer. Still mine.")
        );
        shell.click("Undo log and clear");
        shell.wait_until("the cue returns after Undo", |root| {
            root.app
                .lookup
                .index()
                .is_some_and(|i| i.stories.at(i.position(place).unwrap()).next().is_some())
        });
        shell.click(outcome);
        shell.insert_text("A stale answer.");
        let moved = before.replace("## Reminders", "Another voice.\n\n## Reminders");
        std::fs::write(&path, &moved).unwrap();
        shell.press("enter");
        shell.settle();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            moved,
            "a move needs confirmation"
        );
        shell.capture(&format!("world-stories__confirm-moved__{width}x{height}"));
        shell.click("Log and clear moved reminder");
        shell.settle();
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("A stale answer. · [[Court]]"),
            "the confirmed cue was logged"
        );
        shell.click("Undo log and clear");
        shell.settle();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            moved,
            "Undo keeps the outside words"
        );
        shell.reload_index(Some(place));
        shell.click(outcome);
        shell.insert_text("A stale answer.");
        let cue = before
            .lines()
            .find(|line| line.contains("might warn"))
            .unwrap();
        let twice = moved.replace(cue, &format!("{cue}\n{cue}"));
        std::fs::write(&path, &twice).unwrap();
        shell.press("enter");
        shell.settle();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            twice,
            "repeated cues stay intact"
        );
        let outside = before.replace("might warn", "did warn");
        std::fs::write(&path, &outside).unwrap();
        shell.press("enter");
        shell.settle();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            outside,
            "a changed reminder stays intact"
        );
    }
}

/// F2 and Delete use the same owner and handlers as the row menu. The modal
/// stays at a field's measure while a taller window shows more of the list.
#[test]
fn world_file_commands() {
    use crate::design::outcome::Verb;
    let row = |id: Uuid| format!("id:world-note-{}", id.as_u128() as u64);
    let views = crate::gui::harness::layout(
        "world-files",
        Seed::Campaign,
        |shell| {
            let id = entry(shell, "NPCs/Aryn.md", "Aryn", "npc", "");
            for n in 1..=55 {
                let name = format!("Guard {n:02}");
                entry(shell, &format!("NPCs/{name}.md"), &name, "npc", "");
            }
            shell.show_page(Page::World);
            shell.reload_index(Some(id));
            shell.click(&row(id));
            shell.press("f2");
            shell.replace_in("New name", "Arin");
        },
        |shell| {
            let size = shell.size();
            let label = format!("{}x{}", f32::from(size.width), f32::from(size.height));
            let id = note_id(shell, "Aryn");
            let visible = shell.whole_rows("world-note-");
            let name = shell.expect_unclipped("New name");
            let discard = shell.expect_unclipped("Discard draft");
            let keep = shell.expect_unclipped("Keep draft");
            let alias = shell.expect_unclipped("Rename and keep alias");
            let rename = shell.expect_unclipped("Rename");
            assert!(discard.right() < alias.left() && alias.right() < rename.left());
            assert!(
                name.bottom() < keep.top()
                    && keep.right() < discard.left()
                    && discard.right() < rename.left()
            );
            assert!(shell.has_text(|words| words.contains("NPCs/Arin.md")));
            shell.press("escape");
            let focused = shell.expect_unclipped("Keyboard row");
            assert!(
                focused.contains(&shell.expect_unclipped(&row(id)).center()),
                "Rename returns the focus ring to its own row"
            );
            shell.press("f2");
            shell.expect_unclipped("New name");
            shell.press("escape");
            let root = shell.campaign().path;
            let path = root.join("NPCs/Aryn.md");
            let before = std::fs::read(&path).unwrap();
            let note_row = shell.expect_unclipped(&row(id));
            assert!(
                crate::gui::kit::probe::find_all("Unsaved")
                    .iter()
                    .any(|mark| note_row.contains(&mark.center()))
            );
            shell.click("More actions for Aryn");
            shell.expect_unclipped("Rename…");
            shell.expect_unclipped("Delete note");
            shell.expect_unclipped("Open in Lookup");
            shell.capture(&format!("world-files__title-menu__{label}"));
            shell.click("Copy link");
            assert_eq!(shell.clipboard_text().as_deref(), Some("[[Aryn]]"));
            shell.right_click(&row(id));
            shell.expect_unclipped("Rename…");
            shell.expect_unclipped("Delete note");
            shell.capture(&format!("world-files__menu__{label}"));
            shell.click("Rename…");
            assert!(shell.read_app(|app| app.world_page.files.form().unwrap().words == "Arin"));
            let keep_alias = label == "1200x800";
            shell.click(if keep_alias {
                "Rename and keep alias"
            } else {
                "Rename"
            });
            let new = root.join("NPCs/Arin.md");
            assert!(!path.exists() && new.exists());
            assert_eq!(note_id(shell, "Arin"), id);
            assert_eq!(
                shell.read_app(|app| {
                    let index = app.lookup.index().unwrap();
                    crate::world::aliases(&index.items[index.position(id).unwrap()].entry)
                        .contains(&"Aryn")
                }),
                keep_alias
            );
            let undo = undo_words(Verb::Rename, "Arin");
            shell.expect_unclipped(&undo);
            assert!(
                !shell.shows_text("Copied"),
                "a rename retires the old link receipt"
            );
            shell.capture(&format!("world-files__renamed__{label}"));
            shell.click(&undo);
            assert_eq!(
                shell.clipboard_text().as_deref(),
                Some("[[Aryn]]"),
                "Undo leaves the clipboard alone"
            );
            assert!(
                !shell.shows_text("Copied"),
                "Undo does not revive old feedback"
            );
            assert_eq!(std::fs::read(&path).unwrap(), before);
            assert!(!new.exists());
            assert_eq!(note_id(shell, "Aryn"), id);
            shell.click(&row(id));
            shell.press("delete");
            assert!(!path.exists(), "Delete acts on the focused row");
            let undo = undo_words(Verb::Delete, "Aryn");
            shell.expect_unclipped(&undo);
            shell.capture(&format!("world-files__deleted__{label}"));
            let next = note_id(shell, "Guard 01");
            assert_eq!(shell.selected_world_note(), Some(next));
            let first = shell.expect_unclipped(&row(next));
            let more = shell.expect_unclipped(&format!("id:world-list-menu:{next}-actions"));
            let ring = shell.expect_unclipped("Keyboard row");
            assert_eq!(
                ring,
                first.union(&more).inset(crate::gui::theme::FOCUS_WIDTH),
                "Delete follows the adjacent note"
            );
            if label == "1200x800" {
                let other = note_id(shell, "Guard 01");
                shell.click(&row(other));
                shell.press("delete");
                shell.expect_unclipped(&undo_words(Verb::Delete, "Guard 01"));
                shell.click("Older");
                shell.expect_unclipped("Newer");
            }
            shell.click(&undo);
            assert_eq!(std::fs::read(&path).unwrap(), before);
            assert_eq!(shell.selected_world_note(), Some(id));
            if label == "1200x800" {
                assert!(!root.join("NPCs/Guard 01.md").exists());
                shell.expect_unclipped(&undo_words(Verb::Delete, "Guard 01"));
                shell.click_through(&["New ▾", "Note…"]);
                shell.type_text("Ash");
                shell.click("Create note");
                shell.reload_index(None);
                let ash = note_id(shell, "Ash");
                let path = root.join("Notes/Ash.md");
                shell.click(&row(ash));
                shell.press("f2");
                shell.replace_in("New name", "Elm");
                shell.click("Keep draft");
                shell.click(&undo_words(Verb::Create, "Ash"));
                assert!(path.is_file());
                assert!(shell.has_text(|words| words.contains("unsaved name")));
                shell.click(&row(ash));
                shell.press("f2");
                assert!(shell.read_app(|app| app.world_page.files.form().unwrap().words == "Elm"));
                shell.click("Rename");
                let elm = note_id(shell, "Elm");
                assert_ne!(elm, ash);
                shell.click(&row(elm));
                shell.press("f2");
                shell.replace_in("New name", "Copper");
                shell.click("Keep draft");
                let undo = undo_words(Verb::Rename, "Elm");
                shell.click(&undo);
                assert!(!path.exists() && root.join("Notes/Elm.md").is_file());
                shell.click(&row(elm));
                shell.press("f2");
                assert!(
                    shell.read_app(|app| app.world_page.files.form().unwrap().words == "Copper")
                );
                shell.click("Discard draft");
                shell.click(&undo_words(Verb::Discard, "name for “Elm”"));
                assert!(
                    shell.read_app(|app| app.world_page.files.form().unwrap().words == "Copper")
                );
                shell.click("Discard draft");
                shell.click("2 older results");
                shell.click(&undo);
                assert!(path.is_file() && !root.join("Notes/Elm.md").exists());
                assert_eq!(shell.selected_world_note(), Some(ash));
                shell.click("Storylines");
                assert!(shell.shows_text("No storylines yet."));
                shell.click("Outline");
                for file in ["North.md", "South.md"] {
                    std::fs::write(root.join(file), "[[Ash]] and [[Ash#Door]].").unwrap();
                }
                shell.reload_index(Some(ash));
                shell.click_through(&["More actions for Ash", "Delete note"]);
                shell.expect_unclipped("Copy file list");
                shell.click("Copy file list");
                assert_eq!(
                    shell.clipboard_text().as_deref(),
                    Some("North.md\nSouth.md")
                );
                assert!(path.is_file());
                shell.click("Open North.md");
                assert_eq!(shell.selected_world_note(), Some(note_id(shell, "North")));
                shell.press("alt-left");
                assert_eq!(shell.selected_world_note(), Some(ash));
                for file in ["East.md", "West.md"] {
                    std::fs::write(root.join(file), "[[Ash]]").unwrap();
                }
                shell.reload_index(Some(ash));
                shell.click_through(&[
                    "More actions for Ash",
                    "Delete note",
                    "More files",
                    "Open West.md",
                ]);
                assert_eq!(shell.selected_world_note(), Some(note_id(shell, "West")));
                shell.press("alt-left");
                for file in ["East.md", "West.md", "North.md"] {
                    std::fs::write(root.join(file), "No link.").unwrap();
                }
                shell.reload_index(Some(ash));
                shell.click_through(&["More actions for Ash", "Delete note", "Open South.md"]);
                assert_eq!(shell.selected_world_note(), Some(note_id(shell, "South")));
            }
            visible
        },
    );
    assert!(
        views.minimum > 0
            && views.narrow > views.minimum
            && views.desktop > views.compact
            && views.tall > views.desktop
            && views.full_4k >= views.tall,
        "more complete rows fit: {views:?}"
    );
}

#[test]
fn last_world_note_recovery_layout() {
    let sizes = crate::gui::harness::layouts("last-world-note", Seed::Campaign, |shell| {
        let id = entry(shell, "Ira.md", "Ira", "npc", "");
        shell.show_page(Page::World);
        shell.reload_index(Some(id));
        shell.update_app(|app| app.world_page.press_note(id));
        shell.click("Text");
        shell.press("ctrl-end");
        shell.type_text(" Waiting for the ferry.");
        let campaign = shell.campaign();
        let expected =
            shell.read_app(|app| app.world_page.reader.texts().words_of(campaign.id, id));
        let path = campaign.path.join("Ira.md");
        std::fs::remove_file(&path).unwrap();
        shell.reload_index(None);
        shell.capture_layout("last-world-note");
        let copy = shell.expect_unclipped("Copy draft text");
        shell.click("Copy draft text");
        assert_eq!(
            shell.clipboard_text(),
            expected,
            "copy the last note exactly"
        );
        shell.click("Discard draft");
        shell.capture_layout("last-world-note-discard");
        shell.click(&undo_words(crate::design::outcome::Verb::Discard, "Ira"));
        assert!(
            shell.has_target("Copy draft text"),
            "Undo restores the waiting words"
        );
        assert!(!path.exists(), "recovery never recreates the missing file");
        copy.size
    });
    assert_eq!(
        sizes.minimum, sizes.full_4k,
        "the short footer fits the smallest window"
    );
}

#[test]
fn missing_field_notices_keep_their_own_names() {
    use crate::world::InlineField;
    let name = "missing-world-fields";
    let mut shell = world_over(name, Seed::Campaign, default_size());
    let id = entry(&mut shell, "Ira.md", "Ira", "npc", "");
    shell.reload_index(Some(id));
    shell.update_app(|app| app.world_page.press_note(id));
    shell.choose_menu("Add field", "Edit text fields");
    let campaign = shell.campaign();
    shell.update_and_notify(|root| {
        let reader = &mut root.app.world_page.reader;
        reader.set_field_text(campaign.id, InlineField::Occupation, "Harbour guard");
        reader.set_field_text(campaign.id, InlineField::Role, "Harbour captain");
        root.checkpoint();
    });
    std::fs::remove_file(campaign.path.join("Ira.md")).unwrap();
    let mut shell = shell.restart(name, crate::gui::harness::Exit::Crash);
    shell.show_page(Page::World);
    shell.reload_index(None);
    shell.update_and_notify(|root| root.checkpoint());
    for (at, field, words) in [
        (0, "Occupation", "Harbour guard"),
        (1, "Role in organization", "Harbour captain"),
    ] {
        assert!(
            shell.has_text(|text| text.contains(field) && text.contains(words)),
            "identify {field}"
        );
        shell.click(Query::child(
            "world-footer",
            format!("line-{at}"),
            "Copy field text",
        ));
        assert_eq!(
            shell.clipboard_text().as_deref(),
            Some(words),
            "copy {field}"
        );
    }
    shell.click(Query::child(
        "world-footer",
        "line-0",
        crate::design::outcome::DISMISS_NAME,
    ));
    shell.click(&undo_words(
        crate::design::outcome::Verb::Dismiss,
        "Ira’s Occupation",
    ));
    assert!(
        shell.has_text(|text| text.contains("Harbour guard")),
        "Undo restores the named notice"
    );
}

#[test]
fn unfinished_answers_return_from_the_rail() {
    let name = "answer-rail";
    let mut shell = world_over(name, Seed::Campaign, default_size());
    let id = flat_entry(
        &mut shell,
        "Ira.md",
        "Ira",
        "splat_type: npc",
        "- [ ] When?\n- [ ] Where?\n",
    );
    shell.reload_index(Some(id));
    shell.click_starting("Questions ·");
    for (question, words) in [("When?", "Yesterday"), ("Where?", "By the ford")] {
        shell.click(&format!("Answer {question}"));
        shell.insert_text(words);
        shell.press("escape");
    }
    shell.click("Library");
    // The same recovery file holds an unfinished journey on another page.
    let (timeline, journey) = shell.update(|root, _, _| {
        let book = &mut root.app.timeline;
        let id = book.add(crate::timeline::Kind::Travel, None);
        book.save();
        let event = book.events()[book.position(&id).unwrap()].clone();
        book.length.type_words(&event, "three ni");
        let path = book.path().unwrap().to_owned();
        root.checkpoint();
        (path, id)
    });
    let original = std::fs::read(&timeline).unwrap();
    std::fs::remove_file(&timeline).unwrap();
    let path = shell.campaign().path.join("Ira.md");
    let outside = std::fs::read_to_string(&path)
        .unwrap()
        .replace("- [ ] Where?", "");
    std::fs::write(&path, &outside).unwrap();
    let mut shell = shell.restart(name, crate::gui::harness::Exit::Crash);
    shell.expect_index();
    shell.click("Drafts saved locally");
    shell.click_starting("Review Timeline · How long");
    shell.click_through(&["Discard draft", "id:close-draft-review"]);
    let stale = shell.update(|root, _, _| {
        root.app
            .local_drafts(&root.pages, false)
            .into_iter()
            .find(|(label, _)| label == "Unfinished answers")
            .unwrap()
            .1
    });
    std::fs::write(&timeline, &original).unwrap();
    shell.choose_menu("id:active-campaign", crate::fixtures::QUIET_CAMPAIGN);
    shell.show_page(Page::Library);
    shell.update_and_notify(|root| crate::unsaved::resume(root, &stale));
    assert_eq!(
        shell.page(),
        Page::Library,
        "ignore another campaign’s answer link"
    );
    let mut shell = shell.reopen(name);
    shell.choose_menu("id:active-campaign", crate::fixtures::CAMPAIGN);
    shell.expect_index();
    assert!(
        !shell.read_app(|app| app.timeline.length.pending(&journey)),
        "only the missing length was discarded"
    );
    shell.click("Drafts saved locally");
    shell.press("enter");
    assert!(
        shell.has_target("Resume answer"),
        "Questions offers the missing answer"
    );
    assert!(
        shell.has_target("Previous · Unfinished answers"),
        "the other answer survives switching and restart"
    );
    shell.click("Resume answer");
    shell.press("ctrl-a ctrl-c");
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some("By the ford"),
        "resume the selected answer"
    );
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        outside,
        "resuming never submits an answer"
    );
}
