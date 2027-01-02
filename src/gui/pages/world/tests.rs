#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use crate::fixtures::Seed;
use crate::gui::harness::{self, Query, Shell};
use crate::gui::kit::{self, probe};
use crate::gui::theme::{NOTE_MEASURE, Type, TypeFace as _, XS};
use crate::history::Step;
use crate::lookup::panel_view::Showing;
use crate::{
    Page,
    world::{
        InlineField,
        page::{Layout, View},
    },
};
use gpui::{Bounds, Pixels, px, size};
use splat_campaign::file_batch::outside;
use std::path::Path;
use uuid::Uuid;

/// The open new form: its name, type and place.
fn form(app: &crate::Splat) -> Option<(&str, &str, Option<&str>)> {
    let form = app.world_page.new_form()?;
    let place = form.place.as_ref().map(|place| &*place.name);
    Some((&form.name, &form.note_type, place))
}

fn new_name(app: &crate::Splat) -> &str {
    form(app).map_or("", |form| form.0)
}

fn new_fields(app: &crate::Splat) -> (&str, &str) {
    form(app).map_or(("", ""), |form| (form.0, form.1))
}

fn proposed_place(app: &crate::Splat) -> Option<&str> {
    match app.world_page.card() {
        Some(card) if form(app).is_none() => {
            card.current().place.as_deref().map(|place| &*place.name)
        }
        _ => form(app)?.2,
    }
}

fn note_name(path: &str) -> &str {
    Path::new(path).file_stem().unwrap().to_str().unwrap()
}

#[track_caller]
fn read_note(path: impl AsRef<Path>) -> String {
    std::fs::read_to_string(path).unwrap()
}

#[track_caller]
fn expect_disk(path: &Path, expected: &str, why: &str) {
    assert_eq!(read_note(path), expected, "{why}");
}

impl Shell {
    /// A sync corrects or removes an unreadable template with the picker still open.
    #[track_caller]
    pub(crate) fn repair_template(&mut self, path: &Path, body: Option<&str>) {
        let name = path.file_name().unwrap().to_string_lossy();
        let fault = format!("{name} as text.");
        let warnings =
            |shell: &mut Shell| shell.visible_words().filter(|s| s.contains(&fault)).count();
        assert_eq!(warnings(self), 1, "one explanation for {name}");
        match body {
            Some(words) => outside::write(path, words).unwrap(),
            None => std::fs::remove_file(path).unwrap(),
        }
        self.advance_clock(std::time::Duration::from_secs(6));
        self.settle();
        assert_eq!(warnings(self), 0, "the picker follows the repair of {name}");
    }

    #[track_caller]
    fn expect_world_note(&mut self, id: Uuid, why: &str) {
        assert_eq!(self.selected_world_note(), Some(id), "{why}");
    }

    pub(crate) fn world_entry(&mut self, path: &str, kind: &str, fields: &str) -> Uuid {
        Self::write_world_entry(&self.campaign().path, path, kind, fields)
    }

    pub(crate) fn write_world_entry(dir: &Path, path: &str, kind: &str, fields: &str) -> Uuid {
        let name = note_name(path);
        let id = splat::character::stable_id(path);
        let path = dir.join(path);
        let text = splat::content::formats::fixture(
            "World.md",
            &format!(
                "splat_id: {id}\nsplat_kind: world\nsplat_name: {name}\nsplat_world:\n  type: {kind}\n{fields}"
            ),
            &format!("\n# {name}\n\nA note for tonight.\n"),
        )
        .unwrap();
        outside::create(path, text).unwrap();
        id
    }

    pub(crate) fn flat_note(&mut self, path: &str, fields: &str, body: &str) -> Uuid {
        flat_entry(self, path, note_name(path), fields, body)
    }

    fn show_note(&mut self, id: Uuid) {
        self.update_app(|app| app.world_page.press_note(id));
    }

    pub(crate) fn open_note(&mut self, id: Uuid) {
        self.reload_index(Some(id));
        self.show_note(id);
    }

    fn world_offset(&mut self, id: Uuid) -> gpui::Pixels {
        self.update(|root, _, _| root.pages.world.jump.scroll(id).offset().y)
    }
}

fn flat_entry(shell: &mut Shell, path: &str, name: &str, fields: &str, body: &str) -> Uuid {
    let id = splat::character::stable_id(path);
    let file = shell.campaign().path.join(path);
    outside::create(
        file,
        format!(
            "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: world\nsplat_name: {name}\n{fields}\n---\n\n# {name}\n\n{body}"
        ),
    )
    .unwrap();
    id
}

fn look_up(shell: &mut Shell, name: &str) {
    shell.click("Lookup");
    shell.insert_text(name);
    let query = shell.read_app(|app| (app.lookup.open, app.lookup.query().to_owned()));
    assert_eq!(
        shell.lookup_entry_name().as_deref(),
        Some(name),
        "Lookup shows {name}: {query:?} {:?}",
        probe::names()
    );
}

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

fn world(name: &str, window: gpui::Size<gpui::Pixels>) -> Shell {
    world_over(name, Seed::World, window)
}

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

/// F2 in the text of a note, a new name, Enter: the keyboard is in the text again. Ctrl+Z names the
/// rename, and the next press takes it back.
#[test]
fn ctrl_z_in_a_note_takes_the_act_before_its_first_edit() {
    let shell = &mut world("world-undo-from-note", default_size());
    let id = shell.world_entry("NPCs/Aryn.md", "npc", "");
    shell.open_note(id);
    let campaign = shell.campaign();
    let [old, new] = ["Aryn", "Arin"].map(|name| campaign.path.join(format!("NPCs/{name}.md")));
    let named = |shell: &mut Shell, name: &str, why: &str| {
        shell.settle();
        assert_eq!(
            (old.exists(), new.exists()),
            (name == "Aryn", name == "Arin"),
            "{why}"
        );
        let writes = shell.update(|root, window, cx| root.pages.world.jump.writing(window, cx));
        assert_eq!(
            writes,
            Some((campaign.id, id)),
            "{why}: the keyboard is in the text"
        );
    };
    shell.update(|root, window, cx| {
        let editor = root.pages.world.jump.editor(campaign.id, id);
        editor.focus(window, cx);
    });
    for key in ["ctrl-z", "ctrl-shift-z"] {
        shell.press(key);
        named(shell, "Aryn", "no act to take");
        assert!(
            shell.read(|root| root.undo.notice.is_none()),
            "{key} stays silent"
        );
    }
    let rename = |shell: &mut Shell| {
        shell.press("f2");
        shell.replace_in("New name", "Arin");
        shell.press("enter");
    };
    // The words before F2 are saved, and the rename is newer.
    shell.type_text("The bell rings. ");
    rename(shell);
    named(shell, "Arin", "F2");
    // Another file at the old path blocks Undo. The same note can retry after the repair.
    let outside = "# A different Aryn\n";
    std::fs::write(&old, outside).unwrap();
    shell.press("ctrl-z ctrl-z");
    shell.settle();
    assert!(shell.read_app(|app| app.world_page.files.acts.refused().is_some()));
    assert_eq!(read_note(&old), outside);
    std::fs::remove_file(&old).unwrap();
    named(shell, "Arin", "repair alone changes nothing");
    for (key, name) in [
        ("ctrl-z", "Aryn"),
        ("ctrl-shift-z", "Arin"),
        ("ctrl-z", "Aryn"),
    ] {
        let before = if name == "Aryn" { "Arin" } else { "Aryn" };
        shell.press(key);
        named(shell, before, &format!("{key}: the first press asks"));
        assert!(
            shell.has_text(|text| text.contains("Press again to")),
            "{key}: the question"
        );
        shell.press(key);
        named(shell, name, key);
        let saved = std::fs::read_to_string(if name == "Aryn" { &old } else { &new }).unwrap();
        assert!(saved.contains("The bell rings."), "{key}: {saved}");
    }
    // From the first edit on the note has the key, also with no edit left.
    rename(shell);
    shell.type_text("Waits at the gate. ");
    for press in 1..=4 {
        shell.press("ctrl-z");
        named(shell, "Arin", &format!("press {press} after an edit"));
        assert!(
            shell.read(|root| root.undo.notice.is_none()),
            "text keeps the key"
        );
    }
    let words = |shell: &mut Shell| {
        let texts = shell.read_app(|app| app.world_notes.clone());
        texts.snapshot(campaign.id, id).unwrap().words
    };
    assert!(
        !words(shell).contains("Waits at the gate."),
        "Undo of the words"
    );
    shell.press("ctrl-shift-z");
    assert!(
        words(shell).contains("Waits at the gate."),
        "Redo of the words"
    );
}

#[test]
fn a_world_filter_keeps_the_reader_when_a_note_leaves_the_list() {
    use crate::content::work::{EntryWork, entry_work_done};
    use crate::gui::kit::key_list::take_visits;
    use splat::content::creature_filter::{Facet, Filter};

    let work = [200, 2_000].map(|size| {
        let mut shell = world_over("world-filtered", Seed::Campaign, default_size());
        let path = |at| format!("NPCs/Keeper {at}.md");
        let id = |at| splat::character::stable_id(&path(at));
        let broken = "NPCs/Broken.md";
        outside::create(
            shell.campaign().path.join(broken),
            "---\nsplat_kind: [\n---\n",
        )
        .unwrap();
        for at in 0..size {
            shell.flat_note(
                &path(at),
                "splat_type: npc\nsplat_status: alive\ntags: [coast]",
                "On watch.",
            );
        }
        shell.open_note(id(0));
        shell.settle();
        let mut alive = Filter::default();
        alive.toggle(Facet::WorldStatus, "Alive");
        let measure = |shell: &mut Shell, act: &dyn Fn(&mut Shell)| {
            let reads = || entry_work_done()[EntryWork::SearchRow as usize];
            let before = reads();
            take_visits();
            act(shell);
            shell.settle();
            (reads() - before, take_visits())
        };
        let apply = measure(&mut shell, &|s| {
            s.update_app(|app| app.world_page.set_filter(alive.clone()))
        });
        let snapshot = |s: &mut Shell| {
            s.update_app(|app| {
                assert!(app.world_page.at.search.is_empty());
                assert_eq!(app.world_page.at.filter, alive);
                let index = app.lookup.index().unwrap();
                let groups = app.world_page.groups(&index);
                assert_eq!(groups.len(), 1);
                (index, groups)
            })
        };
        let (before, old) = snapshot(&mut shell);
        let keeper = before.position(id(0)).unwrap();
        assert!(row_shown(&mut shell, "Keeper 0"));
        let edit = measure(&mut shell, &|s| s.choose_menu("Change Status", "Dead"));
        let (after, new) = snapshot(&mut shell);
        let npcs = (0, "NPCs".to_owned());
        assert_eq!(new[&npcs].len(), size - 1);
        assert_eq!(new[&npcs].row_of(&after, keeper), None);
        assert_eq!(old[&npcs].len(), size);
        assert_eq!(old[&npcs].get(0), Some((keeper, 0)));
        assert_eq!(old[&npcs].row_of(&before, keeper), Some(0));
        shell.expect_world_note(id(0), "leaving the results keeps the note open");
        shell.expect_unclipped("Show open note in list");
        assert!(!row_shown(&mut shell, "Keeper 0"));
        let row = shell.target_starting("Keeper 1 · ");
        let heading = format!("NPCs {}", size - 1);
        let button = || Query::from(&heading).role(gpui::Role::Button);
        // Applying or restoring the filter can leave the heading just above the viewport.
        let show_heading = |s: &mut Shell| {
            let top = s.expect_unclipped(&row);
            s.turn_wheel(top.center(), 200.);
            s.expect_unclipped(button());
        };
        show_heading(&mut shell);
        if size == 2_000 {
            shell.capture("world-filtered__outside__1200x800");
        }
        if size == 200 {
            let outside = |s: &mut Shell| {
                s.settle();
                s.expect_world_note(id(0), "the reader stays on the dead NPC");
                s.read_app(|app| assert_eq!(app.world_page.at.filter, alive));
                s.expect_unclipped("Show open note in list");
                assert!(!row_shown(s, "Keeper 0"));
            };
            shell.click("Show open note in list");
            assert!(row_shown(&mut shell, "Keeper 0"));
            shell.click("id:nav-back");
            outside(&mut shell);
            let campaign = shell.campaign().id;
            crate::gui::pages::lookup::tests::choose_other_campaign(&mut shell);
            assert_ne!(shell.campaign().id, campaign);
            shell.update_and_notify(|root| root.app.campaigns.choose(Some(campaign)));
            shell.expect_index();
            outside(&mut shell);
            show_heading(&mut shell);
        }
        let fold = measure(&mut shell, &|s| {
            s.click(button());
            assert!(!row_shown(s, "Keeper 1"));
            let file = s.target_starting("NPCs/Broken.md · ");
            s.expect_unclipped(&file);
            s.press("right");
        });
        assert!(row_shown(&mut shell, "Keeper 1"));
        shell.expect_world_note(id(0), "folding and reopening keep the reader");
        shell.click(&row);
        shell.expect_world_note(id(1), "the first remaining note opens");
        let first = shell.expect_unclipped(&row);
        let kept = measure(&mut shell, &|s| {
            s.click("Change Tags");
            s.press("ctrl-a");
            s.insert_text("coast; bridge");
            s.press("enter");
        });
        let (tagged, still) = snapshot(&mut shell);
        assert_eq!(shell.expect_unclipped(&row).top(), first.top());
        assert_eq!(still[&npcs].len(), size - 1);
        assert_eq!(
            still[&npcs].get(0),
            Some((tagged.position(id(1)).unwrap(), 0))
        );
        assert!(read_note(shell.campaign().path.join(path(1))).contains("bridge"));
        shell.click(&row);
        let end = measure(&mut shell, &|s| {
            s.press("end");
        });
        let file = probe::unique_name(|name| name.starts_with("NPCs/Broken.md · "));
        if let Some(file) = &file {
            shell.expect_unclipped(file);
        }
        if size == 2_000 {
            shell.capture("world-filtered__end__1200x800");
        }
        let last = measure(&mut shell, &|s| s.press("up enter"));
        let at_last = shell.selected_world_note() == Some(id(size - 1));
        let home = measure(&mut shell, &|s| {
            s.update(|root, window, cx| root.pages.world.list.keys.focus(window, cx));
            s.press("home enter");
        });
        let at_first = shell.selected_world_note() == Some(id(1));
        let costs = [apply, edit, fold, kept, end, last, home];
        let keys = (file.is_some(), at_last, at_first);
        eprintln!("World filter {size} apply, status, fold, tag, End, Up and Home {costs:?}, keys {keys:?}");
        (costs, keys)
    });
    assert!(
        work.iter()
            .flat_map(|(costs, _)| costs)
            .all(|&(rows, ids)| rows <= 128 && ids <= 1_024),
        "rows and IDs for apply, status, fold, tag, End, Up and Home at 200 and 2,000 notes {work:?}"
    );
    assert!(
        work.iter().all(|&(_, keys)| keys == (true, true, true)),
        "End shows the file, Up opens the last result and Home opens the first {work:?}"
    );
}

#[test]
fn tab_leaves_a_long_list() {
    let mut shell = world("world-long-list", default_size());
    for at in 0..200 {
        let path = format!("Crates/Crate {at}.md");
        shell.flat_note(&path, "splat_type: cargo", "Salt, stacked high.\n");
    }
    shell.open_note(splat::character::stable_id("Crates/Crate 0.md"));
    let first = probe::unique_name(|name| name.starts_with("Crate 0 · ")).expect("Crate 0's row");
    let row = shell.bounds(&first).expect("the row");
    let height = shell.size().height;
    shell.click("Search the world");
    for key in ["tab", "shift-tab"] {
        let mut heading = false;
        for _ in 0..12 {
            shell.press(key);
            let Some((bounds, _)) = probe::focused() else {
                continue;
            };
            assert!(
                bounds.top() >= px(0.0) && bounds.bottom() <= height,
                "the control with the keyboard is in the window: {bounds:?}"
            );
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
    use crate::content::work::{EntryWork, entry_work_done};
    use crate::gui::kit::key_list::take_visits;
    use splat_content::matching::POSTINGS_READ;
    let runs = [200, 2_000].map(|size| {
        if size > 200 {
            for at in 200..size {
                let path = format!("Crates/Crate {at}.md");
                shell.flat_note(&path, "splat_type: cargo", "Salt, stacked high.\n");
            }
            shell.reload_index(None);
        }
        // The place picker offers all the custom notes except this one.
        // Reading the last choice must not cost the rows above it.
        shell.read(|root| {
            use kit::PickerSource as _;
            let note = |n| splat::character::stable_id(&format!("Crates/Crate {n}.md"));
            let source = super::reader::place_choices(note(1));
            for words in ["c", "cr", "crate"] {
                POSTINGS_READ.set(0);
                let before = entry_work_done()[EntryWork::SearchRow as usize];
                let found = source.find(root, words);
                assert!(source.count(&found) >= size - 1);
                assert_eq!(source.position(root, &found, &note(1)), None);
                for id in [note(0), note(size - 1)] {
                    let row = source.position(root, &found, &id).unwrap();
                    let shown = source.rows(root, &found, row..row + 1);
                    assert_eq!(shown.len(), 1);
                    assert_eq!(shown[0].key, id);
                }
                if words == "crate" {
                    assert_eq!(source.preselect(root, &found, words), None);
                }
                let read = entry_work_done()[EntryWork::SearchRow as usize] - before;
                let places = POSTINGS_READ.get();
                assert!(
                    read <= 16 && places <= 32,
                    "{read} rows and {places} positions for two place choices in {size} notes"
                );
            }
        });
        shell.show_note(splat::character::stable_id("Crates/Crate 1.md"));
        shell.click("Search the world");
        shell.press("ctrl-a");
        let cost = ["c", "r"].map(|letter| {
            POSTINGS_READ.set(0);
            take_visits();
            let before = entry_work_done();
            let slots = gpui::UNMEASURED_LIST_ITEMS.get();
            let start = std::time::Instant::now();
            shell.insert_text(letter);
            shell.settle();
            let elapsed = start.elapsed();
            let slots = gpui::UNMEASURED_LIST_ITEMS.get() - slots;
            assert!(
                (1..=128).contains(&slots),
                "{slots} individual list items after {letter} in {size} notes"
            );
            let work = |kind: EntryWork| entry_work_done()[kind as usize] - before[kind as usize];
            let cost = (
                work(EntryWork::Rank),
                work(EntryWork::SearchRow),
                take_visits(),
                POSTINGS_READ.get(),
            );
            let count = shell.update_app(|app| {
                let index = app.lookup.index().unwrap();
                app.world_page
                    .groups(&index)
                    .values()
                    .map(|group| group.len())
                    .sum::<usize>()
            });
            assert!(count >= size, "{size} Crates, got {count} after {letter}");
            eprintln!("World {size} +{letter} {cost:?} and {slots} list items in {elapsed:?}");
            cost
        });
        assert!(row_shown(&mut shell, "Crate 0"));
        shell.expect_world_note(
            splat::character::stable_id("Crates/Crate 1.md"),
            "search by itself leaves the reader alone",
        );
        shell.press("enter");
        shell.settle();
        shell.expect_world_note(
            splat::character::stable_id("Crates/Crate 0.md"),
            "the first matching name",
        );
        // The next saved field must reach the row, in a search and in the plain list.
        let refresh = [("cr", "Open"), ("", "Sealed")].map(|(search, status)| {
            shell.replace_in("Search the world", search);
            let path = "Crates/Crate 0.md";
            shell.show_note(splat::character::stable_id(path));
            let row = || probe::unique_name(|s| s.starts_with("Crate 0 · ")).expect("Crate 0");
            if !search.is_empty() {
                let bounds = shell.expect_bounds(&row(), "the first result");
                shell.turn_wheel(bounds.center(), -6.);
            }
            let top = shell.expect_bounds(&row(), "the row before a save").top();
            let campaign = shell.campaign().id;
            let generation = shell.index_generation().unwrap();
            let fields = format!("splat_type: cargo\nsplat_status: {status}");
            shell.flat_note(path, &fields, "Salt, stacked high.\n");
            take_visits();
            let rows = || entry_work_done()[EntryWork::SearchRow as usize];
            let before = rows();
            shell.update_app(|app| {
                app.lookup
                    .files_written(crate::lookup::Changed::note(campaign, path));
            });
            shell.settle();
            let cost = (rows() - before, take_visits());
            shell.read_app(|app| {
                assert_eq!(app.world_page.at.search, search);
                let index = app.lookup.index().unwrap();
                let at = index.at_path(path).unwrap();
                assert_eq!(index.changed_since(generation), Some([at].as_slice()));
            });
            let name = row();
            assert!(name.contains(status), "{name} should show {status}");
            assert_eq!(shell.expect_bounds(&name, "the updated row").top(), top);
            // A changed status can add a second line without moving the note in its group.
            if search.is_empty() && size == 200 {
                let compact = shell.expect_unclipped(&name);
                let status = "Waiting for the rest of the caravan at the eastern gate";
                shell.flat_note(
                    path,
                    &format!("splat_type: cargo\nsplat_status: {status}"),
                    "Salt, stacked high.\n",
                );
                shell.update_app(|app| {
                    app.lookup
                        .files_written(crate::lookup::Changed::note(campaign, path))
                });
                shell.settle();
                let name = row();
                assert!(name.contains(status));
                let taller = shell.expect_unclipped(&name);
                assert_eq!(taller.top(), compact.top());
                assert!(taller.size.height > compact.size.height);
            }
            eprintln!("World {size} {search:?} after a save: {cost:?}");
            if size == 2_000 {
                let view = if search.is_empty() { "list" } else { "results" };
                shell.capture(&format!("world-save__{view}__1200x800"));
            }
            cost
        });
        (cost, refresh)
    });
    shell.flat_note("More/Crate 0.md", "splat_type: cargo", "Tea.\n");
    shell.reload_index(None);
    shell.show_note(splat::character::stable_id("Crates/Crate 1.md"));
    shell.replace_in("Search the world", "Crate 0");
    shell.settle();
    assert_eq!(shell.whole_rows("world-note-"), 2, "both matching names");
    shell.press("enter");
    shell.settle();
    shell.expect_world_note(
        splat::character::stable_id("Crates/Crate 1.md"),
        "two exact names leave the choice open",
    );
    let costs = runs.map(|(typed, _)| typed);
    assert!(
        costs.iter().flatten().all(|&(ranks, rows, ids, visits)| {
            ranks <= 128 && (1..=128).contains(&rows) && ids <= 128 && visits <= 128
        }),
        "ranks, rows, IDs and visits at 200 and 2,000 notes: {costs:?}"
    );
    let saved = runs.map(|(_, saved)| saved);
    assert!(
        saved
            .iter()
            .flatten()
            .all(|&(rows, ids)| rows <= 128 && ids <= 512),
        "rows and IDs after a save at 200 and 2,000 notes: {runs:?}"
    );
}

#[test]
fn world_follows_templates_outside_the_campaign() {
    let mut shell = Shell::new("world-outside-template", Seed::Campaign);
    let folder = crate::gui::pages::sessions::tests::external_sessions(&mut shell);
    let template = folder.path().join("Templates/NPC.md");
    outside::create(&template, [0xff]).unwrap();
    let old = shell.campaign().path.join("Sessions/Templates/NPC.md");
    outside::create(&old, "## An older local template\n").unwrap();
    shell.reload_index(None);
    shell.click_through(&["World", "New ▾", "NPC…"]);
    shell.type_text("Harper");
    shell.expect_contains("NPC.md as text.");
    let file = shell.campaign().path.join("NPCs/Harper.md");
    shell.click("Create NPC");
    assert!(!file.exists());
    // Sync repairs the file while the form keeps the keyboard.
    // Any request for another campaign read will stay pending.
    assert!(shell.read_app(|app| app.encounters.is_read() && !app.encounters.busy()));
    shell.update_app(|app| app.encounters.hold_reads = true);
    let wait = std::time::Duration::from_secs(6);
    let before = shell.index_generation();
    shell.advance_clock(wait);
    shell.settle();
    assert_eq!(
        shell.index_generation(),
        before,
        "an unchanged fault needs no reload"
    );
    std::fs::write(&template, "## First sight\n").unwrap();
    shell.advance_clock(wait);
    // Use the app's own idle frame before making the test draw anything.
    assert!(shell.read(|root| root.ctx.waker().come_due_of("src/gui/recovery.rs")));
    assert!(!shell.idle_until_closed(crate::gui::POLL_EVERY));
    assert!(
        shell.read_app(|app| app.lookup.updating_index()) || shell.index_generation() != before,
        "the idle scan requested a new preview"
    );
    shell.settle();
    shell.expect_words("Template · NPC.md");
    assert!(!file.exists(), "a repair does not press Create");
    assert!(
        !shell.read_app(|app| app.encounters.busy()),
        "the external repair needs no campaign read"
    );
    shell.capture("world-outside-template__repaired__1200x800");

    // Coming back from the editor still checks immediately.
    std::fs::write(&template, [0xff]).unwrap();
    shell.focus_window_again();
    shell.expect_contains("NPC.md as text.");
    std::fs::write(&template, "## Their secret\n").unwrap();
    shell.focus_window_again();
    assert!(
        !shell.read_app(|app| app.encounters.busy()),
        "an external template changed on focus"
    );
    shell.update_app(|app| app.encounters.hold_reads = false);
    let repaired = shell.index_generation();
    std::fs::write(&template, "## Their secret\n\nA new clue.\n").unwrap();
    shell.advance_clock(wait);
    shell.settle();
    assert_eq!(
        shell.index_generation(),
        repaired,
        "the preview did not change"
    );
    // The selected folder goes away after a good preview, with an older copy still at home.
    let away = tempfile::tempdir().unwrap();
    let parked = away.path().join("Parked");
    std::fs::rename(folder.path(), &parked).unwrap();
    shell.click("Create NPC");
    assert!(!file.exists(), "do not use another folder at the press");
    shell.advance_clock(wait);
    shell.settle();
    shell.expect_contains("cannot find the session folder");
    assert_eq!(shell.read_app(|app| new_name(app).to_owned()), "Harper");
    shell.capture("world-outside-template__missing-folder__1200x800");
    std::fs::rename(&parked, folder.path()).unwrap();
    shell.focus_window_again();
    shell.expect_words("Template · NPC.md");
    assert!(!file.exists(), "returning the folder does not press Create");
    shell.click("Create NPC");
    assert!(
        file.exists(),
        "Create works after fixing the outside template"
    );
    assert!(read_note(&file).contains("## Their secret"));
    assert!(read_note(&file).contains("A new clue."));
    assert!(!read_note(&file).contains("An older local template"));
    assert_eq!(read_note(old), "## An older local template\n");
}

#[test]
fn world_list_and_new_npc() {
    let mut shell = world("world", default_size());
    shell.click("New ▾");
    shell.click("NPC…");
    shell.press("escape");
    assert!(
        shell.read_app(|app| app.world_page.new_form().is_none()),
        "Escape in Name cancels the New form"
    );
    shell.type_in("Search the world", "Qorvax Wharf");
    shell.click("Create “Qorvax Wharf”…");
    assert!(shell.read_app(|app| new_name(app) == "Qorvax Wharf"));
    shell.click("Cancel");
    shell.replace_in("Search the world", "type:Qorvax");
    shell.expect_no_target("Create “type:Qorvax”…", "a type is not a name");
    shell.press("ctrl-a backspace");
    shell.click_through(&["New ▾", "NPC…"]);
    shell.type_text("Watchkeeper");
    shell.click_starting("Setting · ");
    shell.click_through(&["New ▾", "NPC…"]);
    assert!(shell.read_app(|app| new_name(app) == "Watchkeeper"));
    // Create keeps its width while another panel has the keyboard. Its words go to the middle.
    let create = |shell: &mut Shell| {
        let words = shell.expect_bounds("label:Create NPC", "the words of the action");
        (shell.expect_unclipped("Create NPC"), words)
    };
    let (before, words) = create(&mut shell);
    assert!(
        words.center().x < before.center().x,
        "the key is after them"
    );
    shell.press("ctrl-k");
    let (button, words) = create(&mut shell);
    let off = (words.center().x - button.center().x).abs();
    assert!(off <= px(1.), "{words:?} in {button:?}");
    shell.press("escape");
    assert_eq!(create(&mut shell).0.size, before.size);
    let file = shell.campaign().path.join("NPCs/Watchkeeper.md");
    let template = shell.campaign().path.join("Sessions/Templates/NPC.md");
    outside::create(&template, [0xff]).unwrap();
    shell.click("Create NPC");
    assert!(!file.exists());
    shell.expect_contains("NPC.md as text.");
    // The file can be repaired before the index ever sees the fault.
    std::fs::remove_file(&template).unwrap();
    shell.focus_window_again();
    assert!(!shell.has_text(|line| line.contains("NPC.md as text.")));
    outside::create(&template, [0xff]).unwrap();
    shell.focus_window_again();
    shell.expect_contains("NPC.md as text.");
    assert_eq!(
        shell
            .visible_words()
            .filter(|line| line.contains("NPC.md as text."))
            .count(),
        1
    );
    std::fs::remove_file(&template).unwrap();
    shell.focus_window_again();
    assert!(!shell.has_text(|line| line.contains("NPC.md as text.")));
    assert!(shell.read_app(|app| new_name(app) == "Watchkeeper"));
    shell.click("Create NPC");
    assert!(file.exists(), "Create NPC writes {file:?}");
    shell.reload_index(None);
    let undo = "Undo create Watchkeeper";
    shell.expect_unclipped(undo);
    let watchkeeper = shell.selected_world_note().unwrap();
    let marked = |shell: &mut Shell| {
        let row =
            shell.expect_unclipped(&format!("id:world-note-{}", watchkeeper.as_u128() as u64));
        probe::find_all("Unsaved")
            .iter()
            .any(|mark| row.contains(&mark.center()))
    };
    let title = |shell: &mut Shell| shell.bounds("id:world-title-unsaved").is_some();
    assert!(
        !marked(&mut shell) && !title(&mut shell),
        "a saved note has no mark"
    );
    shell.choose_menu("Add field", "Relationships as text");
    shell.type_text("Guards");
    assert!(marked(&mut shell), "the row has the mark");
    assert!(title(&mut shell), "the title has the mark");
    shell.click_starting("Setting · ");
    assert!(
        marked(&mut shell),
        "words that cannot be saved keep the row's mark"
    );
    assert!(!title(&mut shell), "another note's title has none");
    shell.click_starting("Watchkeeper · ");
    assert!(title(&mut shell), "the title has the mark again");
    shell.click_through(&["Recent actions", undo]);
    assert!(file.exists() && title(&mut shell));
    shell.expect_unclipped("Discard relationships");
    shell.click("Relationships");
    shell.press("end");
    shell.type_text(" [[Setting]]");
    shell.press("enter");
    shell.reload_index(None);
    assert!(!marked(&mut shell), "Save clears the row's mark");
    assert!(!title(&mut shell), "and the title's");
    shell.expect_no_target(undo, "Save ended the creation result");
    // The best match is the active row and shows its menu. The button covers the end of the row,
    // so the words have the same room when another row is active.
    shell.world_entry("Setting guide.md", "lore", "");
    shell.reload_index(None);
    shell.type_in("Search the world", "Setting");
    let other = shell.target_starting("Setting guide · ");
    let row = shell.target_starting("Setting · ");
    let button = format!("More actions for {row}");
    let row = shell.expect_unclipped(&row);
    let menu = || {
        let active = probe::find_all("Keyboard row");
        let menus = probe::find_all(&button);
        menus.into_iter().find(|menu| {
            let at = menu.center();
            row.contains(&at) && active.iter().any(|ring| ring.contains(&at))
        })
    };
    let words = |shell: &mut Shell| {
        let words = shell.texts().into_iter();
        Vec::from_iter(words.filter(|(_, at)| row.contains(&at.center())))
    };
    let button = menu().expect("the menu of the active row");
    assert!(button.right() <= row.right(), "{button:?} in {row:?}");
    let active = words(&mut shell);
    let inside = active.iter().all(|(_, at)| at.right() <= row.right());
    assert!(!active.is_empty() && inside, "{active:?}");
    // The groups follow the types, so the lore stands above the best match.
    shell.press("up");
    assert!(menu().is_none(), "the other result is active");
    let above = shell.expect_unclipped(&other);
    assert!(
        above.contains(
            &shell
                .expect_bounds("Keyboard row", "the active row")
                .center()
        )
    );
    assert_eq!(words(&mut shell), active);
    list_tools(world("world-list", size(px(960.), px(1080.))));
    let mut shell = world_over("world-first", Seed::Campaign, default_size());
    shell.expect_bounds(
        "id:world-empty-new-0",
        "the first action is beside the help",
    );
    shell.expect_no_target("id:world-new-0", "the header has no duplicate New menu");
    shell.click_through(&["New ▾", "Note…"]);
    shell.type_text("The guild");
    shell.click("Type (optional)");
    shell.press("tab");
    shell.expect_focus("Choose note type");
    shell.press("enter");
    assert!(!shell.campaign().path.join("Notes/The guild.md").exists());
    shell.expect_unclipped(Query::menu("Plain note"));
    shell.press("escape");
    shell.type_in("Type (optional)", "quest");
    assert!(shell.read_app(|app| new_fields(app) == ("The guild", "quest")));
    shell.click("Create note");
    shell.reload_index(None);
    let custom = note_id(&mut shell, "The guild");
    shell.type_in("Search the world", "absent");
    shell.expect_words("No notes match “absent”.");
    shell.expect_unclipped("Clear the search");
    shell.expect_unclipped("Create “absent”…");
    shell.press("ctrl-n");
    assert!(shell.read_app(|app| new_fields(app) == ("absent", "")));
    shell.click("Cancel");
    shell.replace_in("Search the world", "guild");
    shell.click_through(&["New ▾", "Storyline…"]);
    shell.type_text("The crossing");
    shell.click("Create storyline");
    shell.reload_index(None);
    let story = note_id(&mut shell, "The crossing");
    assert_eq!(shell.selected_world_note(), Some(story));
    shell.click("Show open note in list");
    assert!(row_shown(&mut shell, "The crossing"));
    group_by(&mut shell, "Stories");
    assert!(!row_shown(&mut shell, "The guild"));
    assert!(row_shown(&mut shell, "The crossing"));
    let campaign = shell.campaign();
    shell.update_app(|app| {
        app.world_page
            .reader
            .open_log((campaign.id, story), "The crossing", "Keep my line", None)
    });
    look_up(&mut shell, "The guild");
    let undo = "Undo create The guild";
    // The newer storyline had its own result, so this one is with the older ones.
    shell.click("Recent actions");
    shell.expect_unclipped(undo);

    // A group inside an encounter and its separate loot list can both
    // have links that are absent from the encounter's notes on disk.
    let write = |page: &mut splat_encounters_ui::encounters::Encounters, words: &str| {
        let id = page.open.draft.as_ref().unwrap().groups[0].id;
        let notes = splat_content_ui::note_draft::NoteBody::new(words);
        page.edit_group(id, |group| group.notes = notes);
    };
    let file = shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        campaign
            .path
            .join(&index.items[index.position(custom).unwrap()].entry.path)
    });
    shell.update_app(|app| {
        app.encounters.new_encounter();
        app.encounters.start_owned_group(None);
        write(&mut app.encounters, "Wait for [[The guild]]");
    });
    shell.click(undo);
    shell.settle();
    assert!(
        file.exists(),
        "the owned group's link still needs this note"
    );
    shell.update_app(|app| {
        write(&mut app.encounters, "Wait here");
        app.encounters
            .edit_encounter(|draft| draft.loot = vec!["A token of [[The guild]]".into()]);
    });
    shell.click(undo);
    shell.settle();
    assert!(file.exists(), "the loot link still needs this note");
    shell.update_app(|app| app.encounters.edit_encounter(|draft| draft.loot.clear()));
    // A second form now waits behind the open storyline.
    shell.update_app(|app| {
        let page = &mut app.world_page;
        page.begin_form("note", "", None);
        page.edit_form(|form| form.name = "The later letter".into());
        page.leave_pane();
    });
    shell.click(undo);
    shell.settle();
    assert!(
        file.exists(),
        "Undo must have room to return the original form"
    );
    shell.read_app(|app| {
        assert_eq!(app.world_page.held_form().unwrap().name, "The later letter");
    });
    shell.update_app(|app| app.world_page.discard_form());
    shell.click(undo);
    shell.settle();
    shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        assert!(index.position(custom).is_none());
        assert!(index.position(story).is_some());
        assert!(app.world_page.reader.unsaved(story));
        assert_eq!(app.world_page.at.note, Some(story));
        let restored = app.world_page.held_form().expect("Undo returned the form");
        assert_eq!(restored.name, "The guild");
        assert_eq!(restored.note_type, "quest");
    });
    shell.click("Close Lookup");
}

#[test]
fn world_opens_its_new_note_after_a_failed_read() {
    first_words_after_a_failed_read(super::reader::Host::World, ManifestChange::BeforeForm);
}

#[test]
fn retrying_the_read_keeps_the_world_creation_form() {
    let layout = harness::layouts("world-create-warning", Seed::World, |shell| {
        shell.show_page(Page::World);
        shell.expect_index();
        let campaign = shell.campaign();
        let manifest = campaign.path.join("Campaign.md");
        let own = read_note(&manifest);
        let other = own.replace(&campaign.id.to_string(), &Uuid::from_u128(42).to_string());
        std::fs::write(&manifest, other).unwrap();
        shell.update_app(|app| app.lookup.check_files());
        shell.settle();
        shell.press("ctrl-n");
        shell.expect_contains("Later edits may stay in a draft.");
        shell.expect_contains("different ID");
        shell.type_text("Wind beacon");
        let retry = shell.expect_unclipped("Try again");
        let name = shell.expect_unclipped("Name");
        assert!(retry.bottom() <= name.top());
        shell.expect_unclipped("Create note");
        shell.capture_layout("world-create-warning");
        std::fs::write(&manifest, own).unwrap();
        shell.click("Try again");
        shell.settle();
        shell.expect_no_target(
            "id:world-creation-retry",
            "a successful read ends the warning",
        );
        shell.read_app(|app| assert_eq!(new_name(app), "Wind beacon"));
        assert!(!campaign.path.join("Notes/Wind beacon.md").exists());
        (retry.top(), name.size.width)
    });
    // More width gives the reason fewer lines, up to the measure of the form.
    assert!(layout.minimum.0 >= layout.compact.0 && layout.compact.0 >= layout.desktop.0);
    assert!(layout.minimum.1 <= layout.compact.1 && layout.compact.1 <= layout.desktop.1);
    assert_eq!(layout.desktop.1, layout.full_4k.1);
}

#[test]
fn lookup_opens_its_new_note_after_a_failed_read() {
    first_words_after_a_failed_read(super::reader::Host::Lookup, ManifestChange::BeforeForm);
}

#[test]
fn world_opens_its_new_note_when_sync_replaces_the_open_folder() {
    first_words_after_a_failed_read(super::reader::Host::World, ManifestChange::WithFormOpen);
}

#[test]
fn world_opens_its_new_note_before_the_next_read() {
    first_words_after_a_failed_read(super::reader::Host::World, ManifestChange::BeforeCheck);
}

#[test]
fn lookup_opens_its_new_note_before_the_next_read() {
    first_words_after_a_failed_read(super::reader::Host::Lookup, ManifestChange::BeforeCheck);
}

#[derive(PartialEq)]
enum ManifestChange {
    BeforeForm,
    WithFormOpen,
    BeforeCheck,
}

fn first_words_after_a_failed_read(host: super::reader::Host, sync: ManifestChange) {
    use super::reader::Host;
    let (page, folder, name) = match host {
        Host::World => ("world", "Notes", "Wind beacon"),
        Host::Lookup => ("lookup", "NPCs", "Zzyzx Qwerty"),
    };
    let when = match sync {
        ManifestChange::BeforeForm => "failed-read",
        ManifestChange::WithFormOpen => "failed-during-create",
        ManifestChange::BeforeCheck => "before-check",
    };
    let label = format!("{page}-{when}");
    let mut shell = world(&label, default_size());
    let campaign = shell.campaign();
    let file = campaign.path.join(format!("{folder}/{name}.md"));
    let manifest = campaign.path.join("Campaign.md");
    let own = read_note(&manifest);
    let other = own.replace(&campaign.id.to_string(), &Uuid::from_u128(42).to_string());
    let failed = |shell: &mut Shell| {
        assert!(shell.read_app(|app| {
            app.lookup
                .error
                .as_deref()
                .is_some_and(|why| why.contains("different ID"))
        }));
    };
    let replace = |shell: &mut Shell| {
        std::fs::write(&manifest, &other).unwrap();
        if sync == ManifestChange::BeforeCheck {
            assert!(shell.read_app(|app| matches!(
                app.lookup.index_read(),
                crate::lookup::IndexRead::Current
            )));
        } else {
            shell.update_app(|app| app.lookup.check_files());
            shell.settle();
            failed(shell);
        }
    };
    if sync == ManifestChange::BeforeForm {
        replace(&mut shell);
    }
    let create = match host {
        Host::World => {
            shell.press("ctrl-n");
            shell.type_text(name);
            "Create note".to_owned()
        }
        Host::Lookup => {
            shell.press("ctrl-k");
            shell.type_text(name);
            shell.press("enter");
            shell.expect_words(&format!("No entries or notes match “{name}”."));
            format!("New NPC “{name}”")
        }
    };
    if sync != ManifestChange::BeforeForm {
        replace(&mut shell);
    }
    if host == Host::World && sync != ManifestChange::BeforeCheck {
        shell.expect_contains("Later edits may stay in a draft.");
        shell.expect_contains("different ID");
        shell.expect_unclipped(&create);
    }
    shell.click(&create);
    shell.settle();
    let id = note_id(&mut shell, name);
    let writing = shell.update(|root, window, cx| host.jump(root).writing(window, cx));
    assert_eq!(
        writing,
        Some((campaign.id, id)),
        "the new note takes the caret"
    );
    shell.capture(&format!("{label}__01-new-note__1200x800"));
    if sync == ManifestChange::BeforeCheck {
        shell.update_app(|app| app.lookup.check_files());
        shell.settle();
    }
    failed(&mut shell);
    shell.expect_creation_draft(&label, &file, id, &own, &other);
}

impl Shell {
    pub(crate) fn expect_creation_draft(
        &mut self,
        label: &str,
        file: &Path,
        id: Uuid,
        own: &str,
        other: &str,
    ) {
        let campaign = self.campaign();
        let manifest = campaign.path.join("Campaign.md");
        let initial = read_note(file);

        // The next save still checks who owns the note.
        let words = "Meet at the ford.";
        self.insert_text(words);
        self.update_and_notify(|root| root.app.world_notes.save_pending());
        self.settle();
        self.expect_contains("Campaign.md belongs to another campaign");
        self.expect_unclipped("Retry save");
        let kept = self.read_app(|app| app.world_notes.words(campaign.id, id).unwrap());
        assert!(kept.contains(words), "{kept:?}");
        expect_disk(file, &initial, "the new file stays as written");
        expect_disk(&manifest, other, "the other campaign stays intact");
        self.capture(&format!("{label}__02-held-draft__1200x800"));

        std::fs::write(&manifest, own).unwrap();
        self.click("Retry save");
        let saved = read_note(file);
        assert!(saved.contains(words), "a retry can save the draft");
        self.press("f5");
        self.settle();
        assert!(self.read_app(|app| app.lookup.error.is_none()));
        expect_disk(file, &saved, "the saved text survives a reload");
        expect_disk(&manifest, own, "the restored campaign stays intact");
    }
}

fn visit_world_list(shell: &mut Shell, list: &gpui::ListState, back: gpui::ListOffset) {
    let view = list.viewport_bounds();
    // Visit every row so the bar has both ends, then return to the middle.
    for _ in 0..20 {
        shell.turn_wheel(view.center(), -350.);
        if list.is_scrolled_to_end() == Some(true) {
            break;
        }
    }
    assert_eq!(list.is_scrolled_to_end(), Some(true));
    list.scroll_to(back);
    shell.settle();
}

fn drag_world_list_to_top(shell: &mut Shell, list: &gpui::ListState) -> gpui::ListOffset {
    use crate::gui::theme::SCROLL_BAR_WIDTH;
    let view = list.viewport_bounds();
    let x = view.right() - SCROLL_BAR_WIDTH / 2.;
    let to = gpui::point(x, view.top() - px(1.));
    shell.hold_and_move(gpui::point(x, view.center().y), to);
    assert!(list.is_scrollbar_dragging());
    shell.release(to);
    shell.settle();
    list.logical_scroll_top()
}

#[test]
fn a_world_status_change_and_undo_keep_the_scroll_bar_of_a_filtered_list() {
    use splat::content::creature_filter::{Facet, Filter};
    for (case, group) in [("middle", 60..120), ("last-in-folder", 90..91)] {
        let mut shell = world_over("world-status-scroll", Seed::Campaign, default_size());
        let path = |i| {
            let folder = if i < group.start {
                "Coast"
            } else if i < group.end {
                "Middle"
            } else {
                "South"
            };
            format!("{folder}/Keeper {i:03}.md")
        };
        for i in 0..180 {
            shell.flat_note(
                &path(i),
                "splat_type: npc\nsplat_status: alive",
                "On watch.",
            );
        }
        shell.open_note(splat::character::stable_id(&path(0)));
        group_by(&mut shell, "Folders");
        let mut alive = Filter::default();
        alive.toggle(Facet::WorldStatus, "Alive");
        shell.update_app(|app| app.world_page.set_filter(alive));
        shell.settle();
        let list = shell.read(|root| root.pages.world.list.scroll());
        let middle = gpui::ListOffset {
            item_ix: 82,
            offset_in_item: px(5.),
        };
        visit_world_list(&mut shell, &list, middle);
        let id = splat::character::stable_id(&path(90));
        let file = shell.campaign().path.join(path(90));
        let saved = read_note(&file);
        let row = format!("id:world-note-{}", id.as_u128() as u64);
        shell.expect_unclipped(&row);
        shell.click(&row);
        shell.expect_world_note(id, "selected in the middle");
        let height = |row| list.bounds_for_item(row).unwrap().size.height;
        // Keeper 090 comes after two headings. The second can go away too.
        let removed = height(92) + if group.len() == 1 { height(91) } else { px(0.) };
        let length = || list.max_offset_for_scrollbar().y;
        let before = length();
        for undo in [false, true] {
            let (step, expected) = if undo {
                list.scroll_to(middle);
                shell.settle();
                shell.press("ctrl-z");
                shell.settle();
                assert_eq!(read_note(&file), saved);
                shell.expect_unclipped(&row);
                ("undo", before)
            } else {
                shell.choose_menu("Change Status", "Dead");
                shell.settle();
                assert!(read_note(&file).contains("dead"));
                shell.expect_unclipped("Show open note in list");
                let bar = shell.expect_unclipped("Window results");
                let view = list.viewport_bounds();
                assert!(
                    bar.left() >= view.right(),
                    "{bar:?} over note names in {view:?}"
                );
                ("dead", before - removed)
            };
            shell.expect_world_note(id, step);
            let at = list.logical_scroll_top();
            let measured = length();
            shell.capture(&format!("world-status-scroll__{case}-{step}__1200x800"));
            let top = drag_world_list_to_top(&mut shell, &list);
            assert_eq!(top.item_ix, 0, "{case} after {step}, drag to the top");
            assert_eq!(top.offset_in_item, px(0.));
            assert_eq!(at, middle, "{case} after {step}, same top note");
            assert_eq!(measured, expected, "{case} after {step}, only changed rows");
        }
    }
}

#[test]
fn a_world_fold_keeps_the_scroll_bar_of_a_long_list() {
    use crate::gui::theme::Density;

    let mut shell = Shell::with_size("world-fold-scroll", Seed::Campaign, default_size());
    for i in 0..100 {
        let town = format!("Town {i:02}");
        let folder = match i {
            0..50 => "Coast",
            50..86 => "South",
            _ => "Vale",
        };
        shell.world_entry(
            &format!("{folder}/Keeper {i:02}.md"),
            "npc",
            &format!("  in: '[[{town}]]'\n"),
        );
        let folder = if i == 50 { "Middle" } else { folder };
        shell.world_entry(&format!("{folder}/{town}.md"), "location", "");
    }
    shell.show_page(Page::World);
    shell.reload_index(None);
    let middle = "id:world-fold-3-Middle";
    let halfway = gpui::ListOffset {
        item_ix: 90,
        offset_in_item: px(5.),
    };
    let visits = [
        ("places", "Collapse Town 50", "Expand Town 50"),
        ("folders", middle, middle),
    ]
    .map(|(case, close, open)| {
        if close == middle {
            group_by(&mut shell, "Folders");
        }
        shell.settle();
        let list = shell.read(|root| root.pages.world.list.scroll());
        visit_world_list(&mut shell, &list, halfway);
        let at = shell.expect_unclipped(close).center();
        let length = || list.max_offset_for_scrollbar().y;
        let before = length();
        let count = list.item_count();
        shell.click_at(at);
        assert_eq!(list.item_count(), count - 1);
        assert_eq!(shell.expect_unclipped(open).center(), at);
        let hidden = before - length();
        shell.click_at(at);
        assert_eq!(list.item_count(), count);
        assert_eq!(shell.expect_unclipped(close).center(), at);
        let change = length() - before;
        shell.capture(&format!("world-fold-scroll__{case}__1200x800"));
        (hidden, change, drag_world_list_to_top(&mut shell, &list))
    });
    for (hidden, change, top) in visits {
        assert_eq!(top.item_ix, 0, "drag to the top after a fold {visits:?}");
        assert_eq!(top.offset_in_item, px(0.));
        assert_eq!(hidden, Density::Read.row());
        assert_eq!(change, px(0.));
    }

    // Vale's 28 notes fill the old window, but not the taller one. End
    // needs rows from the reopened folder to fill the rest of the screen.
    shell
        .read(|root| root.pages.world.list.scroll())
        .scroll_to(halfway);
    shell.settle();
    let south = "id:world-fold-3-South";
    shell.click(south);
    shell.click(south);
    shell.resize(1200., 1080.);
    shell.update(|root, window, cx| root.pages.world.list.keys.focus(window, cx));
    shell.press("home");
    for (key, name) in [
        ("pagedown", "Keeper 10"),
        ("end", "Town 99"),
        ("home", "Keeper 00"),
    ] {
        shell.press(key);
        shell.wait(std::time::Duration::from_millis(150));
        let id = note_id(&mut shell, name);
        shell.expect_world_note(id, key);
        shell.expect_unclipped(&format!("id:world-note-{}", id.as_u128() as u64));
    }
}

#[test]
fn opening_a_question_in_two_closed_places_keeps_the_scroll_bar() {
    let mut shell = Shell::with_size("world-question-scroll", Seed::Campaign, default_size());
    for i in 0..200 {
        shell.world_entry(&format!("Region {i:03}.md"), "location", "");
    }
    shell.world_entry("Town.md", "location", "  in: '[[Region 090]]'\n");
    let keeper = shell.flat_note(
        "Keeper.md",
        "splat_type: npc\nsplat_in: '[[Town]]'",
        "- [ ] Who guards the bridge?\n",
    );
    shell.show_page(Page::World);
    shell.reload_index(None);
    shell.settle();
    let list = shell.read(|root| root.pages.world.list.scroll());
    let middle = gpui::ListOffset {
        item_ix: 82,
        offset_in_item: px(5.),
    };
    visit_world_list(&mut shell, &list, middle);
    let length = || list.max_offset_for_scrollbar().y;
    let before = length();
    let row = format!("id:world-note-{}", keeper.as_u128() as u64);
    shell.expect_unclipped(&row);
    shell.click("Collapse Town");
    assert_eq!(list.item_count(), 201);
    shell.click("Collapse Region 090");
    assert_eq!(list.item_count(), 200);
    shell.click_starting("Tasks and questions ·");
    shell.click(Query::link("Who guards the bridge?"));
    shell.settle();
    shell.expect_world_note(keeper, "open the question in its note");
    assert!(shell.read_app(|app| app.world_page.tree_shown()));
    shell.expect_unclipped(&row);
    assert_eq!(list.item_count(), 202);
    let after = length();
    shell.capture("world-question-scroll__revealed__1200x800");
    let top = drag_world_list_to_top(&mut shell, &list);
    assert_eq!(top.item_ix, 0, "drag to the top after opening both places");
    assert_eq!(top.offset_in_item, px(0.));
    assert_eq!(after, before, "keep the heights of the other places");
}

#[test]
fn world_location_folds_keep_the_list_in_place() {
    let mut shell = Shell::with_size("world-location-folds", Seed::Campaign, default_size());
    for i in 0..20 {
        let town = format!("Town {i:02}");
        shell.world_entry(&format!("Places/{town}.md"), "location", "");
        let keeper = format!("Keeper {i:02}");
        shell.world_entry(
            &format!("NPCs/{keeper}.md"),
            "npc",
            &format!("  in: '[[{town}]]'\n"),
        );
    }
    shell.show_page(Page::World);
    shell.reload_index(None);
    shell.expect_words("No note open");
    shell.update(|root, window, cx| root.pages.world.list.keys.focus(window, cx));
    shell.press("down");
    shell.wait(std::time::Duration::from_millis(150));
    let first = note_id(&mut shell, "Town 00");
    shell.expect_world_note(first, "the empty reader follows the first arrow");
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
    for button in ["Expand Town 02", "Collapse Town 02", "Expand Town 02"] {
        shell.click_at(at);
        assert_eq!(shell.selected_world_note(), Some(selected));
        assert_eq!(shell.expect_unclipped(button).center(), at);
    }

    shell.click("Search the world");
    shell.press("down enter");
    let child = note_id(&mut shell, "Keeper 17");
    assert_eq!(shell.selected_world_note(), Some(child));
    shell.expect_unclipped(&format!("id:world-note-{}", child.as_u128() as u64));

    shell.click_starting("Keeper 17 ·");
    shell.screen_reader();
    shell.press("left left");
    let town = shell.target_starting("Town 17 ·");
    shell.accessible("TreeItem", &town);
    shell.expect_accessible_focus(&town);
    shell.expect_unclipped("Expand Town 17");
    assert!(!row_shown(&mut shell, "Keeper 17"));
    assert_eq!(shell.selected_world_note(), Some(child));
    shell.wait(std::time::Duration::from_millis(150));
    assert_eq!(
        shell.selected_world_note(),
        Some(selected),
        "folding the parent keeps the step"
    );
    shell.press("right right");
    let keeper = shell.target_starting("Keeper 17 ·");
    shell.accessible("TreeItem", &keeper);
    shell.expect_accessible_focus(&keeper);
    for row in [&town, &keeper] {
        shell.accessible("Button", &format!("More actions for {row}"));
    }
    assert_eq!(
        shell.expect_unclipped("Keyboard row").center().y,
        shell.expect_unclipped(&keeper).center().y,
        "Right opens a closed branch, then moves to its first child"
    );
    shell.wait(std::time::Duration::from_millis(150));
    shell.expect_world_note(child, "Right reached the child before Left");
    shell.press("left");
    shell.wait(std::time::Duration::from_millis(150));
    assert_eq!(
        shell.selected_world_note(),
        Some(selected),
        "the reader follows Left to the parent"
    );
    shell.expect_unclipped("Keyboard row");
    shell.press("down");
    shell.wait(std::time::Duration::from_millis(150));
    assert_eq!(shell.selected_world_note(), Some(child));
    shell.capture("world-location-folds__keeper__1200x800");

    // The first unplaced note gives the tree a heading. It must not move an open child.
    let campaign = shell.campaign();
    let add = |shell: &mut Shell, name: &str| {
        let path = format!("Notes/{name}.md");
        let generation = shell.index_generation().unwrap();
        outside::create(
            campaign.path.join(&path),
            format!("A ship docks at {name}.\n"),
        )
        .unwrap();
        shell.update_app(|app| {
            app.lookup
                .files_written(crate::lookup::Changed::note(campaign.id, &path))
        });
        shell.settle();
        shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            let at = index.at_path(&path).unwrap();
            assert_eq!(index.added_since(generation), Some(at));
            index.items[at].entry.id
        })
    };
    let old = shell.expect_unclipped(&keeper).top();
    let ten = add(&mut shell, "Pier 10");
    assert_eq!(shell.expect_unclipped(&keeper).top(), old);
    assert_eq!(shell.selected_world_note(), Some(child));
    shell.expect_accessible_focus(&keeper);

    shell.press("left enter");
    assert_eq!(shell.selected_world_note(), Some(selected));
    shell.expect_no_target("Keyboard row", "Enter goes into the reader");
    shell.expect_unclipped("Collapse Town 17");
    shell.click("Search the world");
    shell.press("down");
    shell.insert_text("Keeper 02");
    shell.wait(std::time::Duration::from_millis(150));
    assert!(row_shown(&mut shell, "Keeper 02"));
    assert_eq!(
        shell.selected_world_note(),
        Some(selected),
        "a new search cancels the step"
    );

    shell.replace_in("Search the world", "");
    scroll(&mut shell, -420.);
    let fold = "id:world-fold-2-No place";
    shell.click(fold);
    let two = add(&mut shell, "Pier 2");
    scroll(&mut shell, -420.);
    assert!(!row_shown(&mut shell, "Pier 10"));
    assert!(!row_shown(&mut shell, "Pier 2"));
    shell.expect_unclipped(Query::from("No place 2").role(gpui::Role::Button));
    shell.click(fold);
    scroll(&mut shell, -420.);
    let row = |id: Uuid| format!("id:world-note-{}", id.as_u128() as u64);
    let second = shell.expect_unclipped(&row(two));
    let tenth = shell.expect_unclipped(&row(ten));
    assert!(second.top() < tenth.top(), "Pier 2 precedes Pier 10");
    shell.click_starting("Pier 2 ·");
    shell.expect_world_note(two, "an inserted row opens its own note");
    shell.expect_words("A ship docks at Pier 2.");
    let one = add(&mut shell, "Pier 1");
    shell.expect_world_note(two, "a new row above the selection keeps its note");
    scroll(&mut shell, -420.);
    let first = shell.expect_unclipped(&row(one));
    let second = shell.expect_unclipped(&row(two));
    assert!(first.top() < second.top());
    shell.expect_words("A ship docks at Pier 2.");
    shell.capture("world-location-folds__unplaced__1200x800");
    scroll(&mut shell, 420.);
    shell.expect_unclipped("Expand Town 02");
    assert!(!row_shown(&mut shell, "Keeper 02"));
}

/// The groups of the list when it is too narrow for their row.
const GROUPS: &str = "id:world-group-list-button";

/// Groups the list or shows its details, in the row of choices or in its menu.
fn group_by(shell: &mut Shell, choice: &str) {
    if shell.has_target(GROUPS) {
        shell.choose_menu(GROUPS, choice);
    } else if choice == "Show details" {
        shell.click(choice);
    } else {
        shell.click(&format!("id:world-group-{choice}"));
    }
}

fn row_shown(shell: &mut Shell, name: &str) -> bool {
    shell.settle();
    let prefix = format!("{name} · ");
    probe::names()
        .iter()
        .any(|shown| shown.starts_with(&prefix))
}

#[test]
fn world_search_reads_place_and_type() {
    let shell = &mut Shell::with_size("world-search-filters", Seed::Campaign, small_size());
    shell.world_entry("Places/Ixdoash.md", "location", "");
    shell.flat_note(
        "Places/Old Gate.md",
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
        shell.flat_note(
            &format!("NPCs/{name}.md"),
            &format!("splat_type: npc\n{place}"),
            words,
        );
    }
    shell.show_page(Page::World);
    shell.reload_index(None);
    shell.click("Search the world");
    shell.insert_text("in:Ixdoash type:npc reliquary");
    shell.settle();
    for row in ["Serrin · Old Gate", "Taper · Ixdoash"] {
        assert!(
            probe::names().iter().any(|name| name.starts_with(row)),
            "Filtered Places keeps {row}"
        );
    }
    assert!(
        row_shown(shell, "Serrin")
            && row_shown(shell, "Taper")
            && shell.whole_rows("world-note-") == 2,
        "only the two NPCs in Ixdoash with the word reliquary"
    );
    // Each word can be in another part of the note. Enter opens the best match.
    shell.replace_in("Search the world", "npc sold");
    assert!(
        row_shown(shell, "Rook")
            && row_shown(shell, "Nell")
            && shell.whole_rows("world-note-") == 2,
        "the type of a note is a word of it"
    );
    shell.replace_in("Search the world", "key nell");
    assert!(row_shown(shell, "Nell") && shell.whole_rows("world-note-") == 1);
    shell.press("enter");
    let nell = note_id(shell, "Nell");
    assert_eq!(shell.selected_world_note(), Some(nell));
    shell.click_through(&["Clear world search", "Filter notes"]);
    shell.type_in("In place…", "Old Gate");
    shell.press("enter");
    shell.insert_text("type:npc reliquary");
    assert!(
        shell.read_app(|app| app.world_page.at.search == "in:\"Old Gate\" type:npc reliquary")
            && row_shown(shell, "Serrin")
            && !row_shown(shell, "Taper"),
        "completing a place with spaces keeps the search ready for another term"
    );
    shell.click_through(&["Clear world search", "Filter notes", "In place…"]);
    let at = shell.expect_unclipped("Old Gate · Places").center();
    shell.pointer_batch(vec![harness::pointer::hover(at)]);
    shell.mouse(harness::MouseInput::Down, at, Default::default());
    shell.release(at);
    assert!(
        shell.read_app(|app| app.world_page.at.search == "in:\"Old Gate\" ")
            && row_shown(shell, "Serrin")
            && !row_shown(shell, "Taper"),
        "clicking a place suggestion completes the filter and shows its notes"
    );
    // One press on a row closes the values of a filter in Lookup and opens the note.
    shell.press("ctrl-k");
    shell.type_text("type:");
    shell.expect_bounds("Type choices", "the values of the filter");
    shell.update(|_, window, cx| crate::gui::kit::field::compose_in_focused_field("n", window, cx));
    shell.press("escape");
    shell.expect_bounds("Type choices", "the input method owns the first Escape");
    let serrin = note_id(shell, "Serrin");
    shell.click(&format!("id:world-note-{}", serrin.as_u128() as u64));
    assert_eq!(shell.selected_world_note(), Some(serrin));
}

fn list_tools(mut shell: Shell) {
    let mill = shell.world_entry("NPCs/Mill Keeper.md", "npc", "  status: missing\n");
    shell.flat_note(
        "Places/Old Mill.md",
        "splat_type: location\ntags: [smugglers, river]",
        "The smugglers hide crates under the floor.\n",
    );
    let ferry = shell.flat_note(
        "Places/Ferry.md",
        "splat_type: location",
        "The ferryman saw the smugglers hide a boat.\n",
    );
    let cellar = shell.flat_note(
        "Places/Cellar.md",
        "splat_type: location\nsplat_in: '[[Nowhere]]'",
        "Crates rot in the cellar.\n",
    );
    for at in 0..60 {
        shell.flat_note(
            &format!("Cargo/Bale {at}.md"),
            "splat_type: cargo",
            "Crates of salt, stacked high.\n",
        );
    }
    shell.reload_index(Some(mill));
    group_by(&mut shell, "Types");
    let npcs = shell.target_starting(Query::from("NPCs ").role(gpui::Role::Button));
    assert!(row_shown(&mut shell, "Mill Keeper") && row_shown(&mut shell, "Old Mill"));
    // The file holds `missing`.
    shell.expect_words("Missing");
    shell.click(Query::from(&npcs).role(gpui::Role::Button));
    assert!(
        !row_shown(&mut shell, "Mill Keeper"),
        "a press folds the group"
    );
    for (key, open, what) in [
        ("right", true, "Right opens the group"),
        ("left", false, "Left folds it"),
        ("enter", true, "Enter opens it"),
        ("space", false, "Space folds it"),
        ("right", true, "Right opens it again"),
    ] {
        shell.press(key);
        assert_eq!(row_shown(&mut shell, "Mill Keeper"), open, "{what}");
    }
    shell.click(&format!("id:world-note-{}", ferry.as_u128() as u64));
    shell.click("Filter notes");
    let filter = || Query::child("world-filter", "fact:WorldStatus", "Status");
    shell.click(filter());
    shell.expect_words("Counts include all world notes.");
    shell.click("Filter Status: Missing");
    shell.press("escape escape");
    assert!(
        row_shown(&mut shell, "Mill Keeper") && !row_shown(&mut shell, "Old Mill"),
        "the filter keeps the notes with its status"
    );
    shell.click("Remove filter Status: Missing");
    assert!(
        row_shown(&mut shell, "Old Mill"),
        "the chip's press ends it"
    );
    shell.click("Search the world");
    shell.insert_text("crates");
    shell.settle();
    assert!(
        probe::names()
            .contains(&"Old Mill · The smugglers hide crates under the floor.".to_owned()),
        "the row shows the line that holds the match: {:?}",
        probe::names()
    );
    assert!(
        probe::names().iter().any(|name| {
            name.starts_with("Cellar · ")
                && name.contains("Place not found")
                && name.ends_with("Crates rot in the cellar.")
        }),
        "the fault stays beside the match: {:?}",
        probe::names()
    );
    assert_eq!(shell.selected_world_note(), Some(ferry));
    shell.press("enter");
    shell.settle();
    shell.expect_world_note(cellar, "Enter opens the first of many matches");
    shell.replace_in("Search the world", "Ferry");
    shell.settle();
    shell.expect_world_note(cellar, "typing alone leaves the note open");
    shell.press("enter");
    shell.settle();
    shell.expect_world_note(ferry, "Enter opens the only match");
    for group in ["Stories", "Types"] {
        group_by(&mut shell, group);
        assert!(row_shown(&mut shell, "Ferry"), "{group} has the search");
    }
    shell.update_app(|app| {
        app.world_page.at.search = "".into();
        let mut filter = splat::content::creature_filter::Filter::default();
        filter.toggle(
            splat::content::creature_filter::Facet::WorldStatus,
            "Missing",
        );
        app.world_page.set_filter(filter);
    });
    let ferry_row = format!("id:world-note-{}", ferry.as_u128() as u64);
    shell.settle();
    shell.expect_no_target(&ferry_row, "the filter hides the ferry");
    look_up(&mut shell, "Ferry");
    shell.click("Open in World");
    shell.expect_bounds(&ferry_row, "Open in World shows the note's row");
    assert!(
        shell.has_text(|text| text.contains("Filter widened to show Ferry")),
        "the page says the filter let the note in"
    );
}

#[test]
fn world_places_change_and_undo() {
    let mut shell = world("world-places", default_size());
    shell.world_entry(
        "Locations/Ashfall Keep.md",
        "location",
        "  aliases: [The Keep]\n",
    );
    let rook = shell.world_entry("NPCs/Rook Ambry.md", "npc", "  in: '[[The Keep]]'\n");
    let vell = shell.world_entry("NPCs/Vell Orrin.md", "npc", "  in: '[[The Keep]]'\n");
    shell.open_note(rook);
    let path = shell.campaign().path.join("NPCs/Rook Ambry.md");
    let original = std::fs::read(&path).unwrap();
    shell.choose_menu("Add field", "Stat block");
    shell.type_text("Guard");
    shell.click("Guard");
    assert!(read_note(&path).contains("splat_stat_block:"));
    shell.reload_index(None);
    shell.choose_menu("Add field", "Home base");
    shell.press("escape");
    shell.expect_unclipped("Undo change to Stat block");
    shell.show_note(vell);
    shell.expect_no_target(
        "Undo change to Stat block",
        "Rook's Undo shows on Rook only",
    );
    let vell_path = shell.campaign().path.join("NPCs/Vell Orrin.md");
    shell.choose_menu("Add field", "Stat block");
    shell.type_text("Guard");
    shell.click("Guard");
    shell.reload_index(None);
    let vell_changed = std::fs::read(&vell_path).unwrap();
    assert!(String::from_utf8_lossy(&vell_changed).contains("splat_stat_block:"));
    shell.show_note(rook);
    shell.expect_bounds("Guard", "Rook's stat block shows before the Undo");
    let before = shell.index_generation();
    shell.click_through(&["Recent actions", "Undo change to Stat block"]);
    shell.wait_until("the Undo's note loads again", |root| {
        root.app.lookup.index().map(|index| index.generation()) != before
    });
    assert_eq!(
        std::fs::read(&path).unwrap(),
        original,
        "Undo restores the bytes"
    );

    let watch = shell.world_entry("Organizations/City Watch.md", "organization", "");
    let watch_path = shell.campaign().path.join("Organizations/City Watch.md");
    let vacant = read_note(&watch_path).replacen("\n---\n", "\nsplat_leader: # vacant\n---\n", 1);
    std::fs::write(&watch_path, &vacant).unwrap();
    shell.reload_index(None);
    let watch_before = std::fs::read(&watch_path).unwrap();
    shell.open_note(watch);
    shell.choose_menu("Add field", "Leader");
    shell.type_text("Rook Ambry");
    shell.click("Rook Ambry");
    shell.reload_index(Some(watch));
    let led = read_note(&watch_path);
    assert!(
        led.contains("Rook Ambry") && led.contains(" # vacant\n"),
        "{led}"
    );
    shell.expect_unclipped("Change Leader");
    shell.click(Query::link("Rook Ambry"));
    assert_eq!(shell.selected_world_note(), Some(rook));
    assert_eq!(std::fs::read(&path).unwrap(), original);
    shell.scroll_into_view(Query::link("City Watch"));
    shell.expect_words("Leads");
    shell.click(Query::link("City Watch"));
    assert_eq!(shell.selected_world_note(), Some(watch));
    shell.click_through(&["Recent actions", "Undo change to Leader"]);
    assert_eq!(std::fs::read(&watch_path).unwrap(), watch_before);
    shell.show_note(rook);
    shell.expect_no_target("City Watch", "undoing Leader removed the reverse link");
    shell.choose_menu("Add field", "Relationships as text");
    shell.insert_text("Mentor of");
    shell.press("enter");
    shell.expect_contains("Give each relationship a name");
    assert_eq!(std::fs::read(&path).unwrap(), original);
    shell.insert_text(" [[Vell Orrin]]");
    shell.press("ctrl-s");
    shell.reload_index(Some(rook));
    shell.expect_unclipped("Change Relationships");
    // The note names Vell Orrin twice: with the word of the relationship, and in its Connections.
    let key = gpui::SharedString::from(format!("world-related-{vell}"));
    shell.click(Query::under((key, 0usize), "Vell Orrin"));
    assert_eq!(shell.selected_world_note(), Some(vell));
    assert_eq!(std::fs::read(&vell_path).unwrap(), vell_changed);

    // The file changes the order while a link has the keyboard. The link is its note, not its place.
    let bay = shell.world_entry("Locations/Bay.md", "location", "");
    let cove = shell.world_entry("Locations/Cove.md", "location", "");
    for folder in ["North", "South"] {
        shell.world_entry(&format!("{folder}/Twin.md"), "location", "");
    }
    let links = |links: &str| {
        format!("  connected_locations: [{links}]\n  relationships: ['Watches [[Twin]]']\n")
    };
    let isle = "Locations/Isle.md";
    let id = shell.world_entry(isle, "location", &links("'[[Cove]]', '[[Bay]]'"));
    shell.open_note(id);
    shell.click("Change Connected locations");
    shell.press("escape shift-tab");
    shell.expect_focus("Bay");
    shell.world_entry(isle, "location", &links("'[[Bay]]', '[[Cove]]'"));
    shell.reload_index(Some(id));
    shell.press("enter");
    assert_eq!(
        shell.selected_world_note(),
        Some(bay),
        "the link kept its note"
    );
    // Two notes have the name of a relationship. The link gives the choice.
    shell.show_note(id);
    shell.expect_contains("Several notes have this name");
    let fault = "2 matches · Relationship";
    shell.expect_contains(fault);
    assert!(
        shell
            .drawn_words()
            .iter()
            .any(|(line, _)| line.contains(fault)),
        "show the full match count and field in the World list"
    );
    shell.capture("world-link-choice");
    shell.click("Twin");
    let choices = shell.read_app(|app| app.world_page.reader.link_choices().len());
    assert_eq!(choices, 2, "both notes with the name");
    // The ring of a link holds the comma after it, and does not cross it.
    let two = "  relationships: ['Watches [[Cove]]', 'Trades with [[Bay]]']\n";
    shell.world_entry(isle, "location", two);
    shell.reload_index(Some(id));
    shell.show_note(id);
    shell.click("Change Relationships");
    shell.press("escape shift-tab shift-tab");
    let cove = gpui::SharedString::from(format!("world-related-{cove}"));
    shell.expect_focus(Query::under((cove, 0usize), "Cove"));
    shell.capture("world-link-comma");
    let ring = kit::probe::focused().unwrap().0;
    let words = shell.drawn_words().into_iter();
    let comma = words.filter(|(words, _)| words == ",");
    let comma = comma.map(|(_, at)| at).next().expect("a comma");
    assert!(
        ring.right() - comma.right() >= crate::gui::theme::XS,
        "{comma:?} in {ring:?}"
    );
}

/// The notes of a vault keep the order of its folders on the first visit. The DM's choice stays.
#[test]
fn a_vault_starts_with_its_folders() {
    const NAME: &str = "world-folders";
    let layout = |shell: &mut Shell| shell.read_app(|app| app.world_page.at.layout);
    let mut shell = Shell::new(NAME, Seed::Campaign);
    let campaign = shell.campaign().path;
    // With no World note, Splat looks once for each state of the index, not on each frame.
    shell.show_page(Page::World);
    shell.settle();
    let looks = |shell: &mut Shell| {
        shell.read_app(|app| {
            let generation = app.lookup.index().unwrap().generation();
            (generation, app.world_page.first_looks)
        })
    };
    let first = looks(&mut shell);
    assert!(first.1 > 0, "a campaign with no World note");
    for _ in 0..5 {
        shell.update_and_notify(|_| {});
        shell.settle();
    }
    assert_eq!(looks(&mut shell), first);
    for (path, words) in [
        ("NPCs/Ash.md", "A ferryman.\n"),
        ("NPCs/Bryn.md", "A smith.\n"),
        ("Places/Kaun.md", "A port.\n"),
        ("House rules.md", "No flanking.\n"),
    ] {
        let path = campaign.join(path);
        outside::create(path, words).unwrap();
    }
    shell.reload_index(None);
    shell.show_page(Page::World);
    shell.settle();
    assert_eq!(layout(&mut shell), Layout::Folders);
    for group in ["Campaign folder ", "NPCs/ ", "Places/ "] {
        shell.target_starting(Query::from(group).role(gpui::Role::Button));
    }
    assert!(row_shown(&mut shell, "Ash") && row_shown(&mut shell, "Kaun"));
    shell.capture("world-folders__01-first-visit__1200x800");
    shell.type_in("Search the world", "bryn");
    assert!(row_shown(&mut shell, "Bryn") && !row_shown(&mut shell, "Ash"));
    shell.click("Clear world search");
    group_by(&mut shell, "Places");
    let mut shell = shell.reopen(NAME);
    shell.show_page(Page::World);
    shell.settle();
    assert_eq!(layout(&mut shell), Layout::Places, "the DM chose it");
}

#[test]
fn world_long_lists_layout() {
    const KEEPERS: usize = 82;
    let sizes = harness::layouts("world-long-lists", Seed::Campaign, |shell| {
        let hill = shell.world_entry("Locations/Bell Hill.md", "location", "");
        let keepers = (1..=KEEPERS).map(|number| {
            shell.flat_note(
                &format!("NPCs/Keeper {number:02}.md"),
                "splat_type: npc\nsplat_in: '[[Bell Hill]]'",
                &format!("Guards the pier.\n\n- [ ] Where is chart {number:02}?\n"),
            )
        });
        let keepers = Vec::from_iter(keepers);
        let missing = (1..=KEEPERS).map(|n| format!("Find [[Missing {n:02}]].\n\n"));
        let words: String = missing.collect();
        shell.flat_note("Trail.md", "splat_type: lore", &words);
        shell.show_page(Page::World);
        shell.flat_note("The bell.md", "splat_type: storyline", "Who rings it?\n");
        shell.open_note(hill);
        // It is one list, so a group and the details move no other part of the page.
        let field = shell.expect_unclipped("id:world-search");
        let mut summaries = [0; 2];
        for (group, row) in [
            ("Types", "NPCs "),
            ("Folders", "NPCs/ "),
            ("Stories", "The bell · "),
            ("Places", "Bell Hill · "),
        ] {
            group_by(shell, group);
            shell.settle();
            let names = probe::names();
            assert!(names.iter().any(|name| name.starts_with(row)), "{names:?}");
            assert_eq!(shell.expect_unclipped("id:world-search"), field, "{group}");
            shell.capture_layout(&format!("world-list-{}", group.to_lowercase()));
            if group == "Stories" {
                // A story with no open task or reminder still says what it is about.
                for (step, count) in summaries.iter_mut().enumerate() {
                    shell.settle();
                    if step == 1 {
                        shell.capture_layout("world-journal-details");
                    }
                    let name = shell.target_starting(row);
                    let bounds = shell.expect_unclipped(name.as_str());
                    *count = shell
                        .drawn_words()
                        .into_iter()
                        .filter(|(_, at)| bounds.contains(&at.center()))
                        .map(|(line, _)| line.matches("Who rings it?").count())
                        .sum::<usize>();
                    assert_eq!(name.matches("Who rings it?").count(), *count, "{name}");
                    group_by(shell, "Show details");
                }
            }
        }
        if shell.has_target(GROUPS) {
            shell.click(GROUPS);
            shell.expect_unclipped(Query::menu("Show details"));
            shell.capture_layout("world-list-groups-menu");
            shell.press("escape");
        }
        let row = |id: &Uuid| format!("id:world-note-{}", id.as_u128() as u64);
        shell.right_click(&row(&hill));
        // The menu lies over other rows. A double click on its item does not open the row there.
        let item = Query::menu("Show only this place");
        let at = shell.expect_unclipped(item).center();
        shell.click_at_count(at, 1);
        let mut rows = keepers.iter().map(row);
        let below = rows
            .any(|row| shell.has_target(&row) && shell.expect_bounds(&row, "a row").contains(&at));
        assert!(below, "a row is under the item");
        shell.click_at_count(at, 2);
        shell.expect_world_note(hill, "a double click on an item of the menu");
        let inside = shell.whole_rows("world-note-");
        group_by(shell, "Show details");
        shell.expect_bounds(
            "Keeper 01 · NPC · Guards the pier.",
            "a row with its details",
        );
        assert_eq!(shell.expect_unclipped("id:world-search"), field, "details");
        assert!(
            shell.whole_rows("world-note-") < inside,
            "a second line each"
        );
        shell.capture_layout("world-list-details");
        group_by(shell, "Show details");
        shell.click("Show all places");
        shell.scroll_into_view("Show 24 more");
        shell.capture_layout("world-connections-rows");
        shell.click("Show 24 more");
        shell.scroll_into_view("Show 24 more");
        shell.click("Show 24 more");
        shell.scroll_into_view("Show 10 more");
        shell.click("Show 10 more");
        assert!(!shell.has_target("Show 10 more"), "every row shows");
        let rows = |shell: &mut Shell, prefix: &str| {
            let words = shell.visible_words();
            words.filter(|words| words.starts_with(prefix)).count()
        };
        shell.click_starting("Tasks and questions ·");
        shell.capture_layout("world-questions");
        let name = shell.expect_bounds(Query::link("Keeper 01"), "the note heads its questions");
        let words = shell.expect_bounds(Query::link("Where is chart 01?"), "a question");
        let answers = ["01", "02"].map(|chart| {
            let answer = format!("Answer Where is chart {chart}?");
            shell.expect_bounds(answer.as_str(), "an answer button")
        });
        assert!(name.bottom() <= words.top() && name.left() < words.left());
        let clear = words.right() < answers[0].left();
        assert!(clear, "the ring of {words:?} meets {:?}", answers[0]);
        assert!(answers[0].top() == words.top() && answers[0].right() == answers[1].right());
        let questions = rows(shell, "Where is chart");
        shell.click("Answer Where is chart 01?");
        shell.insert_text("On the dock");
        let path = shell.campaign().path.join("NPCs/Keeper 01.md");
        let changed = read_note(&path).replace("Where is chart 01?", "Who has the chart?");
        std::fs::write(&path, changed).unwrap();
        shell.reload_index(None);
        shell.settle();
        for control in [
            "Copy my draft",
            "Move answer to Where is chart 01?",
            "Your answer to Where is chart 01?",
            "Save answer to Where is chart 01?",
            "Discard answer to Where is chart 01?",
        ] {
            shell.expect_unclipped(control);
        }
        shell.capture_layout("world-question-recovery");
        let remaining = shell
            .visible_words()
            .filter(|line| line.starts_with("Where is chart") && line != "Where is chart 01?")
            .count();
        shell.click("Discard answer to Where is chart 01?");
        shell.type_in("Filter tasks and questions", "chart 12");
        shell.settle();
        assert!(shell.has_target("Where is chart 12?"));
        assert!(!shell.has_target("Where is chart 13?"));
        shell.click_starting("Things to check · ");
        let missing = rows(shell, "Missing ");
        // The views keep their place when the count comes. New stands at the end of the line.
        let views = shell.expect_unclipped("Canvases");
        let count = shell.text_bounds(|text| text.ends_with(" notes")).unwrap();
        assert!(count.left() > views.right(), "{count:?} after {views:?}");
        let end = shell.expect_unclipped("Page header").right();
        let new = shell.expect_unclipped("id:world-new-0").right();
        assert!((end - px(1.)..=end).contains(&new), "{new} at {end}");
        shell.capture_layout("world-suggestions");
        let start = shell.expect_unclipped("Repair Missing 01 in Trail.md");
        let scroll = |shell: &mut Shell, by| {
            let delta = gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(by)));
            shell.scroll(start.center(), delta, Default::default());
        };
        scroll(shell, -320.);
        shell.expect_contains("Notes to write · These links have no note.");
        shell.capture_layout("world-suggestions-reason");
        let deep = rows(shell, "Missing ");
        scroll(shell, 320.);
        assert_eq!(
            shell.expect_unclipped("Repair Missing 01 in Trail.md"),
            start
        );
        shell.expect_words(crate::world::page::PROBLEMS_INTRO);
        shell.expect_contains("Find Missing 01.");
        shell.click("New note for Missing 01");
        assert!(shell.read_app(|app| new_name(app) == "Missing 01"));
        shell.expect_contains("Notes/Missing 01.md");
        ([questions, missing, inside, remaining, deep], summaries)
    });
    let sizes = sizes.map(|(rows, summaries)| {
        assert_eq!(
            *summaries,
            [1, 1],
            "the Journal shows the summary once with details off and on"
        );
        *rows
    });
    let names = [
        "Tasks and questions",
        "Things to check",
        "The notes of a place",
        "Questions below an unfinished answer",
        "Things to check below the fixed reason",
    ];
    for (i, name) in names.into_iter().enumerate() {
        let views = sizes.map(|rows| rows[i]);
        assert!(
            views.minimum > 0
                && views.narrow > views.minimum
                && views.desktop >= views.compact
                && views.tall >= views.desktop
                && views.full_4k >= views.tall,
            "{name} shows more rows in a taller window: {views:?}"
        );
    }
}

fn change_check_note(shell: &mut Shell, path: &str, words: &str) {
    let campaign = shell.campaign();
    let before = shell.index_generation().unwrap();
    outside::write(campaign.path.join(path), words).unwrap();
    shell.update_app(|app| {
        app.lookup
            .files_written(crate::lookup::Changed::note(campaign.id, path))
    });
    shell.settle();
    shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        assert_eq!(
            index.changed_since(before),
            Some([index.at_path(path).unwrap()].as_slice())
        );
    });
}

#[test]
fn world_missing_link_repair() {
    let mut shell = world_over("world-link-repair", Seed::Campaign, default_size());
    use crate::gui::pages::sessions::tests::{new_session_on_page, note_words, session_file};
    new_session_on_page(&mut shell, "The crossing");
    let words = "Ask [[../Places/Old Ford#^ford|the keeper]].\n";
    shell.update_and_notify(|root| root.app.sessions.gv_note_set(words));
    shell.update_app(|app| app.sessions.flush());
    let file = crate::world::indexed_path(&shell.campaign().path, &session_file(&mut shell));
    shell.show_page(Page::World);
    // A task with only the id of a deleted note shows the id as its words too.
    let gone = uuid::Uuid::from_u128(9).to_string();
    let task = format!("- [ ] [[{gone}]]\n");
    shell.flat_note("Lore/Lost.md", "splat_type: lore", &task);
    shell.reload_index(None);
    shell.click_starting("Things to check · ");
    let shown = shell.texts().into_iter().filter(|(text, _)| *text == gone);
    assert_eq!(shown.count(), 2, "the missing name and its example");
    shell.click(&format!("Repair Places/Old Ford in {file}"));
    shell.expect_unclipped("Choose existing");
    shell.press("escape");
    assert_eq!(note_words(&mut shell), words);
    shell.update_and_notify(|root| root.app.sessions.gv_note_set("Ask at the ford.\n"));
    shell.update_app(|app| app.sessions.flush());
    shell.show_page(Page::World);
    let id = shell.flat_note("Notes/Trail.md", "splat_type: lore",
        "Meet the ferryman.\n\nAsk [[../Places/Old Ford#^ford|the keeper]].\n\nSee [[Places/Gate|the watch]].\n",
    );
    let campaign = shell.campaign().id;
    let path = shell.campaign().path.join("Notes/Trail.md");
    let target = shell.campaign().path.join("Places/Old Ford.md");
    let before = read_note(&path);
    shell.open_note(id);
    shell.click(Query::link("the keeper"));
    shell.expect_unclipped("Choose existing");
    shell.press("escape");
    shell.expect_no_target("Choose existing", "Escape leaves the placeholder");
    shell.update(move |root, window, cx| {
        let note = root.pages.world.jump.editor(campaign, id);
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
    assert_eq!(read_note(&path), before);
    shell.click("Create “Places/Old Ford” · Places/Old Ford.md");
    shell.settle();
    assert_eq!(read_note(&target), "# Old Ford\n");
    shell.expect_unclipped("Open to check #^ford");
    shell.press("ctrl-s");
    expect_disk(&path, &before, "keep block and label");
    shell.click(Query::link("the watch"));
    shell.press("ctrl-a");
    shell.type_text("Places/Gate#Guards");
    shell.click("Create “Places/Gate#Guards” · Places/Gate.md");
    shell.press("ctrl-s");
    assert_eq!(
        read_note(&path),
        before.replace("Places/Gate|", "Places/Gate#Guards|"),
        "keep the new heading and the original label"
    );
    for n in 1..=80 {
        shell.flat_note(
            &format!("Crew {n:02}.md"),
            "splat_type: lore",
            "Meet at [[Bell Pier]].\n",
        );
    }
    shell.reload_index(None);
    shell.click_starting("Things to check · ");
    let after = "Repair Bell Pier in Crew 07.md";
    shell.expect_no_target(after, "a missing link shows six of its notes");
    shell.click("Show 74 more notes with a link to Bell Pier");
    shell.expect_unclipped(after);
    // A second occurrence changes the order key, but the same notes still need repairs.
    let file = "Crew 01.md";
    let twice = read_note(shell.campaign().path.join(file)) + "\nReturn to [[Bell Pier]].\n";
    change_check_note(&mut shell, file, &twice);
    shell.expect_words("81 lines");
    shell.expect_unclipped(after);
    let last = "Repair Bell Pier in Crew 80.md";
    shell.expect_no_target(last, "only the notes near the view are drawn");
    let after = shell.expect_bounds(after, "the seventh note").center();
    let down = gpui::ScrollDelta::Lines(gpui::point(0.0, -10.0));
    let shown = shell.poll_until(40, |shell| {
        shell.scroll(after, down, Default::default());
        shell.has_target(last)
    });
    assert!(shown, "the wheel reaches the last note");
    shell.click(last);
    shell.expect_unclipped("Choose existing");
}

/// Keep a broad filter open across both a tick and a change to another file.
#[test]
fn world_checks_read_only_the_questions_on_screen() {
    use crate::content::work::{EntryWork, entry_work_done};
    use kit::key_list::take_visits;

    for count in [200, 2_000] {
        let mut shell = world_over("world-check-cost", Seed::Campaign, default_size());
        for n in 0..count {
            let name = if n == 0 { "Coast" } else { "Road" };
            let body = match n % 5 {
                0 => format!("- [ ] Visit the coast {n:04}.\n- [ ] Ask the keeper {n:04}."),
                1 => format!("## Open questions\n\n- Who owns the coast {n:04}?"),
                2 => format!("- [x] Patrol the coast {n:04}."),
                3 => format!("The old coast {n:04}.\n\nSee [[Lost {n:04}]]."),
                _ => format!("- Coast marker {n:04}."),
            };
            shell.flat_note(&format!("{name} {n:04}.md"), "splat_type: lore", &body);
        }
        shell.reload_index(None);
        let fifth = count / 5;
        let path = "Road 0003.md";
        let file = shell.campaign().path.join(path);
        let old = read_note(&file);
        let new = old.replace("old coast", "new coast");
        assert_ne!(old, new);
        let write = |s: &mut Shell, words: &str| change_check_note(s, path, words);
        let measure = |s: &mut Shell, step: &str, run: &dyn Fn(&mut Shell)| {
            s.settle();
            let searches = || entry_work_done()[EntryWork::SearchRow as usize];
            let before = searches();
            take_visits();
            run(s);
            s.settle();
            let ranked = searches() - before;
            let visits = take_visits();
            let rows = s.read(super::checks::row_count);
            let keys = s.read(|root| {
                root.pages.lists.measured_keys("world-checks")
                    + root.pages.lists.measured_keys("world-questions")
                    + root.pages.lists.measured_keys("world-resolved")
            });
            eprintln!(
                "World checks {count} {step}, {rows} rows, {keys} keys, {visits} visits, {ranked} ranked results"
            );
            assert!(rows >= fifth, "{step} needs a long list");
            assert!(visits <= 512, "{visits} row visits on {step} at {count}");
            assert_eq!(keys, 0, "{step} kept all the scroll keys for {count} notes");
            assert!(ranked <= 64, "{ranked} ranked results on {step} at {count}");
            rows
        };
        shell.click_starting("Things to check · ");
        shell.expect_unclipped("Repair Lost 0003 in Road 0003.md");
        let problems = shell.read(super::checks::row_count);
        let after = measure(&mut shell, "problems edit", &|s| write(s, &new));
        assert_eq!(after, problems);
        shell.click_starting("Tasks and questions ·");
        let rows = measure(&mut shell, "questions edit", &|s| write(s, &old));
        assert_eq!(rows, 2 * fifth);
        let rows = measure(&mut shell, "tick", &|s| {
            s.click("Resolve: Visit the coast 0000.")
        });
        assert_eq!(rows, 2 * fifth, "a second task keeps its note");
        shell.click("Filter tasks and questions");
        let rows = measure(&mut shell, "search", &|s| s.insert_text("coast"));
        assert_eq!(rows, 2 * fifth);
        shell.expect_unclipped("Resolve: Ask the keeper 0000.");
        shell.expect_unclipped("Resolve: Visit the coast 0005.");
        shell.expect_no_target(
            "Resolve: Ask the keeper 0005.",
            "only the other note's title matches",
        );
        let after = measure(&mut shell, "filtered edit", &|s| write(s, &new));
        assert_eq!(after, rows);
        let extra = format!("{new}\n- [ ] Map the coast.\n");
        let after = measure(&mut shell, "first task", &|s| write(s, &extra));
        assert_eq!(after, rows + 1);
        shell.expect_unclipped("Resolve: Map the coast.");
        let after = measure(&mut shell, "last task removed", &|s| write(s, &new));
        assert_eq!(after, rows);
        shell.expect_no_target("Resolve: Map the coast.", "that task left the filter");
        let after = measure(&mut shell, "filtered tick", &|s| {
            s.click("Resolve: Ask the keeper 0000.")
        });
        assert_eq!(after, rows - 1);
        shell.expect_focus(Query::link("Who owns the coast 0001?"));
        shell.click_starting("Resolved ");
        shell.expect_unclipped("Reopen: Ask the keeper 0000.");
        assert_eq!(shell.read(super::checks::row_count), fifth + 1);
        if count == 2_000 {
            shell.capture("world-check-cost__resolved__1200x800");
        }

        // Both task filters keep their own place through a visit to Things to check.
        let tasks = |s: &mut Shell| {
            s.texts()
                .into_iter()
                .filter(|(text, _)| text.starts_with("Patrol the coast"))
                .map(|(text, at)| (text, at.top()))
                .collect::<Vec<_>>()
        };
        let start = tasks(&mut shell);
        assert!(!start.is_empty());
        shell.scroll(
            gpui::point(px(900.), px(500.)),
            gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-251.))),
            Default::default(),
        );
        let scrolled = tasks(&mut shell);
        assert!(!scrolled.is_empty() && scrolled != start);
        shell.click_starting("Open ");
        shell.expect_unclipped("Resolve: Visit the coast 0005.");
        shell.click_starting("Things to check · ");
        shell.expect_unclipped("Repair Lost 0003 in Road 0003.md");
        shell.click_starting("Tasks and questions ·");
        shell.expect_unclipped("Resolve: Visit the coast 0005.");
        shell.click_starting("Resolved ");
        assert_eq!(tasks(&mut shell), scrolled, "the resolved filter's place");

        // A sync moves one note's only task. Try both the whole list and a broad filter.
        if count == 200 {
            shell.replace_in("Filter tasks and questions", "");
        }
        let path = "Road 0052.md";
        let checked = read_note(shell.campaign().path.join(path));
        let open = checked.replace("- [x]", "- [ ]");
        assert_ne!(open, checked);
        let top = |s: &mut Shell, below| s.read(|root| super::checks::note_group(root, below));
        for (here, other, changed, next) in [
            ("Resolved ", "Open ", &open, "Road 0057"),
            ("Open ", "Resolved ", &checked, "Road 0055"),
        ] {
            shell.click_starting(here);
            shell.read(|root| super::checks::scroll_to_task(root, path));
            shell.settle();
            let (_, names, within) = top(&mut shell, 0);
            assert_eq!(names, ["Road 0052"], "before leaving {here}");
            assert!(within > px(0.), "partway into the note");
            assert_eq!(top(&mut shell, 1).1, [next]);
            shell.click_starting(other);
            change_check_note(&mut shell, path, changed);
            measure(&mut shell, here.trim(), &|s| s.click_starting(here));
            let (_, names, within) = top(&mut shell, 0);
            assert_eq!(names, [next], "the following note in {here}");
            assert_eq!(within, px(0.), "start of the new row in {here}");
            if count == 2_000 {
                let name = here.trim().to_lowercase();
                shell.capture_step(&format!("world-check-cost__{name}-return"));
            }
        }
    }
}

/// A note can be in two lists of Things to check. Each list keeps its own place.
#[test]
fn things_to_check_keep_the_place_in_the_second_list() {
    let mut shell = world("world-checks-place", default_size());
    for n in 1..=240 {
        let path = format!("Loners/Loner {n:03}.md");
        shell.flat_note(&path, "splat_type: lore", "- One line.\n");
    }
    shell.reload_index(None);
    shell.click_starting("Things to check · ");
    let size = shell.size();
    let pane = gpui::point(size.width * 0.75, size.height * 0.6);
    let down = |shell: &mut Shell, rows: f32| {
        let by = gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-rows)));
        shell.scroll(pane, by, Default::default());
    };
    let regroup = |shell: &mut Shell, section: &str, label: &str| {
        use super::checks::note_group;
        use kit::key_list::take_visits;

        let top = |s: &mut Shell| s.read(|root| note_group(root, 0));
        let middle = shell.poll_until(60, |s| {
            down(s, 47.);
            let (title, notes, within) = top(s);
            title == section
                && within > px(0.)
                && notes.len() == 6
                && notes[0].as_str() >= "Loner 048"
                && notes[0].as_str() < "Loner 096"
        });
        assert!(middle, "scroll partway into {section}");
        let reason = format!("{section} · ");
        shell.expect_contains(&reason);
        let old = top(shell);
        shell.click_starting("Tasks and questions ·");
        shell.click_starting("Things to check · ");
        assert_eq!(top(shell), old, "same first note and offset after a visit");
        shell.expect_contains(&reason);
        let kept = |s: &mut Shell| {
            let (title, notes, within) = top(s);
            assert_eq!(title, section);
            assert!(
                notes.contains(&old.1[3]),
                "{section} lost {:?} in {notes:?}",
                old.1[3]
            );
            assert_eq!(within, old.2, "same height in {section}");
        };
        let replacement = if section == "No summary" {
            "A short note."
        } else {
            "- See [[Loner 240]]."
        };
        let path = "Loners/Loner 001.md";
        let original = read_note(shell.campaign().path.join(path));
        let fixed = original.replace("- One line.", replacement);
        assert_ne!(fixed, original);
        for words in [&fixed, &original, &fixed, &original] {
            take_visits();
            change_check_note(shell, path, words);
            let visits = take_visits();
            eprintln!("{section} after a change above the view, {visits} visits");
            kept(shell);
            let notes = top(shell).1;
            if words == &fixed {
                assert_eq!(
                    notes.get(..5),
                    Some(&old.1[1..]),
                    "five notes stay together"
                );
            } else {
                assert_eq!(notes, old.1, "the old group returns");
            }
            assert!(
                (1..=384).contains(&visits),
                "{visits} visits for one change"
            );
        }
        assert_eq!(top(shell), old, "no drift after restoring the note");

        // Fix the first note of the row in Splat, then undo the edit in its text.
        let path = format!("Loners/{}.md", old.1[0]);
        let id = splat::character::stable_id(&path);
        let file = shell.campaign().path.join(&path);
        let original = read_note(&file);
        let open = |s: &mut Shell| {
            s.show_note(id);
            s.click("Text");
        };
        open(shell);
        shell.press("ctrl-a");
        shell.insert_text(replacement);
        shell.press("ctrl-s");
        shell.click_starting("Things to check · ");
        kept(shell);
        assert!(!top(shell).1.contains(&old.1[0]));
        shell.capture_step(&format!("world-check-groups__{label}"));
        open(shell);
        shell.press("ctrl-z ctrl-s");
        shell.click_starting("Things to check · ");
        assert_eq!(read_note(&file), original, "Undo restored the note");
        assert_eq!(top(shell), old, "Undo restored the row");

        // A sync can take the whole row out at once and regroup the one below.
        let next = shell.read(|root| note_group(root, 1)).1;
        let folder = shell.campaign().path.join("Loners");
        let files = old
            .1
            .iter()
            .map(String::as_str)
            .chain(["Loner 001"])
            .map(|name| {
                let path = folder.join(format!("{name}.md"));
                let text = read_note(&path);
                outside::write(&path, text.replace("- One line.", replacement)).unwrap();
                (path, text)
            })
            .collect::<Vec<_>>();
        shell.reload_index(None);
        let (title, notes, within) = top(shell);
        assert_eq!(title, section);
        assert!(
            notes.contains(&next[3]),
            "the following row takes its place"
        );
        assert_eq!(within, px(0.), "a new row starts at its top");
        for (path, text) in files {
            outside::write(path, text).unwrap();
        }
        shell.reload_index(None);
        shell.settle();

        // A batch edit can leave exactly three of the old six notes in each row.
        let campaign = shell.campaign().path;
        let files = ["001", "002", "003"].map(|n| {
            let file = format!("Loners/Loner {n}.md");
            let text = read_note(campaign.join(&file));
            let fixed = text.replace("- One line.", replacement);
            (file, text, fixed)
        });
        let batch = |s: &mut Shell, fix: bool| {
            for (file, text, fixed) in &files {
                outside::write(campaign.join(file), if fix { fixed } else { text }).unwrap();
            }
            s.reload_index(None);
            s.settle();
        };
        down(shell, 11.);
        let before = top(shell);
        assert!(before.2 > px(0.) && before.1.len() == 6);
        batch(shell, true);
        let half = top(shell);
        shell.expect_contains(&reason);
        assert_eq!(half.1.get(..3), Some(&before.1[3..]));
        assert_eq!(half.2, before.2);
        batch(shell, false);
        assert_eq!(top(shell), before, "removing and restoring three notes");

        // Scroll to another group and make the same round trip in reverse.
        batch(shell, true);
        down(shell, 107.);
        let moved = top(shell);
        assert!(moved.1 != half.1 && moved.1.len() == 6);
        batch(shell, false);
        let added = top(shell);
        assert_eq!(added.1.get(3..), Some(&moved.1[..3]));
        assert_eq!(added.2, moved.2);
        batch(shell, true);
        assert_eq!(top(shell), moved, "adding and removing three notes");
        batch(shell, false);

        // A change during a visit to the task list gives this row a new key.
        let left = top(shell);
        assert!(left.1.len() == 6 && left.2 > px(0.));
        let (path, text, fixed) = &files[0];
        shell.click_starting("Tasks and questions ·");
        shell.expect_unclipped("Resolve: Visit the pier.");
        change_check_note(shell, path, fixed);
        take_visits();
        shell.click_starting("Things to check · ");
        let visits = take_visits();
        let back = top(shell);
        eprintln!("{section} on return, {visits} visits");
        assert!((1..=384).contains(&visits), "{visits} visits on return");
        assert_eq!(back.0, section);
        assert_eq!(back.1.get(..5), Some(&left.1[1..]));
        assert_eq!(back.2, left.2);
        shell.expect_contains(&reason);
        shell.capture_step(&format!("world-check-return__{label}"));
        change_check_note(shell, path, text);
        assert_eq!(top(shell), left, "back at the group the DM scrolled to");
    };
    let head = |shell: &mut Shell| shell.text_bounds(|text| text == "Nothing points here");
    let second = shell.poll_until(80, |shell| {
        down(shell, 200.);
        head(shell).is_some()
    });
    assert!(second, "the second list comes into view");
    let gone = shell.poll_until(20, |shell| {
        down(shell, 100.);
        head(shell).is_none()
    });
    assert!(gone, "the names of the second list fill the view");
    let names = |shell: &mut Shell| {
        let names = shell.texts().into_iter();
        let names =
            names.filter(|(words, at)| words.starts_with("Loner ") && at.left() > size.width / 2.);
        names
            .map(|(words, at)| (words, at.top()))
            .collect::<Vec<_>>()
    };
    let before = names(&mut shell);
    assert!(before.len() > 6, "{before:?}");
    shell.flat_note(
        "Zed.md",
        "splat_type: lore",
        "Ask at [[Lost Pier]].\n\n- [ ] Visit the pier.\n",
    );
    shell.reload_index(None);
    assert_eq!(names(&mut shell), before, "a new note keeps the place");
    // The first list has the same names, so the head above them says which list this is.
    down(&mut shell, -100.);
    assert!(
        head(&mut shell).is_some(),
        "the view is still in the second list"
    );
    regroup(&mut shell, "Nothing points here", "unlinked");
    let first = shell.poll_until(80, |s| {
        down(s, -200.);
        s.shows_text("No summary")
    });
    assert!(first, "the first list comes back into view");
    regroup(&mut shell, "No summary", "summary");
}

#[test]
fn world_facts_questions_tick_and_undo() {
    let mut shell = world("world-facts", default_size());
    let horn = shell.flat_note("Lore/Horn Rings.md", "splat_type: lore\nsplat_in: ''\nsplat_status: ''\nsplat_part_of: []",
        "Tieflings wear one ring on their horns for each kept ancestor.\n\n- [ ] Can a horn ring be sold?\n- [ ] Who chooses the ring?\n- [ ] Draw the ring.\n- [x] A horn ring marks an ancestor.\n",
    );
    shell.reload_index(Some(horn));
    shell.show_page(Page::Library);
    shell.show_page(Page::World);
    shell.show_note(horn);
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text("Typed before the tick.");
    shell.click_starting("Tasks and questions ·");
    assert!(
        read_note(shell.campaign().path.join("Lore/Horn Rings.md"))
            .ends_with("Typed before the tick."),
        "leaving the note saved its words"
    );
    assert_eq!(
        shell.read_app(|app| app.world_page.at.view),
        View::Questions
    );
    let question = "Resolve: Can a horn ring be sold?";
    shell.expect_unclipped("Answer Can a horn ring be sold?");
    shell.expect_unclipped("Resolve: Draw the ring.");
    shell.expect_no_target("Answer Draw the ring.", "a task asks nothing");
    shell.expect_bounds(question, "the question has its tick box");
    let path = shell.campaign().path.join("Lore/Horn Rings.md");
    let open = read_note(&path);
    assert_eq!(shell.library_text("Lore/Horn Rings.md"), open);
    shell.click(Query::link("Can a horn ring be sold?"));
    shell.settle();
    let campaign = shell.campaign().id;
    let read = shell.update(|root, _, cx| root.pages.world.jump.editor(campaign, horn).read(cx));
    let start = read.words.find("- [ ] Can a horn ring").unwrap();
    assert!(
        (start..=start + 6).contains(&read.caret()),
        "the question opens at its own task"
    );
    shell.press("alt-left");
    assert_eq!(
        shell.read_app(|app| app.world_page.at.view),
        View::Questions
    );
    let at = shell.expect_unclipped(question).center();
    shell.click_at_count(at, 1);
    assert_eq!(
        read_note(&path),
        open.replacen(
            "- [ ] Can a horn ring be sold?",
            "- [x] Can a horn ring be sold?",
            1
        ),
        "the box ticks that line of its note"
    );
    assert_eq!(
        shell.library_text("Lore/Horn Rings.md"),
        read_note(&path),
        "Library missed the tick"
    );
    shell.reload_index(None);
    shell.expect_focus(Query::link("Who chooses the ring?"));
    let ticked = read_note(&path);
    let next = shell.expect_unclipped("Resolve: Who chooses the ring?");
    assert!(next.contains(&at), "{next:?} is not at {at:?}");
    shell.click_at_count(at, 2);
    assert_eq!(read_note(&path), ticked, "a double click ticks one line");
    shell.press("ctrl-n");
    shell.expect_focus("Name");
    shell.press("ctrl-z");
    assert_eq!(read_note(&path), ticked, "the form covers the question");
    shell.expect_contains("Press again to undo.");
    shell.press("escape");
    shell.click_starting("Tasks and questions ·");
    shell.click_starting("Resolved ");
    shell.expect_unclipped("Reopen: Can a horn ring be sold?");
    shell.click("Recent actions");
    shell.click_starting("Undo tick “Can a horn ring be sold?”");
    expect_disk(&path, &open, "Undo tick");
    assert_eq!(
        shell.library_text("Lore/Horn Rings.md"),
        open,
        "Library missed Undo tick"
    );
    // The same for the questions that the note shows above its text.
    shell.reload_index(None);
    shell.show_note(horn);
    shell.click("Answer questions (2)");
    let at = shell.expect_unclipped(question).center();
    shell.click_at_count(at, 1);
    assert_eq!(read_note(&path), ticked, "the box of the note's own list");
    shell.reload_index(None);
    let next = shell.expect_unclipped("Resolve: Who chooses the ring?");
    assert!(next.contains(&at), "{next:?} is not at {at:?}");
    shell.click_at_count(at, 2);
    let after = read_note(&path);
    assert_eq!(after, ticked, "a double click ticks one line of the note");
    shell.show_page(Page::Library);
    assert_eq!(shell.library_text("Lore/Horn Rings.md"), ticked);

    // A plain note can keep its questions when its properties cannot be read.
    let path = shell.campaign().path.join("Charts.md");
    let body = "- [ ] Who drew the chart?\n- [x] Check the chart.\n";
    let broken = format!("---\ntags: [harbour\n---\n{body}");
    std::fs::write(&path, &broken).unwrap();
    shell.show_page(Page::World);
    shell.open_note(crate::world::note_id("Charts.md"));
    shell.screen_reader();
    shell.resize(960., 640.);
    shell.click("Answer questions (1)");
    let question = "Resolve: Who drew the chart?";
    shell.press("tab");
    shell.expect_accessible_focus(question);
    shell.capture_step("world-facts__keyboard");
    shell.press("space enter");
    expect_disk(&path, &broken, "the keyboard cannot change a blocked task");
    let blocked = |shell: &mut Shell, name: &str, state: &str, view: &str| {
        let at = shell.expect_unclipped(name);
        shell.expect_accessible_toggle("CheckBox", name, state);
        let check = shell.accessible("CheckBox", name);
        let why = check["description"].as_str().unwrap();
        assert!(
            why.contains("Charts.md") && why.contains("properties"),
            "{why}"
        );
        assert!(
            why.contains("Line 2 opens a list with [ that never closes. Add ] at its end."),
            "{why}"
        );
        shell.hint_at(at.center(), "Fix them in Obsidian.");
        shell.capture_step(&format!("world-facts__{view}"));
        shell.click(name);
        expect_disk(&path, &broken, "a blocked task cannot change the note");
    };
    blocked(&mut shell, question, "False", "reader");
    shell.expect_no_target("Answer Who drew the chart?", "the question must wait");
    shell.click_starting("Tasks and questions ·");
    shell.click_starting("Open ");
    shell.type_in("Filter tasks and questions", "chart");
    blocked(&mut shell, question, "False", "open");
    shell.expect_no_target("Answer Who drew the chart?", "the list must wait too");
    shell.click_starting("Resolved ");
    blocked(&mut shell, "Reopen: Check the chart.", "True", "resolved");
    std::fs::write(&path, body).unwrap();
    shell.reload_index(None);
    shell.click_starting("Open ");
    shell.expect_unclipped("Answer Who drew the chart?");
    shell.click(question);
    expect_disk(
        &path,
        &body.replace("[ ]", "[x]"),
        "the repair releases the task",
    );
}

#[test]
fn world_held_npc_row_discard_and_undo() {
    let mut shell = world("world-held-npc", default_size());
    let mut wren = None;
    for name in ["Wren", "Oskar", "Ilsa"] {
        let id = shell.world_entry(&format!("People/{name}.md"), "npc", "");
        wren.get_or_insert(id);
    }
    shell.reload_index(wren);
    shell.click_through(&["New ▾", "Generate NPC"]);
    let name = shell
        .read_app(|app| app.world_page.held_npc().map(str::to_owned))
        .expect("a held NPC");
    let row = format!("Unsaved NPC {name}");
    shell.click_starting("Wren · ");
    shell.expect_bounds(&row, "the held NPC keeps its row");
    shell.expect_no_target("Save NPC", "the note took the pane");
    shell.click_through(&["New ▾", "Generate NPC"]);
    shell.expect_words("Save or discard this NPC to generate another.");
    assert_eq!(
        shell.read_app(|app| app.world_page.held_npc().map(str::to_owned)),
        Some(name.clone())
    );
    shell.click("Discard");
    assert!(shell.read_app(|app| app.world_page.held_npc().is_none()));
    let undo = format!("Undo discard of {name}");
    shell.click(&undo);
    assert_eq!(
        shell.read_app(|app| app.world_page.held_npc().map(str::to_owned)),
        Some(name),
        "Undo brings the same NPC back"
    );
    shell.replace_in("NPC name", "Wren");
    shell.settle();
    assert!(
        shell.has_text(|text| text.contains("Wren.md already exists")),
        "a known clash appears while typing"
    );
    shell.press("enter");
    assert_eq!(
        shell.read_app(|app| app.world_page.held_npc().map(str::to_owned)),
        Some("Wren".to_owned()),
        "a name clash keeps the NPC"
    );
    let held = |shell: &mut Shell| {
        shell
            .read_app(|app| app.world_page.card().map(|card| card.current().npc.clone()))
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
    shell.click_starting("Unsaved NPC");
    shell.click(kit::npc_card::UNDO_REROLL);
    assert_eq!(held(&mut shell), before, "the link keeps the previous Want");
    shell.replace_in("NPC name", "Wren Hallow");
    let saved = held(&mut shell);
    shell.press("ctrl-s");
    assert!(
        shell.campaign().path.join("People/Wren Hallow.md").exists(),
        "Save NPC writes the DM's name"
    );
    shell.settle();
    let undo = "Undo create Wren Hallow";
    shell.expect_unclipped(undo);
    shell.click(undo);
    assert!(!shell.campaign().path.join("People/Wren Hallow.md").exists());
    assert_eq!(held(&mut shell), saved);
    shell.expect_no_target(undo, "one Undo restores the card");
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
    shell.click_through(&["Recent actions", undo]);
    assert_eq!(
        std::fs::read(&wren).ok(),
        Some(written),
        "World needs room to restore Wren"
    );
    assert_eq!(held(&mut shell), newer);
    shell.click("Close Lookup");
    shell.click("Save NPC");
    shell.show_note(wren_id);
    shell.click(undo);
    assert!(!wren.exists(), "saving the newer card frees World’s slot");
    assert_eq!(held(&mut shell), saved, "retry restores Wren’s edited card");
}

#[test]
fn world_edit_round_trip() {
    let mut shell = world("world-edit-round-trip", default_size());
    shell.click_starting("Setting · ");
    let setting = shell.campaign().path.join("Setting.md");
    let edited = "# Setting\n\nThe cold war ended this morning.\n";
    std::fs::write(&setting, edited).unwrap();
    shell.reload_index(None);
    let id = note_id(&mut shell, "Setting");
    assert_eq!(shell.selected_world_note(), Some(id));
    expect_disk(&setting, edited, "reading writes nothing");
    shell.update_app(|app| app.world_page.reader.texts().check_next_poll());
    shell.expect_contains("The cold war ended this morning.");
    shell.click_through(&["New ▾", "Note…"]);
    shell.type_text("Ashfall Faction");
    shell.click("Type (optional)");
    shell.type_text("city/town");
    shell.expect_contains("“city/town” cannot be a type.");
    shell.press("ctrl-a");
    shell.type_text(" Faction ");
    shell.press("enter");
    let path = shell.campaign().path.join("Factions/Ashfall Faction.md");
    assert!(
        read_note(&path).contains("type: faction"),
        "New Note takes an optional World type"
    );
    shell.reload_index(None);
    let faction = note_id(&mut shell, "Ashfall Faction");
    assert_eq!(shell.selected_world_note(), Some(faction));
    assert!(
        shell.update(|root, window, cx| root
            .pages
            .world
            .jump
            .writing(window, cx)
            .is_some_and(|(_, id)| id == faction)),
        "The new note takes the keyboard"
    );
    shell.choose_menu("Add field", "Status");
    let new_status_width = shell.expect_unclipped("Status").size.width;
    let editing = |shell: &mut Shell| {
        shell.read_app(|app| app.world_page.reader.open_fields().next().is_some())
    };
    assert!(editing(&mut shell));
    shell.type_text("ready");
    shell.press("ctrl-s");
    assert!(
        read_note(&path).contains("ready"),
        "Ctrl+S saves the status"
    );
    shell.reload_index(None);
    assert!(!editing(&mut shell));
    shell.type_in("Add to Log", "A waiting line");
    // The keyboard goes back to the line that the DM was writing.
    for (key, line) in [
        ("escape", "A waiting line!"),
        ("ctrl-s", "A waiting line!!"),
    ] {
        shell.click("Change Status");
        shell.press(key);
        assert!(!editing(&mut shell), "{key} closes a clean field");
        shell.type_text("!");
        shell.press("ctrl-a ctrl-c end");
        assert_eq!(shell.clipboard_text().as_deref(), Some(line), "{key}");
    }
    shell.expect_unclipped("Undo change to Status");
    shell.click("Change Status");
    shell.press("end");
    shell.type_text(" ");
    shell.reload_index(None);
    shell.type_text("now");
    shell.click("Log line for Ashfall Faction");
    let saved = read_note(&path);
    assert!(saved.contains("ready now") && !saved.contains("A waiting line"));
    shell.reload_index(None);
    assert!(!editing(&mut shell));
    let undo_status = "Undo change to Status";
    shell.expect_unclipped(undo_status);
    shell.click("Change Status");
    shell.press("end");
    shell.type_text(" later");
    shell.settle();
    let while_typing = shell.has_target(undo_status);
    let baseline = read_note(&path);
    let outside = baseline.replace("ready now", "fled");
    std::fs::write(&path, &outside).unwrap();
    shell.reload_index(None);
    shell.press("ctrl-s");
    shell.expect_bounds("Use disk version", "a disk edit waits for the DM's choice");
    assert_eq!(
        shell.expect_unclipped("Status").size.width,
        new_status_width,
        "the conflict gives the longer draft the full field again"
    );
    shell.capture("world-edit-round-trip__01-other-value__1200x800");
    expect_disk(&path, &outside, "nothing written");
    let outside = outside.replace("fled", "returned");
    std::fs::write(&path, &outside).unwrap();
    shell.click("Use disk version");
    shell.settle();
    assert!(
        editing(&mut shell),
        "the field changed again before the choice"
    );
    shell.expect_contains("The file now has “returned” for Status.");
    shell.expect_unclipped("Use disk version");
    shell.capture("world-edit-round-trip__02-new-value__1200x800");
    assert!(!while_typing, "the draft superseded the saved Status");
    shell.expect_no_target(
        undo_status,
        "the conflict shows only the two current values",
    );
    shell.click("Recent actions");
    shell.expect_unclipped(undo_status);
    shell.press("escape");
    shell.click("Use disk version");
    expect_disk(&path, &outside, "Reload writes nothing");
    assert!(!shell.has_target("Use disk version"));
    let undo = "Undo discard of Status";
    shell.reload_index(Some(faction));
    shell.choose_menu("Add field", "Place");
    shell.press("escape");
    shell.expect_unclipped(undo);
    shell.click(undo);
    assert!(shell.read_app(|app| {
        app.world_page.reader.field_words(InlineField::Status) == Some("ready now later")
    }));
    shell.press("ctrl-s");
    shell.click("Overwrite with my draft");
    assert!(read_note(&path).contains("ready now later"));
    shell.reload_index(None);
    shell.type_in("Change Status", "gone");
    std::fs::remove_file(&path).unwrap();
    shell.press("ctrl-s");
    assert!(!path.exists(), "Ctrl+S makes no file where the note went");
    assert!(shell.read_app(|app| {
        app.world_page.reader.field_words(InlineField::Status) == Some("gone")
    }));
}

#[test]
fn world_fields_are_written_in_place() {
    for lookup in [false, true] {
        let shell = &mut world_over("world-fields", Seed::Campaign, default_size());
        let reed = shell.flat_note("NPCs/Reed.md", "splat_type: npc", "On the bridge.\n");
        let story = shell.flat_note(
            "Storylines/The seal.md",
            "splat_type: storyline\nsplat_status: Pursuing",
            "",
        );
        let mill = shell.flat_note("Locations/Old mill.md", "splat_type: location", "");
        let watch = shell.flat_note(
            "Organizations/Bridge Watch.md",
            "splat_type: organization\nsplat_leader: '[[Reed]]'",
            "The watch keeps the bridge safe.\n",
        );
        shell.reload_index(Some(watch));
        let open = |shell: &mut Shell, id| {
            if lookup {
                shell.update_and_notify(|root| root.app.lookup.open_id(id));
            } else {
                shell.show_note(id);
            }
        };
        // The disk is checked before this: a menu that opens can save the words too.
        let edit = |shell: &mut Shell| {
            if lookup {
                shell.edit_fields();
            }
        };
        let root = shell.campaign().path;
        let file = root.join("NPCs/Reed.md");
        open(shell, reed);
        edit(shell);
        shell.click("Add field");
        shell.press("v enter escape enter v enter");
        shell.expect_unclipped(Query::menu("Partially revealed"));
        shell.expect_no_target("Other…", "Visibility has no other words");
        shell.press("down enter");
        shell.reload_index(None);
        assert!(read_note(&file).contains("splat_visibility: Known to party"));
        shell.expect_words("Known to party");
        shell.choose_menu("Change Visibility", "Clear value");
        shell.reload_index(None);
        let cleared = read_note(&file);
        assert!(!cleared.contains("Known to party"), "{cleared}");
        shell.expect_no_target("Change Visibility", "an empty value is not in the line");
        shell.choose_menu("Add field", "Edit text fields");
        shell.type_text("Boatman");
        shell.press("tab");
        shell.type_text("Elf");
        shell.press("ctrl-s");
        let saved = read_note(&file);
        for line in ["splat_occupation: Boatman", "splat_species: Elf"] {
            assert!(saved.contains(line), "{saved}");
        }
        shell.reload_index(None);
        // Escape anywhere in the form closes the form, and only the form.
        shell.choose_menu("Add field", "Edit text fields");
        shell.click("Portrait");
        shell.press("tab escape");
        let form = |shell: &mut Shell| {
            shell.read_app(|app| app.world_page.reader.form || app.lookup.reader.form)
        };
        assert!(!form(shell), "Escape closes the form");
        let done = ["id:world-fields-done", "id:lookup-world-fields-done"][usize::from(lookup)];
        shell.expect_no_target(done, "the form shows no more");
        shell.press("enter");
        shell.expect_unclipped(Query::menu("Edit text fields"));
        shell.press("enter");
        shell.replace_in("Occupation", "Pilot");
        std::fs::write(&file, saved.replace("Boatman", "Sailor")).unwrap();
        shell.replace_in("Species", "Halflng");
        shell.press("left left");
        let timer = |shell: &mut Shell| {
            shell.update_and_notify(|root| {
                let reader = if lookup {
                    &mut root.app.lookup.reader
                } else {
                    &mut root.app.world_page.reader
                };
                reader.save_fields_due(reader.next_field_save().unwrap());
            });
            shell.settle();
        };
        timer(shell);
        shell.insert_text("i");
        assert!(read_note(&file).contains("splat_occupation: Sailor"));
        shell.click("Overwrite with my draft");
        shell.click("Portrait");
        shell.press("tab enter");
        shell.expect_no_target("Done", "Tab reaches Done, and Enter closes the form");
        let saved = read_note(&file);
        for line in ["splat_occupation: Pilot", "splat_species: Halfling"] {
            assert!(
                saved.contains(line),
                "the timer left the caret in place: {saved}"
            );
        }
        edit(shell);

        // An Undo of letters that goes back over a timed save changes its act, and adds none.
        shell.reload_index(None);
        let pilot = read_note(&file);
        let acts = |shell: &mut Shell| {
            shell.read_app(|app| {
                let readers = [&app.world_page.reader, &app.lookup.reader];
                readers[usize::from(lookup)].acts.newest_first().count()
            })
        };
        shell.click("Change Occupation");
        shell.press("end");
        shell.type_text("s");
        shell.press("left right");
        let typed = [
            (&[" cra"][..], "ft", "Pilots"),
            (&[" to", "o"], "ls", "Pilot"),
        ];
        for (saves, more, back) in typed {
            for typed in saves {
                shell.type_text(typed);
                timer(shell);
            }
            shell.type_text(more);
            shell.press("ctrl-z");
            // Back at the words before a save, the file follows at once.
            if back == "Pilots" {
                timer(shell);
            }
            let saved = read_note(&file);
            let line = format!("splat_occupation: {back}\n");
            assert!(saved.contains(&line), "{saved}");
            if back == "Pilots" {
                shell.press("ctrl-z");
                expect_disk(
                    &file,
                    &pilot,
                    "one act has the save and the Undo of letters",
                );
            }
        }
        expect_disk(&file, &pilot, "the letters went back to the first value");
        assert_eq!(acts(shell), 0, "so there is no act");
        shell.press("enter ctrl-z");
        let before = pilot.replace("Pilot", "Sailor");
        expect_disk(&file, &before, "the step before the letters goes back");
        shell.press("ctrl-shift-z");
        expect_disk(&file, &pilot, "and comes again");

        // A press beside a field saves it and lands, and the keyboard comes back to the value.
        shell.reload_index(None);
        shell.click("Change Occupation");
        shell.type_text("Ferryman");
        shell.click("Change Species");
        assert!(read_note(&file).contains("splat_occupation: Ferryman"));
        shell.expect_no_target("Occupation", "a saved field closes");
        shell.type_text("Human");
        shell.press("enter enter");
        shell.expect_unclipped("Species");
        shell.type_text("Dwarf");
        open(shell, story);
        let saved = read_note(&file);
        assert!(saved.contains("splat_species: Dwarf"), "{saved}");
        edit(shell);

        // The word that a note has already changes nothing, also when its case differs.
        let story_file = root.join("Storylines/The seal.md");
        let before = read_note(&story_file);
        shell.choose_menu("Add field", "Priority");
        shell.expect_no_target("Clear value", "there is no value to clear");
        shell.click(Query::menu("Urgent"));
        let urgent = read_note(&story_file);
        assert!(urgent.contains("splat_priority: urgent"), "{urgent}");
        shell.reload_index(Some(story));
        shell.choose_menu("Change Party status", "Pursuing");
        expect_disk(&story_file, &urgent, "the checked word writes nothing");
        shell.click("Undo change to Priority");
        expect_disk(&story_file, &before, "and the Undo before it stays");
        shell.reload_index(Some(story));
        shell.choose_menu("Change Party status", "Clear value");
        let cleared = read_note(&story_file);
        assert!(!cleared.contains("Pursuing"), "{cleared}");
        std::fs::write(&story_file, before.replace("Pursuing", "Lost")).unwrap();
        shell.click("Undo change to Party status");
        let why = "The property “Party status” changed.";
        assert!(shell.has_text(|words| words.contains(why)));
        std::fs::write(&story_file, cleared).unwrap();
        shell.click("Undo change to Party status");
        expect_disk(&story_file, &before, "Undo the clear");
        shell.reload_index(Some(story));
        for (id, path, word) in [
            (mill, "Locations/Old mill.md", "Ruined"),
            (reed, "NPCs/Reed.md", "Dead"),
        ] {
            open(shell, id);
            edit(shell);
            let before = read_note(root.join(path));
            shell.choose_menu("Add field", "Status");
            shell.click(Query::menu(word));
            let status = format!("splat_status: {}", word.to_lowercase());
            let changed = read_note(root.join(path));
            assert!(changed.contains(&status));
            shell.click("Undo change to Status");
            expect_disk(&root.join(path), &before, "Undo the status");
            shell.reload_index(None);
        }
        open(shell, story);
        edit(shell);
        shell.choose_menu("Change type", "NPC");
        shell.reload_index(Some(story));
        assert!(read_note(&story_file).contains("splat_type: npc"));
        shell.click("Undo change to Type");
        expect_disk(&story_file, &before, "Undo the type");

        shell.reload_index(None);
        open(shell, watch);
        edit(shell);
        shell.type_in("Add member", "Reed");
        shell.press("enter");
        assert!(read_note(&file).contains("[[Bridge Watch]]"));
        shell.reload_index(Some(watch));
        shell.click("Undo change to Member of");
        expect_disk(&file, &saved, "Undo the member");
        shell.reload_index(Some(watch));
        shell.type_in("Change Leader", "Nerava");
        shell.expect_unclipped("Create NPC “Nerava” · NPCs/Nerava.md");
        shell.click_through(&["Create by type…"]);
        shell.click(Query::menu("NPC"));
        shell.click("Create and link");
        let npc = root.join("NPCs/Nerava.md");
        let guild = root.join("Organizations/Bridge Watch.md");
        assert!(read_note(&guild).contains("[[Nerava]]"));
        let undo = "Undo change to Leader";
        shell.click(undo);
        assert!(!npc.exists(), "retry removes Nerava, lookup={lookup}");
        assert!(read_note(&guild).contains("[[Reed]]"));

        // A spelling from another note is an edit, including Undo, until Enter saves it.
        shell.flat_note(
            "NPCs/Cora.md",
            "splat_type: npc\nsplat_occupation: Pilot\nsplat_species: Halfling\ntags: [river, watch, ferry]",
            "",
        );
        let fern = shell.flat_note("NPCs/Fern.md", "splat_type: npc\ntags: [coast]", "");
        shell.reload_index(Some(fern));
        open(shell, fern);
        edit(shell);
        let file = root.join("NPCs/Fern.md");
        let before = read_note(&file);
        shell.choose_menu("Add field", "Occupation");
        shell.type_text("RRY");
        shell.press("tab enter");
        shell.expect_no_target("Find a value", "the field itself filters the list");
        shell.expect_unclipped("Ferryman");
        shell.expect_no_target("Pilot", "the typed letters narrow the occupations");
        shell.expect_no_target("ferry", "a matching tag is not an occupation");
        expect_disk(&file, &before, "opening suggestions keeps the draft");
        shell.press("enter");
        shell.expect_focus("Occupation");
        shell.press("ctrl-a ctrl-c");
        shell.expect_clipboard("Ferryman", "the saved spelling fills the field");
        shell.press("ctrl-z ctrl-a ctrl-c");
        shell.expect_clipboard("RRY", "Undo restores the letters used to filter");
        shell.press("ctrl-shift-z enter");
        assert!(read_note(&file).contains("splat_occupation: Ferryman"));
        shell.reload_index(None);
        shell.click("Change Occupation");
        shell.type_text("ferry");
        timer(shell);
        assert!(read_note(&file).contains("splat_occupation: ferry\n"));
        shell.reload_index(Some(fern));
        shell.click("Suggestions for Occupation");
        shell.expect_unclipped("ferry");
        shell.expect_unclipped("Ferryman");
        shell.press("enter ctrl-a ctrl-c");
        shell.expect_clipboard("Ferryman", "a timed save leaves the completion active");
        shell.press("ctrl-z ctrl-a ctrl-c");
        shell.expect_clipboard("ferry", "Undo returns to the saved fragment");
        shell.press("ctrl-shift-z enter");
        shell.reload_index(None);
        shell.choose_menu("Add field", "Edit text fields");
        shell.expect_no_target("Suggestions for Status", "NPC status has preset choices");
        shell.replace_in("Species", "war");
        shell.click("Suggestions for Species");
        shell.expect_no_target("Find a value", "species uses the same field menu");
        shell.expect_no_target("Halfling", "only species that contain the letters");
        shell.expect_unclipped("Dwarf");
        shell.capture(if lookup {
            "lookup-field-suggestions__species__1200x800"
        } else {
            "world-field-suggestions__species__1200x800"
        });
        shell.click("Dwarf");
        shell.press("enter");
        assert!(read_note(&file).contains("splat_species: Dwarf"));
        shell.reload_index(None);
        edit(shell);
        shell.click("Change Tags");
        shell.press("end");
        shell.type_text("; ive");
        shell.click("Suggestions for Tags");
        shell.expect_no_target("watch", "the last tag filters the choices");
        shell.click("river");
        shell.press("ctrl-a ctrl-c");
        shell.expect_clipboard("coast; river", "one tag joins the existing tags");
        shell.press("ctrl-z ctrl-a ctrl-c");
        shell.expect_clipboard("coast; ive", "Undo restores the unfinished tag");

        shell.press("enter");
        shell.flat_note("Wharf.md", "splat_type: location\ntags: [harbor, bridgekeeper]\naliases: [Harbor, Bridgekeeper, River]", "");
        let pier = shell.flat_note(
            "Pier.md",
            "splat_type: location\ntags: [coast, bridge]\naliases: [Coast, Bridge]",
            "",
        );
        shell.reload_index(Some(pier));
        open(shell, pier);
        edit(shell);
        shell.click("Change Tags");
        shell.replace_in("Tags", "bridge");
        timer(shell);
        let file = root.join("Pier.md");
        let saved = read_note(&file);
        assert!(
            !saved.contains("coast") && saved.contains("bridge"),
            "{saved}"
        );
        shell.click("Suggestions for Tags");
        shell.expect_unclipped("bridgekeeper");
        shell.click("harbor");
        shell.click("Suggestions for Tags");
        shell.click("river");
        shell.press("ctrl-a ctrl-c");
        shell.expect_clipboard("bridge; harbor; river", "each choice adds one more tag");
        shell.press("ctrl-z ctrl-a ctrl-c");
        shell.expect_clipboard("bridge; harbor", "Undo removes just the second choice");
        shell.press("ctrl-z ctrl-a ctrl-c");
        shell.expect_clipboard("bridge", "Undo keeps the untouched tag");
        expect_disk(&file, &saved, "Undo leaves the earlier correction on disk");
        shell.press("enter");
        shell.reload_index(None);
        edit(shell);
        shell.click("Change Aliases");
        shell.replace_in("Aliases", "Shore;  Bridge");
        shell.click("Suggestions for Aliases");
        shell.click("Harbor");
        shell.press("ctrl-a ctrl-c");
        shell.expect_clipboard(
            "Shore;  Bridge; Harbor",
            "the corrected prefix keeps its spacing",
        );
        shell.press("ctrl-z ctrl-a ctrl-c");
        shell.expect_clipboard("Shore;  Bridge", "Undo keeps the correction");
        shell.click("Suggestions for Aliases");
        shell.click("Harbor");
        shell.click("Suggestions for Aliases");
        shell.click("River");
        shell.press("ctrl-a ctrl-c");
        shell.expect_clipboard("Shore;  Bridge; Harbor; River", "append another alias");
        shell.press("ctrl-z ctrl-a ctrl-c");
        shell.expect_clipboard("Shore;  Bridge; Harbor", "Undo removes one alias");
        shell.press("enter");
        shell.reload_index(None);

        for (field, prefix, choice, other) in [
            ("Tags", "bridge", "bridgekeeper", "harbor"),
            ("Aliases", "Bridge", "Bridgekeeper", "Harbor"),
        ] {
            shell.click(format!("Change {field}").as_str());
            let tail = r";  East\; West; River";
            shell.insert_text(&format!("{prefix}{tail}"));
            shell.press("home right right right right right right");
            shell.type_text("k");
            let typed = format!("{prefix}k{tail}");
            let arrow = format!("Suggestions for {field}");
            shell.click(arrow.as_str());
            shell.expect_no_target(other, "the item at the caret filters the list");
            shell.expect_unclipped(choice);
            shell.press("enter ctrl-a ctrl-c");
            shell.expect_clipboard(&format!("{choice}{tail}"), "complete only the first item");
            shell.press("ctrl-z ctrl-a ctrl-c");
            shell.expect_clipboard(&typed, "Undo restores the exact list");
            shell.press("enter");
            shell.reload_index(None);
        }
    }
}

/// Escape and Ctrl+S act on the edit that has the keyboard, then on the form around it: key x place
/// x pane.
#[test]
fn the_pane_with_the_keyboard_answers_its_keys() {
    let window = size(px(1920.0), px(1080.0));
    let shell = &mut world_over("world-form-keys", Seed::Campaign, window);
    let member = "splat_type: npc\nsplat_part_of: ['[[Bridge Watch]]']";
    shell.flat_note(
        "Bridge Watch.md",
        "splat_type: organization",
        "The watch.\n",
    );
    let notes = [
        ("NPCs/Reed.md", "world-reader"),
        ("NPCs/Fern.md", "lookup-entry"),
    ];
    let notes = notes.map(|(path, pane)| {
        let id = shell.flat_note(path, member, "On the bridge.\n");
        (
            shell.campaign().path.join(path),
            (pane, id.as_u128() as u64),
            id,
        )
    });
    shell.reload_index(Some(notes[0].2));
    shell.show_note(notes[0].2);
    let forms = |shell: &mut Shell| {
        shell.read_app(|app| [app.world_page.reader.form, app.lookup.reader.form])
    };
    let open_form = |shell: &mut Shell, host: usize| {
        if host == 1 {
            shell.edit_fields();
        }
        shell.click(Query::under(notes[host].1, "Add field"));
        shell.click(Query::menu("Edit text fields"));
    };
    let close_forms = |shell: &mut Shell| {
        shell.update_and_notify(|root| {
            root.app.world_page.reader.save_form(None);
            root.app.lookup.reader.save_form(None);
        });
        shell.settle();
    };
    // The panes with an open form, the pane with the keyboard, and Notes beside World.
    let hosts = [
        (&[0][..], 0, false),
        (&[0], 0, true),
        (&[0], 1, false),
        (&[1], 0, false),
        (&[1], 1, false),
        (&[0, 1], 0, false),
        (&[0, 1], 1, false),
    ];
    // The place of the keyboard, the keys, and whether they close the form there. A menu and a
    // picker close alone, and Ctrl+S waits for them. Words end before the form around them.
    let places = [
        ("a field", "escape", true),
        ("a field", "ctrl-s", true),
        ("Done", "escape", true),
        ("Done", "ctrl-s", true),
        ("a menu row", "ctrl-s escape", false),
        ("a picker", "ctrl-s escape", false),
        ("the text", "ctrl-s", false),
        ("the text", "escape", false),
        ("the text", "escape escape", true),
        ("the Log line", "escape", false),
        ("the Log line", "escape escape", true),
    ];
    let mut turn = 0;
    for (open, here, beside) in hosts {
        let looks = open.contains(&1) || here == 1;
        if shell.notes_open() != beside {
            shell.press("ctrl-j");
        }
        shell.update_and_notify(|root| match looks {
            true => root.app.lookup.open_id(notes[1].2),
            false => root.app.lookup.close(),
        });
        for (place, key, closes) in places {
            let form = open.contains(&here);
            if !form && (closes || place != "the text") {
                continue;
            }
            turn += 1;
            let case = format!("{open:?} {here} notes={beside} {place} {key}");
            let (file, pane, _) = &notes[here];
            let at = |name: &'static str| Query::under(*pane, name);
            // The keyboard starts on the page and ends on Done, so no form takes it back to words.
            shell.update(|root, window, cx| window.focus(&root.focus, cx));
            for &host in open {
                open_form(shell, host);
                shell.click(Query::under(notes[host].1, "Portrait"));
                shell.press("tab");
            }
            let words = format!("Boatman {turn}");
            if form {
                shell.replace_in(at("Occupation"), &words);
            }
            let text = format!(" Rope {turn}.");
            let menu = matches!(place, "a menu row" | "a picker");
            match place {
                "a field" => {}
                "Done" => {
                    shell.click(at("Portrait"));
                    shell.press("tab");
                }
                "the text" => {
                    shell.click(at("Text"));
                    shell.press("ctrl-end");
                    shell.type_text(&text);
                }
                "the Log line" => {
                    shell.click(at("Add to Log"));
                    shell.type_text(&text);
                }
                _ => {
                    shell.click(at("Change Member of"));
                    shell.press("down");
                }
            }
            if place == "a picker" {
                shell.click(Query::menu("Add another…"));
                shell.expect_unclipped("Find an organization");
            }
            shell.press(key);
            shell.settle();
            let mut left = [0, 1].map(|host| open.contains(&host));
            left[here] &= !closes;
            assert_eq!(forms(shell), left, "the open forms: {case}");
            assert!(
                !form || read_note(file).contains(&words),
                "the file: {case}"
            );
            assert_eq!(shell.lookup_open(), looks, "Lookup: {case}");
            assert_eq!(shell.notes_open(), beside, "Notes: {case}");
            if place == "the text" {
                let writes = shell.update(|root, window, cx| {
                    let jumps = [&root.pages.world.jump, &root.pages.lookup.jump];
                    jumps[here].writing(window, cx).is_some()
                });
                assert_eq!(writes, key == "ctrl-s", "the keyboard: {case}");
                assert!(
                    !writes || read_note(file).contains(&text),
                    "the text: {case}"
                );
            } else if place == "the Log line" {
                shell.click(at("Discard Log line"));
            } else if key.ends_with("escape") {
                // Enter acts on the control that has the keyboard now.
                shell.press("enter");
                shell.expect_unclipped(Query::menu(match closes {
                    true => "Edit text fields",
                    false => "Add another…",
                }));
                shell.press("enter");
                shell.settle();
                let picks = shell.read_app(|app| {
                    [&app.world_page.reader, &app.lookup.reader]
                        .map(|reader| reader.picker.is_some())
                });
                match closes {
                    true => assert!(forms(shell)[here], "the keyboard: {case}"),
                    false => assert!(picks[here], "the keyboard: {case}"),
                }
            }
            if menu {
                shell.press("escape");
            }
            close_forms(shell);
        }
    }
    // A form that is not in view, or beside a session note, gets neither key.
    shell.update_and_notify(|root| root.app.lookup.close());
    open_form(shell, 0);
    shell.click("Canvases");
    shell.press("ctrl-s escape");
    assert_eq!(forms(shell), [true, false], "a canvas hides the note");
    close_forms(shell);
    shell.click("Session");
    crate::gui::pages::sessions::tests::new_session(shell, "Ferry");
    shell.update_and_notify(|root| root.app.lookup.open_id(notes[1].2));
    open_form(shell, 1);
    shell.click("Note text");
    shell.press("ctrl-end");
    shell.type_text("The rope holds.");
    shell.press("ctrl-s");
    let session = crate::gui::pages::sessions::tests::session_file(shell);
    assert!(read_note(session).contains("The rope holds."));
    shell.press("escape");
    assert_eq!(
        forms(shell),
        [false, true],
        "the session note has the keyboard"
    );
}

#[test]
fn undo_keeps_the_result_beside_the_world_list_when_the_note_grows() {
    let map = "Sea routes from the old ferry to the harbour in the northern islands";
    for crew in [6, 46] {
        let mut shell = world(&format!("world-undo-{crew}"), default_size());
        let links = (1..=crew)
            .map(|n| {
                let name = format!("Sailor {n:02}");
                shell.flat_note(&format!("{name}.md"), "splat_type: npc", "At sea.");
                format!("'Commands [[{name}]]'")
            })
            .collect::<Vec<_>>()
            .join(", ");
        let fields =
            format!("splat_type: npc\nsplat_status: alive\nsplat_relationships: [{links}]");
        let id = shell.flat_note("Captain.md", &fields, "At sea.");
        let chart = shell.flat_note(&format!("{map}.md"), "splat_type: location", "Lost at sea.");
        let path = shell.campaign().path.join("Captain.md");
        let gone = shell.campaign().path.join(format!("{map}.md"));
        let changed = read_note(&path);
        shell.open_note(chart);
        shell.click_through(&[&format!("More actions for {map}"), "Delete note"]);
        assert!(!gone.exists());
        shell.show_note(id);
        shell.choose_menu("Change Relationships", "Relationships as text");
        shell.press("ctrl-a backspace enter");
        shell.reload_index(None);
        assert!(!read_note(&path).contains("Commands"));
        shell.settle();
        let bar = shell.expect_unclipped("Window results");
        let list = shell.read(|root| root.pages.world.list.scroll());
        shell.capture_step(&format!("world-undo-{crew}__short"));
        assert!(
            bar.left() >= list.viewport_bounds().right(),
            "{bar:?} beside {:?}",
            list.viewport_bounds()
        );
        shell.expect_unclipped("id:older-results");
        let at = shell
            .expect_unclipped("Undo change to Relationships")
            .center();
        shell.click_at(at);
        shell.reload_index(None);
        shell.settle();
        assert_eq!(read_note(&path), changed);
        let next = shell.expect_unclipped("Window results");
        shell.capture_step(&format!("world-undo-{crew}__restored"));
        let undo = shell.expect_unclipped(&format!("Undo delete {map}"));
        assert!(
            undo.contains(&at),
            "{undo:?} in {next:?} left {at:?} after {bar:?}"
        );
        assert_eq!(next.left(), bar.left());
        assert_eq!(next.bottom(), bar.bottom());
        for control in ["Change Relationships", "Add field", "File and source"] {
            let field = shell.expect_unclipped(control);
            assert!(
                !next.intersects(&field),
                "{next:?} over {control} at {field:?}"
            );
        }
        shell.click_at(at);
        assert!(gone.exists());
        assert_eq!(read_note(&path), changed);
    }
}

#[test]
fn world_link_status_layout() {
    let views = harness::layouts("world-link-status", Seed::Campaign, |shell| {
        let fields = "splat_type: location\nsplat_connected_locations: ['[[Bay]]', '[[Cove]]']\n\
                      splat_relationships: ['Shelters [[Varra]]']";
        let port = shell.flat_note("Port.md", fields, "The ships leave at dawn.");
        shell.flat_note(
            "Bay.md",
            "splat_type: location\nsplat_status: abandoned",
            "",
        );
        shell.flat_note("Cove.md", "splat_type: location", "");
        shell.flat_note("Varra.md", "splat_type: npc\nsplat_status: missing", "");
        let here = "splat_type: npc\nsplat_in: '[[Port]]'";
        for n in 1..=24 {
            let file = format!("NPCs/Sailor {n:02}.md");
            let status = if n == 1 { "held in the tower" } else { "alive" };
            shell.flat_note(
                &file,
                &format!("{here}\nsplat_status: {status}"),
                "Keeps watch.",
            );
        }
        shell.show_page(Page::World);
        shell.open_note(port);
        shell.settle();
        shell.expect_words("(Abandoned),");
        shell.expect_words("(Missing)");
        for name in [
            "Bay",
            "Cove",
            "Change Connected locations",
            "Change Relationships",
        ] {
            shell.expect_unclipped(name);
        }
        shell.click("Change Connected locations");
        shell.press("escape shift-tab");
        shell.expect_focus("Cove");
        shell.press("shift-tab");
        shell.expect_focus("Bay");
        shell.scroll_into_view(Query::link("Sailor 01"));
        shell.expect_words("(Held in the tower)");
        assert!(!shell.shows_text("(Alive)"));
        shell.capture_layout("world-link-status");
        let rows = shell
            .visible_words()
            .filter(|line| line == "Keeps watch.")
            .count();
        let beside = shell.read(|root| root.pages.world.separate_connections);
        let sailor = note_id(shell, "Sailor 02");
        shell.show_note(sailor);
        shell.choose_menu("Change Status", "Dead");
        shell.settle();
        let bar = shell.expect_unclipped("Window results");
        let list = shell.read(|root| root.pages.world.list.scroll());
        assert!(bar.left() >= list.viewport_bounds().right());
        shell.capture_layout("world-link-status-changed");
        shell.press("ctrl-z");
        shell.show_note(port);
        shell.show_page(Page::Sessions);
        look_up(shell, "Port");
        shell.settle();
        shell.expect_words("(Abandoned),");
        shell.expect_words("(Missing)");
        shell.expect_unclipped(Query::link("Bay"));
        shell.expect_unclipped(Query::link("Cove"));
        shell.scroll_into_view(Query::link("Sailor 01"));
        shell.expect_words("(Held in the tower)");
        shell.capture_layout("lookup-link-status");
        shell.press("escape");
        shell.show_page(Page::World);
        for folder in ["North", "South"] {
            shell.flat_note(&format!("{folder}/Twin.md"), "splat_type: location", "");
        }
        let status = "Closed until the winter market opens";
        let fields = format!(
            "splat_type: location\nsplat_status: {status}\nsplat_relationships: ['Watches [[Twin]]']"
        );
        let isle = shell.flat_note("Isle.md", &fields, "");
        shell.open_note(isle);
        shell.settle();
        shell.capture_layout("world-list-long-status");
        let name = shell.target_starting("Isle · ");
        let bounds = shell.expect_unclipped(name.as_str());
        let ink = shell.drawn_words();
        let in_row = |part: &str| {
            ink.iter()
                .any(|(line, at)| bounds.contains(&at.center()) && line.contains(part))
        };
        let fault = in_row("2 matches · Relationship");
        let lengths = ["Closed until", status].map(in_row);
        let fields = "splat_type: npc\nsplat_status: alive\nsplat_in: '[[Bay]]'\n\
                      splat_part_of: ['[[Lost Guild]]']\nsplat_relationships: ['Watches [[Twin]]']";
        let scout = shell.flat_note("Scout.md", fields, "Keeps watch.");
        shell.open_note(scout);
        shell.capture_layout("world-link-warnings");
        let status_y = shell.expect_unclipped("Change Status").center().y;
        let with_action = |shell: &mut Shell| {
            let warning = shell.expect_unclipped("Change Relationships");
            let add = shell.expect_unclipped("Add field");
            assert!(
                (warning.center().y - add.center().y).abs() <= px(1.)
                    && warning.right() <= add.left(),
                "Add field stays beside the last warning: {warning:?} {add:?}"
            );
            let ink = shell.drawn_words();
            for why in [" · Several notes have this name", " · Not found"] {
                assert!(ink.iter().any(|(text, _)| text == why), "{why}: {ink:?}");
            }
            warning.center().y
        };
        let warning_y = with_action(shell);
        if shell.size() == default_size() {
            check_fact_carets(
                shell,
                &[],
                &[
                    ("(Abandoned)", "Change Place"),
                    (" · Not found", "Change Member of"),
                    (" · Several notes have this name", "Change Relationships"),
                ],
            );
        }
        let longer = fields.replace("Watches", "Keeps an eye on");
        let sentry = shell.flat_note("Sentry.md", &longer, "Keeps watch.");
        shell.open_note(sentry);
        shell.capture_layout("world-link-warnings-wrapped");
        let last = with_action(shell);
        assert!(last > shell.expect_unclipped("Change Status").center().y + XS);
        if shell.size() == default_size() {
            for folder in ["North", "South"] {
                shell.flat_note(
                    &format!("{folder}/Guild.md"),
                    "splat_type: organization",
                    "",
                );
            }
            let fields = "splat_type: npc\nsplat_status: alive\nsplat_part_of: ['[[Guild]]']";
            let guide = shell.flat_note("Guide.md", fields, "Keeps watch.");
            shell.open_note(guide);
            shell.settle();
            check_fact_carets(
                shell,
                &[],
                &[(" · Several notes have this name", "Change Member of")],
            );
        }
        (rows, beside, fault, lengths, warning_y - status_y)
    });
    let wrap = views.map(|view| view.4);
    assert!(
        wrap.minimum > XS && wrap.full_4k.abs() <= px(1.),
        "a wider line fits both warnings: {wrap:?}"
    );
    let status = views.map(|&(_, _, fault, status, _)| {
        assert!(
            fault,
            "the full match count and field fit before a long status"
        );
        status
    });
    assert!(
        !status.compact[0] && status.desktop[0] && status.full_4k[1],
        "a wider list also shows the start of the status, then the whole line: {views:?}"
    );
    assert!(!views.narrow.1 && views.desktop.1);
    assert!(
        views.minimum.0 < views.narrow.0 && views.desktop.0 < views.tall.0,
        "{views:?}"
    );
}

/// The DM can check the destination before pressing Enter. Check the ink, as the
/// accessible name has both parts even when the ends of the lines are cut.
fn creation_path(shell: &mut Shell, capture: &str) {
    let ready = |shell: &mut Shell| {
        shell.expect_words("No existing note matches.");
        assert!(!shell.shows_text("No choices match. Try fewer words."));
    };
    let name = "The Old Mill";
    shell.type_text(name);
    shell.settle();
    shell.capture_layout(capture);
    ready(shell);
    shell.expect_unclipped("Find a location");
    let command = format!("Create location “{name}”");
    let target = shell.target_starting(&command);
    let row = shell.expect_unclipped(&target);
    let (_, path) = target.split_once(" · ").expect("the path follows the name");
    assert!(path.ends_with("/The Old Mill.md"), "{path}");
    let drawn = shell.drawn_words();
    for line in [&*command, path] {
        assert!(
            drawn
                .iter()
                .any(|(words, at)| words == line && row.contains(&at.center())),
            "show the whole destination before Enter creates the file: {line}"
        );
    }
    let deep = "World/Regions/The Seven Isles/Western Trading Routes/Ports of the Mariner Guild/Outposts/East Bay";
    shell.press("ctrl-a");
    shell.insert_text(deep);
    let path = format!("{deep}.md");
    shell.settle();
    shell.capture_layout(&format!("{capture}-deep"));
    ready(shell);
    let command = "Create location “East Bay”";
    shell.expect_unclipped(&format!("{command} · {path}"));
    let drawn = shell.drawn_words();
    assert!(drawn.iter().any(|(words, _)| words == command), "{command}");
    assert!(
        drawn.iter().any(|(words, _)| *words == path),
        "show even a deep destination before Enter: {path}"
    );
    shell.press("escape");
}

/// Measure the gap from the letters to the first painted pixel of the caret.
fn check_fact_carets(shell: &mut Shell, links: &[(&str, &str)], suffixes: &[(&str, &str)]) {
    let shot = shell.screenshot();
    let scale = shot.width() as f32 / f32::from(shell.size().width);
    let labels = shell.drawn_words();
    let pixel = |at: Pixels| (f32::from(at) * scale).round() as u32;
    let gap = |words: &str, button: Bounds<Pixels>, suffix: bool| {
        let tolerance = if suffix { XS } else { px(2.) };
        let label = labels
            .iter()
            .find(|(text, at)| {
                text == words
                    && (at.center().y - button.center().y).abs() < tolerance
                    && at.right() <= button.right()
                    && at.right() >= button.left() - XS - px(1.)
            })
            .unwrap_or_else(|| panic!("missing {words} at {button:?}"))
            .1;
        if suffix {
            assert!(
                (button.left() - label.right() - XS).abs() <= px(1.),
                "{words}: {label:?}, {button:?}"
            );
        }
        let start = pixel(label.right() + XS);
        let ink = (start..pixel(button.right())).find(|&x| {
            (pixel(button.center().y - XS)..=pixel(button.center().y + XS))
                .any(|y| shot.get_pixel(x, y)[0] > 100)
        });
        let x = ink.unwrap_or_else(|| panic!("no caret after {words}"));
        x - pixel(label.right())
    };
    let status = gap("Alive", shell.expect_unclipped("Change Status"), false);
    let checks = links
        .iter()
        .map(|pair| (pair, false))
        .chain(suffixes.iter().map(|pair| (pair, true)));
    for (&(words, control), suffix) in checks {
        let button = shell.expect_unclipped(control);
        assert!(button.size.width >= crate::gui::theme::MIN_TARGET);
        if !suffix {
            let link = shell.expect_unclipped(Query::link(words));
            assert!(link.right() <= button.left());
        }
        let after = gap(words, button, suffix);
        assert!(
            after.abs_diff(status) <= 2,
            "{words} has {after} pixels, Alive has {status}"
        );
    }
}

fn longer_fact(shell: &mut Shell, field: &str, replacement: &str, capture: &str) {
    shell.click(format!("Change {field}").as_str());
    let text = format!("{field} words");
    let opening = shell.expect_unclipped(text.as_str());
    shell.insert_text(replacement);
    shell.capture_layout(capture);
    let editing = shell.expect_unclipped(text.as_str());
    let arrow = shell.expect_unclipped(format!("Suggestions for {field}").as_str());
    let suffix =
        shell.in_window(|window, _| kit::measure::width(window, Type::Body, "the northern coast"));
    assert!(
        opening.size.width < suffix
            && editing.size.width >= suffix
            && editing.right() <= arrow.left(),
        "the end of the longer value fits before its arrow: {opening:?} {editing:?} {arrow:?}"
    );
    shell.press("ctrl-z");
    assert_eq!(shell.expect_unclipped(text.as_str()), opening);
    shell.press("enter");
}

/// Who this is and what they want stand at the top, and a value changes in its place.
#[test]
fn world_facts_layout() {
    let views = harness::layouts("world-facts", Seed::Campaign, |shell| {
        let root = shell.campaign().path;
        std::fs::create_dir_all(root.join("Art")).unwrap();
        let picture = image::RgbImage::from_fn(192, 192, |x, y| {
            let head = (x as i32 - 96).pow(2) + (y as i32 - 80).pow(2) < 48 * 48;
            let coat = (x as i32 - 96).pow(2) + (y as i32 - 208).pow(2) < 88 * 88;
            match (head, coat) {
                (true, _) => image::Rgb([222, 184, 150]),
                (_, true) => image::Rgb([64, 84, 128]),
                _ => image::Rgb([120, 140, 132]),
            }
        });
        picture.save(root.join("Art/Pell.png")).unwrap();
        shell.world_entry("Locations/Emberfall.md", "location", "");
        shell.world_entry("Organizations/Emberfall Watch.md", "organization", "");
        shell.world_entry("Regions/Long Marsh.md", "region", "");
        shell.flat_note(
            "NPCs/Fern.md",
            "splat_type: npc\nsplat_occupation: ferryman",
            "",
        );
        let pell = shell.flat_note(
            "NPCs/Captain Pell.md",
            "splat_type: npc\nsplat_status: alive\nsplat_occupation: watch captain\n\
             splat_species: human\nsplat_pronouns: she/her\nsplat_in: '[[Emberfall]]'\n\
             splat_part_of: ['[[Emberfall Watch]]']\nsplat_disposition: friendly\n\
             splat_image: Art/Pell.png",
            "Keeps the gate and knows who came through it.\n\n## Wants\n\nThe smugglers’ ledger.\n\n\
             ## Secrets\n\nShe let the tax boat pass.\n",
        );
        shell.reload_index(Some(pell));
        shell.show_page(Page::World);
        shell.open_note(pell);
        shell.capture_layout("world-facts");
        if shell.size() == default_size() {
            check_fact_carets(
                shell,
                &[
                    ("Emberfall", "Change Place"),
                    ("Emberfall Watch", "Change Member of"),
                ],
                &[],
            );
        }
        let text = shell.expect_bounds("Text", "the text of the note").top();
        let first = shell.expect_unclipped("Change type");
        let line = first.top();
        let mut facts = shell.texts();
        let add = shell.expect_unclipped("Add field");
        facts.push(("Add field".to_owned(), add));
        let facts = facts
            .iter()
            .filter(|(_, at)| at.top() > line - px(4.) && at.top() < text);
        let facts: Vec<_> = facts.collect();
        let dots = facts.iter().filter(|(words, _)| words == "·");
        let dots: Vec<_> = dots.map(|(_, at)| *at).collect();
        let beside = |dot: &Bounds<Pixels>, left: bool| {
            let level =
                |at: &Bounds<Pixels>| at.top() < dot.center().y && dot.center().y < at.bottom();
            let side = |at: &Bounds<Pixels>| {
                if left {
                    at.right() <= dot.left()
                } else {
                    at.left() >= dot.right()
                }
            };
            facts.iter().any(|(words, at)| {
                words != "·" && level(at) && side(at) && at.left() >= first.left()
            })
        };
        assert!(
            dots.len() > 3
                && dots
                    .iter()
                    .all(|dot| beside(dot, true) && beside(dot, false)),
            "a dot stands only between two facts of one line: {facts:?}"
        );
        shell.click("Change Occupation");
        shell.capture_layout("world-facts-field");
        // The probe measures inside the field border. The menu includes its border.
        let occupation = shell
            .expect_unclipped("Occupation")
            .dilate(crate::gui::theme::HAIRLINE_WIDTH);
        let moved = shell.expect_bounds("Text", "the text of the note").top() - text;
        shell.expect_unclipped("Suggestions for Occupation");
        shell.click("Suggestions for Occupation");
        shell.capture_layout("world-facts-suggestions");
        shell.expect_no_target("Find a value", "one input for typing and filtering");
        let first_choice = shell.expect_unclipped("ferryman");
        let suggestions = probe::layout::menu_bounds().expect("the occupation dropdown");
        assert!(
            shell.drawn_in(suggestions).contains("watch captain"),
            "the checked spelling fits beside its tick"
        );
        assert!(
            first_choice.top() - suggestions.top() < crate::gui::theme::MIN_TARGET,
            "the choices start at the top with no second field above them"
        );
        assert_eq!(
            suggestions.left(),
            occupation.left().round(),
            "the dropdown starts at the left edge of the text field"
        );
        shell.press("escape");
        shell.expect_unclipped("Occupation");
        shell.press("escape");
        longer_fact(
            shell,
            "Species",
            "half-elf from the northern coast",
            "world-facts-replacement",
        );
        let place = shell.expect_unclipped("Change Place");
        shell.click("Change Place");
        shell.capture_layout("world-facts-place");
        let search = shell.expect_unclipped("Find a location");
        let under = search.top() - place.bottom();
        assert!(
            under >= px(0.) && under < px(24.),
            "the search lies under the place that it changes: {under:?}"
        );
        creation_path(shell, "world-facts-create-location");
        shell.press("escape");
        shell.click("Change Status");
        shell.capture_layout("world-facts-status");
        shell.expect_unclipped(Query::menu("Dead"));
        shell.press("escape");
        shell.choose_menu("Add field", "Edit text fields");
        shell.capture_layout("world-facts-form");
        let rows = ["Occupation", "Species"].map(|name| shell.expect_unclipped(name).top());
        shell.expect_unclipped("Done");
        (
            text,
            text - line,
            moved,
            rows[0] == rows[1],
            add.center().y - first.center().y,
        )
    });
    let text = views.map(|view| view.0);
    assert!(
        text.minimum < px(240.) && text.compact < px(200.) && text.full_4k <= text.compact,
        "the DM reads the first words without a scroll: {views:?}"
    );
    let facts = views.map(|view| view.1);
    let wrap = views.map(|view| view.4);
    assert!(
        wrap.compact > XS && wrap.full_4k.abs() <= px(1.) && facts.full_4k < facts.compact,
        "a wide reader fits Add field beside all the facts and shows the text higher: {views:?}"
    );
    assert!(
        facts.minimum < px(80.)
            && facts.compact <= facts.minimum
            && facts.desktop <= facts.compact
            && facts.full_4k <= facts.desktop,
        "the facts take two lines at the narrowest size, and never more in a wider note: {views:?}"
    );
    let moved = views.map(|view| view.2);
    assert!(
        moved.compact == px(0.) && moved.desktop == px(0.) && moved.full_4k == px(0.),
        "a field opens in the place of its value: {views:?}"
    );
    let columns = views.map(|view| view.3);
    assert!(
        !columns.minimum && columns.compact && columns.full_4k,
        "a wider form has two columns: {views:?}"
    );
}

/// Where the parts of a note stand: its title, then `PAGE_PARTS`.
fn note_page(shell: &mut Shell, title: &str) -> Vec<gpui::Bounds<gpui::Pixels>> {
    let large = Type::Title.line_px();
    let title = shell.unique_text(|words, at| words == title && at.size.height >= large);
    let title = title.expect("the title").1;
    let mut parts = vec![title];
    for part in PAGE_PARTS {
        // Other parts of the page quote the note.
        let of_note = |at: &gpui::Bounds<gpui::Pixels>| {
            at.top() > title.top() && (at.left() - title.left()).abs() < px(48.0)
        };
        let drawn = shell.texts().into_iter();
        let drawn = drawn.filter(|(words, at)| words.starts_with(part) && of_note(at));
        let first = drawn.map(|(_, at)| at).min_by_key(|at| at.top());
        parts.push(first.unwrap_or_else(|| panic!("{part} is drawn")));
    }
    parts
}

/// Two parts of `PAGE` with their headings.
const PAGE_PARTS: [&str; 5] = [
    "A walled town",
    "Rooms",
    "The gatehouse",
    "Gate",
    "Two guards",
];

/// Each note is one page: the same left edge for its title, its headings and its words, one
/// measure for prose, headings that stand with their own words, and its connections beside it.
#[test]
fn a_note_is_one_page() {
    use crate::gui::kit::note_editor::tests::{PAGE, note_art};
    let views = harness::layouts("note-page", Seed::World, |shell| {
        let _art = note_art(shell, 1600, 700);
        let place = shell.flat_note("Places/Emberfall.md", "splat_type: location", PAGE);
        let person = shell.flat_note(
            "NPCs/Lady Isaura Venn.md",
            "splat_type: npc\nsplat_in: '[[Emberfall]]'",
            &PAGE[..PAGE.find("*The harbour*").unwrap()],
        );
        shell.show_page(Page::World);
        shell.reload_index(Some(person));
        shell.show_note(person);
        shell.capture_layout("note-page__person");
        let person = note_page(shell, "Lady Isaura Venn");
        let connections = shell.text_bounds(|words| words == "Connections");
        // The heading folds. A column that went away comes back from the title line.
        let beside = shell.read(|root| root.pages.world.separate_connections);
        // Under the words, the list can lie below the view.
        let to_end = |shell: &mut Shell| {
            let middle = gpui::Bounds::new(gpui::Point::default(), shell.size()).center();
            let down = gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-4000.0)));
            if !beside {
                shell.scroll(middle, down, gpui::Modifiers::default());
            }
        };
        to_end(shell);
        shell.expect_words("From other notes");
        shell.scroll_into_view("Connections");
        shell.click("Connections");
        to_end(shell);
        assert!(!shell.shows_text("From other notes"));
        if beside {
            shell.expect_no_target("Connections", "the words have the room");
            shell.click("Show connections");
        } else {
            shell.expect_no_target("Show connections", "the heading stays in its place");
            let closed = shell.expect_unclipped("Connections").top();
            shell.click("Connections");
            let list = shell.target_starting("Backlinks · ");
            shell.expect_unclipped(&*list);
            // In a low window the note is longer than the view, so the list gets more room.
            if shell.size().height < px(1000.0) {
                let open = shell.expect_unclipped("Connections").top();
                assert!(open < closed, "the heading goes up: {closed:?} to {open:?}");
            }
        }
        to_end(shell);
        shell.expect_words("From other notes");
        shell.show_note(place);
        shell.capture_layout("note-page__place");
        let place = note_page(shell, "Emberfall");
        // The callout above the picture has two lines, which the edge of the view can cut.
        let above = shell.text_bounds(|words| words.contains("The key is under"));
        let picture = above.zip(probe::find_all("The harbour").first().copied());
        (person, place, connections, picture)
    });
    let views = views.map(|view| {
        let (person, place, connections, picture) = view;
        let left = person[0].left();
        for part in person.iter().chain(place) {
            assert!(
                (part.left() - left).abs() < px(1.0),
                "one left edge: {view:?}"
            );
        }
        for words in person[1..].iter().chain(&place[1..]) {
            assert!(words.size.width <= NOTE_MEASURE, "one measure: {view:?}");
        }
        for [over, heading, words] in [[1, 2, 3], [3, 4, 5]] {
            let above = place[heading].top() - place[over].bottom();
            let below = place[words].top() - place[heading].bottom();
            assert!(
                above > below * 2.0,
                "a heading stands with its words: {view:?}"
            );
        }
        let beside = connections.is_some_and(|part| part.left() > left + NOTE_MEASURE);
        let picture = picture.map(|(above, at)| {
            let blank = at.size.height - at.size.width * (700.0 / 1600.0);
            assert!(
                blank.abs() < px(2.0) && at.top() - above.top() < px(76.0),
                "{view:?}"
            );
            at.size.width
        });
        (person[1].size.width, beside, picture)
    });
    assert!(
        views.tall.2 > Some(NOTE_MEASURE),
        "a picture takes the pane: {views:?}"
    );
    assert!(views.compact.0 > views.minimum.0 && views.desktop.0 == NOTE_MEASURE);
    assert!(!views.compact.1 && views.desktop.1, "{views:?}");
    assert!(views.full_4k.0 == NOTE_MEASURE && views.full_4k.1);
}

/// A person in Lookup: the name, who they are, and the first words, before any control that
/// changes them. A taller window shows more of the text.
#[test]
fn a_person_in_lookup_starts_with_words() {
    let views = harness::layouts("lookup-person", Seed::World, |shell| {
        shell.flat_note("Places/Emberfall.md", "splat_type: location", "");
        shell.flat_note("Watch.md", "splat_type: organization", "");
        let body =
            "Asks for papers, then for wine.\n\n".to_owned() + &"Keeps a list.\n\n".repeat(40);
        let person = shell.flat_note(
            "NPCs/Lady Isaura Venn.md",
            "splat_type: npc\nsplat_occupation: gate captain\nsplat_status: alive\n\
             splat_in: '[[Emberfall]]'\nsplat_part_of: ['[[Watch]]']",
            &body,
        );
        shell.reload_index(Some(person));
        shell.show_page(Page::Sessions);
        shell.press("ctrl-k");
        shell.insert_text("Isaura");
        shell.settle();
        shell.capture_layout("lookup-person");
        let large = Type::Name.line_px();
        let name = |words: &str, at: gpui::Bounds<gpui::Pixels>| {
            words == "Lady Isaura Venn" && at.size.height >= large && at.left() > px(400.)
        };
        // The list has the name too, further to the top. The header is under it.
        let names = shell
            .texts()
            .into_iter()
            .filter(|(words, at)| name(words, *at));
        let name = names.map(|(_, at)| at).max_by_key(|at| at.top()).unwrap();
        let first = shell.text_bounds(|words| words.starts_with("Asks for papers"));
        let below = first.expect("the first words").top() - name.top();
        let lines = shell
            .visible_words()
            .filter(|words| words == "Keeps a list.");
        let lines = lines.count();
        shell.edit_fields();
        shell.capture_layout("lookup-person-fields");
        shell.expect_unclipped("Done");
        shell.expect_unclipped("Add field");
        longer_fact(
            shell,
            "Occupation",
            "keeper of the northern coast",
            "lookup-person-replacement",
        );
        shell.click("Change Place");
        creation_path(shell, "lookup-person-create-location");
        (below, lines)
    });
    let below = views.map(|view| view.0);
    assert!(
        below.minimum < px(140.) && below.compact < px(140.) && below.full_4k <= below.minimum,
        "the words start under the facts: {views:?}"
    );
    let lines = views.map(|view| view.1);
    assert!(
        lines.minimum < lines.compact && lines.compact < lines.desktop,
        "a taller window shows more of the note: {views:?}"
    );
}

#[test]
fn plain_world_editor_layout() {
    let views = harness::layout(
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
            shell.open_note(id);
        },
        |shell| {
            let editor = shell.expect_bounds("Text", "plain World editor");
            let size = shell.size();
            let rows = shell
                .visible_words()
                .filter(|words| words.starts_with("Mile "))
                .count();
            shell.press("ctrl-k");
            let list = shell.expect_unclipped("column world_list_panel").size.width;
            assert!(
                size.width > px(1200.) || list < px(230.),
                "the list makes room for the note: {list:?}"
            );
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

#[test]
fn world_writing_survives_detours() {
    let mut shell = world("world-keyboard-return", default_size());
    let quay = shell.flat_note(
        "Places/Quay.md",
        "splat_type: location",
        "Ask [[Cove]] first.\n",
    );
    let cove = shell.flat_note(
        "Places/Cove.md",
        "splat_type: location",
        "A safe harbour.\n",
    );
    shell.reload_index(Some(quay));
    let campaign = shell.campaign();
    let saved = |path| read_note(campaign.path.join(path));
    let quay_before = saved("Places/Quay.md");
    let cove_before = saved("Places/Cove.md");
    shell.show_note(quay);
    let writing = |shell: &mut Shell, id| {
        assert_eq!(shell.selected_world_note(), Some(id));
        assert_eq!(
            shell.update(|root, window, cx| root.pages.world.jump.writing(window, cx)),
            Some((campaign.id, id)),
            "the visible note owns the keyboard"
        );
    };
    shell.update(|root, window, cx| {
        let editor = root.pages.world.jump.editor(campaign.id, quay);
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
        ("ctrl-k ctrl-k escape", " Three."),
        ("ctrl-n escape", " Four."),
        ("ctrl-alt-4 ctrl-alt-5", " Five."),
    ] {
        shell.press(keys);
        writing(&mut shell, quay);
        shell.type_text(words);
    }
    for (name, words) in [("Category", " Six."), ("Log line", " Seven.")] {
        match name {
            "Category" => shell.choose_menu("Add field", name),
            _ => shell.click("Add to Log"),
        }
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

#[test]
fn finish_a_sentence_after_creating_a_character_and_checking_a_reference() {
    let mut shell = world("world-quay", default_size());
    let folder = shell.campaign().path;
    let quay = shell.flat_note(
        "Places/Quay.md",
        "splat_type: location",
        "Nerava owes me a ferry.\n",
    );
    let gate = shell.world_entry("Places/Gate.md", "location", "");
    shell.world_entry("Places/East Gate.md", "location", "");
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
    shell.show_note(quay);
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text(" Ask [[Nerava");
    shell.expect_unclipped("Create by type…");
    shell.press("down down down enter");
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
    let read = |path| read_note(folder.join(path));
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
        shell.world_offset(road) < px(-500.),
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

    // Ctrl+Z on the page knows a note that a link made, and gives the typed words back.
    let (door, file) = add_from_quay(&mut shell, "Hidden Door");
    shell.press("ctrl-enter");
    shell.expect_world_note(door, "the link opens the new note");
    shell.click_starting("Hidden Door");
    shell.press("ctrl-z");
    assert!(!file.exists(), "Ctrl+Z takes the new note back");
    assert!(
        shell.selected_world_note().is_some_and(|id| id != door),
        "the next note opens"
    );
    let back = saved.replace("about the key.", "about the key. Try [[Hidden Door");
    assert_eq!(read("Places/Quay.md"), back);
    shell.show_note(quay);
    shell.expect_no_target("Undo add “Hidden Door”", "the step is taken");

    // World also has the step after leaving this editor. The sole link
    // left in the saved note need not be the one that made the file.
    let campaign = shell.campaign().id;
    let editor = shell.update(|root, window, cx| {
        let editor = root.pages.world.jump.editor(campaign, quay);
        editor.focus(window, cx);
        editor
    });
    shell.press("ctrl-end enter enter");
    shell.type_text("At [[Stone Walk");
    shell.press("enter");
    shell.expect_index();
    let walk = note_id(&mut shell, "Stone Walk");
    let path = shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        folder.join(&index.items[index.position(walk).unwrap()].entry.path)
    });
    let made = read_note(&path);
    shell.update(|_, window, cx| editor.toggle_source(window, cx));
    shell.press("ctrl-end");
    shell.insert_text(" first. [[Stone Walk]] stands.");
    let first = "At [[Stone Walk]] first. ";
    shell.update(|_, window, cx| {
        let at = editor.read(cx).words.find(first).unwrap();
        editor.select(at..at + first.len(), window, cx);
    });
    shell.press("ctrl-x ctrl-s");
    let kept = read("Places/Quay.md");
    assert_eq!(kept.matches("[[Stone Walk]]").count(), 1);
    assert!(kept.contains("[[Stone Walk]] stands."));
    shell.show_note(walk);
    shell.click_starting("Stone Walk ·");
    shell.press("ctrl-z");
    assert!(shell.read(|root| root.pages.world.made.refused().is_some()));
    let refusal = shell.read(|root| {
        root.pages
            .world
            .made
            .of(walk)
            .and_then(|act| act.refused.clone())
    });
    assert_eq!(
        refusal.as_deref(),
        Some(
            "The link to “Stone Walk” changed, so Undo cannot put the words back. The file stays in the World."
        )
    );
    assert_eq!(read("Places/Quay.md"), kept);
    expect_disk(&path, &made, "the independent link still needs this note");
}

fn add_from_quay(shell: &mut Shell, name: &str) -> (Uuid, std::path::PathBuf) {
    shell.type_text(&format!(" Try [[{name}"));
    shell.press("enter");
    shell.expect_index();
    let id = note_id(shell, name);
    let file = shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        index.items[index.position(id).unwrap()].entry.path.clone()
    });
    (id, shell.campaign().path.join(file))
}

fn quay_with_link(name: &str) -> (Shell, Uuid, Uuid, std::path::PathBuf) {
    let mut shell = world_over(name, Seed::Campaign, default_size());
    let quay = shell.flat_note("Places/Quay.md", "splat_type: location", "By the ferry.");
    let gate = shell.world_entry("Places/Gate.md", "location", "");
    shell.open_note(quay);
    shell.click("Text");
    shell.press("ctrl-end");
    let (_, door) = add_from_quay(&mut shell, "Hidden Door");
    shell.press("ctrl-s");
    shell.expect_unclipped("Undo add “Hidden Door”");
    (shell, quay, gate, door)
}

fn place_row(id: Uuid) -> String {
    format!("id:world-note-{}", id.as_u128() as u64)
}

fn undo_hidden_addition(shell: &mut Shell, name: &str) {
    shell.press("ctrl-z");
    shell.expect_contains(&format!("Added “{name}”"));
    shell.expect_contains("Press again to undo.");
    shell.press("ctrl-z");
}

fn move_quay_and_undo(name: &str, leave: bool) {
    let (mut shell, quay, gate, door) = quay_with_link(name);
    let path = shell.campaign().path.join("Places/Quay.md");
    let linked = read_note(&path);
    assert!(linked.contains(" Try [[Hidden Door]]"), "{linked}");
    let made = read_note(&door);
    let open = if leave { gate } else { quay };
    shell.click(&place_row(open));
    // Drag changes Place without opening the dragged note.
    shell.drag_target(&place_row(quay), &place_row(gate));
    shell.expect_world_note(open, "the same reader stays open");
    let moved = read_note(&path);
    assert!(
        moved.contains("splat_in:") && moved.contains("Gate"),
        "{moved}"
    );
    assert!(!shell.has_text(|line| line.contains("The link to “Hidden Door” changed")));
    shell.press("ctrl-z");
    expect_disk(&path, &linked, "Undo of Place keeps the link");
    expect_disk(&door, &made, "Undo of Place keeps the new note");
    undo_hidden_addition(&mut shell, "Hidden Door");
    assert!(!door.exists(), "the addition still has its Undo");
    let back = linked.replace("[[Hidden Door]]", "[[Hidden Door");
    expect_disk(&path, &back, "Undo restores the typed words");
}

#[test]
fn world_link_undo_after_moving_the_open_note() {
    move_quay_and_undo("world-link-move-open", false);
}

#[test]
fn world_link_undo_after_moving_a_note_the_reader_left() {
    move_quay_and_undo("world-link-move-away", true);
}

#[test]
fn world_link_undo_of_two_additions_after_leaving_the_note() {
    let (mut shell, _, gate, door) = quay_with_link("world-link-pair");
    let path = shell.campaign().path.join("Places/Quay.md");
    let made = read_note(&door);
    let (_, walk) = add_from_quay(&mut shell, "Stone Walk");
    shell.press("ctrl-s");
    let linked = read_note(&path);
    assert!(
        linked.contains(" Try [[Hidden Door]] Try [[Stone Walk]]"),
        "{linked}"
    );
    assert!(walk.is_file());
    shell.click(&place_row(gate));
    shell.expect_world_note(gate, "the reader left Quay");
    undo_hidden_addition(&mut shell, "Stone Walk");
    assert!(!walk.exists());
    expect_disk(&door, &made, "the first addition still stands");
    let once = linked.replace("[[Stone Walk]]", "[[Stone Walk");
    expect_disk(&path, &once, "Undo restores the second phrase alone");
    shell.expect_world_note(gate, "Quay stays closed");
    undo_hidden_addition(&mut shell, "Hidden Door");
    assert!(!door.exists() && !walk.exists());
    let twice = once.replace("[[Hidden Door]]", "[[Hidden Door");
    expect_disk(&path, &twice, "Undo restores both typed phrases");
}

#[test]
fn world_text_is_written_where_it_is_read() {
    let mut shell = world("world-text", default_size());
    let iselle = shell.world_entry("NPCs/Iselle.md", "npc", "");
    let wren = shell.world_entry("NPCs/Wren.md", "npc", "");
    shell.reload_index(Some(iselle));
    let campaign = shell.campaign().id;
    let path = shell.campaign().path.join("NPCs/Iselle.md");
    let draft = move |shell: &mut Shell, id: Uuid| {
        shell.read_app(move |app| app.world_page.reader.texts().words(campaign, id))
    };
    let unsaved = move |shell: &mut Shell| {
        shell.read_app(move |app| app.world_page.reader.texts().unsaved(campaign) > 0)
    };
    let writing = |shell: &mut Shell| {
        shell.update(|root, window, cx| root.pages.world.jump.writing(window, cx).is_some())
    };
    shell.show_note(iselle);
    let file = read_note(&path);
    shell.click("Text");
    shell.press("home end up down left right ctrl-home ctrl-end");
    assert!(writing(&mut shell), "the text has the keyboard");
    shell.press("escape");
    assert!(!writing(&mut shell), "Escape leaves the text");
    expect_disk(&path, &file, "a walk writes nothing");
    assert!(!unsaved(&mut shell), "a walk leaves nothing to save");
    shell.click("Text");
    shell.press("ctrl-end");
    let button = shell.expect_unclipped("Sections");
    shell.type_text(" Sails at dawn.");
    expect_disk(&path, &file, "no write per key");
    assert!(unsaved(&mut shell), "the words wait in the draft");
    shell.expect_words("Edited");
    let below = |shell: &mut Shell| shell.text_bounds(|words| words == "File and source");
    let row = below(&mut shell).expect("the row below the text");
    let title = "id:world-title-unsaved";
    shell.expect_no_target(title, "the text saves itself in a moment");
    assert_eq!(shell.expect_unclipped("Sections"), button, "it stays there");
    for _ in 0..3 {
        shell.update(|root, window, cx| {
            root.frame_logic(window, cx);
            cx.notify();
        });
    }
    expect_disk(&path, &file, "the timer waits for the keyboard");
    shell.press("ctrl-z");
    assert!(
        !draft(&mut shell, iselle)
            .unwrap()
            .contains("Sails at dawn."),
        "the timer kept the typing history"
    );
    shell.press("ctrl-y ctrl-s");
    shell.expect_words("Saved");
    assert_eq!(below(&mut shell), Some(row), "a save moves nothing");
    shell.capture("world-text__01-saved__1200x800");
    let saved = read_note(&path);
    assert_eq!(saved, format!("{file} Sails at dawn."), "the text only");
    shell.type_text(" Sails with [[wre");
    shell.press("enter ctrl-s");
    expect_disk(&path, &format!("{saved} Sails with [[Wren]]"), "the picker");
    shell.type_text(" Owes Wren.");
    shell.click_through(&["More actions for Iselle", "Edit in Obsidian"]);
    assert!(
        read_note(&path).contains("Owes Wren."),
        "Edit in Obsidian saves the text first"
    );
    let saved = read_note(&path);
    let edit = ["More actions for Iselle", "Edit in Obsidian"];
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text(" At sea.");
    splat_content_ui::note_draft::FAILING_WRITES.set(Some(28));
    let opened = shell.read(|root| root.opened_files.len());
    shell.click_through(&edit);
    shell.settle();
    let message = "Splat could not save before opening Obsidian.\nNot saved. Disk is full. Free some space on the disk, then try again.";
    assert!(shell.shows_text(message));
    shell.expect_unclipped(title);
    assert_eq!(read_note(&path), saved);
    splat_content_ui::note_draft::FAILING_WRITES.set(None);
    shell.click_through(&edit);
    shell.settle();
    assert!(!shell.shows_text(message));
    assert_eq!(read_note(&path), format!("{saved} At sea."));
    let files = shell.read(|root| root.opened_files.len());
    assert_eq!(
        files,
        opened + 2,
        "Obsidian opens also when the save failed"
    );
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text(" Keeps a map.");
    shell.show_note(wren);
    shell.settle();
    assert!(
        read_note(&path).contains("Keeps a map."),
        "leaving the note saves it"
    );
    shell.show_note(iselle);
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text(" Mine.");
    let on_disk = read_note(&path);
    let outside = on_disk
        .replace("splat_type: npc", "splat_type: npc\nsplat_status: away")
        .replace("Keeps a map.", "Keeps a map. Theirs.");
    std::fs::write(&path, &outside).unwrap();
    shell.press("ctrl-s");
    shell.settle();
    assert!(writing(&mut shell), "a conflict keeps the caret");
    shell.expect_unclipped(title);
    assert!(!shell.shows_text("Saved"));
    shell.type_text(" Still here.");
    shell.type_in("Compare changes", " And here.");
    shell.press("ctrl-s");
    assert!(
        writing(&mut shell)
            && draft(&mut shell, iselle)
                .is_some_and(|words| words.ends_with(" Mine. Still here. And here.")),
        "typing continues at the same caret through the comparison"
    );
    expect_disk(&path, &outside, "nothing written");
    assert!(
        shell.has_target("Overwrite with my draft") && shell.has_target("Use disk version"),
        "the choice shows"
    );
    shell.click("Copy my draft");
    assert!(shell.clipboard_text().is_some_and(|words| {
        words.contains(" Mine. Still here. And here.") && !words.contains(" Theirs.")
    }));
    shell.click("Hide comparison");
    shell.expect_unclipped("Compare changes");
    let unseen = format!("{outside}The harbour closes.\n");
    std::fs::write(&path, &unseen).unwrap();
    shell.click("Overwrite with my draft");
    shell.settle();
    expect_disk(&path, &unseen, "a refused overwrite keeps the file");
    shell.expect_unclipped("Hide comparison");
    shell.expect_contains("The harbour closes.");
    shell.capture("world-text__overwrite-refused__1200x800");
    let outside = format!("{outside}Another outside line.\n");
    std::fs::write(&path, &outside).unwrap();
    shell.click("Overwrite with my draft");
    expect_disk(&path, &outside, "an edit the DM did not see is kept");
    shell.asked_frames();
    assert!(
        shell.has_text(|line| line.contains("Another outside line.")),
        "the comparison shows the new outside edit before the DM chooses"
    );
    shell.click("Overwrite with my draft");
    let overwritten = read_note(&path);
    assert!(
        writing(&mut shell)
            && overwritten.contains("Keeps a map. Mine. Still here. And here.")
            && !overwritten.contains("Theirs.")
            && overwritten.contains("splat_status: away"),
        "Overwrite writes the draft's words and keeps the file's values: {overwritten}"
    );
    shell.click("Undo change to Iselle");
    expect_disk(&path, &outside, "Overwrite's Undo");
    shell.reload_index(None);
    shell.show_note(iselle);
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text(" Lost?");
    let again = outside.replace("Theirs.", "Theirs again.");
    std::fs::write(&path, &again).unwrap();
    shell.press("ctrl-s");
    let mine = draft(&mut shell, iselle).unwrap();
    if shell.has_target("Hide comparison") {
        shell.click("Hide comparison");
    }
    shell.expect_unclipped("Compare changes");
    let again = again.replace("Keeps a map. Theirs again.", "Sailed west.");
    std::fs::write(&path, &again).unwrap();
    shell.click("Use disk version");
    shell.settle();
    assert_eq!(
        draft(&mut shell, iselle),
        Some(mine),
        "a second sync keeps the draft"
    );
    shell.expect_unclipped("Use disk version");
    shell.expect_contains("Sailed west.");
    shell.capture("world-text__changed-again__1200x800");
    shell.click("Use disk version");
    expect_disk(&path, &again, "Reload writes nothing");
    assert!(
        draft(&mut shell, iselle).is_some_and(|words| !words.contains("Lost?")),
        "Reload takes the file's words"
    );
    shell.click("Undo reload Iselle");
    assert!(
        draft(&mut shell, iselle).is_some_and(|words| words.contains("Lost?")),
        "Undo reload gives the words back"
    );
    shell.press("ctrl-s");
    shell.update_app(|app| app.world_page.reader.texts().save_pending());
    expect_disk(&path, &again, "the outside edit waits for the choice");
    shell.click("Overwrite with my draft");
    assert!(
        read_note(&path).contains("Lost?"),
        "the words given back are saved"
    );
    shell.show_note(iselle);
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text(" Typed once.");
    shell.type_in("Add to Log", "Rode north.");
    shell.press("enter");
    let logged = read_note(&path);
    assert!(
        logged.contains("Typed once.") && logged.contains("Rode north."),
        "the typed words are saved first, then the Log line is written: {logged}"
    );
    shell.click("Text");
    shell.press("ctrl-z ctrl-s");
    expect_disk(&path, &logged, "Ctrl+Z does not take back the Log line");

    shell.type_text(" Old draft.");
    let updated = logged.replace("Typed once.", "Edited outside.");
    std::fs::write(&path, &updated).unwrap();
    shell.press("ctrl-s");
    shell.click("Use disk version");
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text(" Keep this.");
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    shell.press("ctrl-z");
    shell.expect_contains("The earlier draft is no longer available.");
    assert!(draft(&mut shell, iselle).is_some_and(|s| s.ends_with(" Keep this.")));
}

#[test]
fn world_broken_note_repair() {
    let mut shell = world("world-broken-note", default_size());
    let path = shell.campaign().path.join("NPCs/Broken.md");
    let id = splat::character::stable_id("NPCs/Broken.md");
    outside::create(
        &path,
        format!("---\nsplat_id: {id}\nsplat_kind: world\nsplat_name: [Broken\n---\n\n# Broken\n"),
    )
    .unwrap();
    shell.reload_index(None);
    // The search finds the file by its name, and makes no second note with that name.
    shell.type_in("Search the world", "broken");
    let row = shell.target_starting("NPCs/Broken.md · ");
    shell.expect_unclipped(&row);
    assert!(!shell.shows_text("No notes match “broken”."));
    shell.expect_no_target("Create “broken”…", "the file has this name");
    shell.press("enter");
    assert!(shell.read_app(|app| app.world_page.repair_open("NPCs/Broken.md")));
    shell.click_through(&["Close note", "Clear world search"]);
    shell.click("1 note cannot be read");
    assert!(shell.read_app(|app| app.world_page.repair_open("NPCs/Broken.md")));
    assert!(shell.has_target("Go to line 4"), "{:?}", probe::names());
    // Escape goes to the pane that has the keyboard, and Notes stays.
    shell.press("ctrl-j");
    assert!(shell.read_app(|app| app.sessions.notes_open));
    shell.click("Go to line 4");
    shell.press("escape");
    assert!(shell.read_app(|app| app.sessions.notes_open));
    assert!(!shell.read_app(|app| app.world_page.repair_open("NPCs/Broken.md")));
    shell.update_app(|app| app.sessions.notes_open = false);
    shell.click_through(&["1 note cannot be read", "Go to line 4"]);
    let fixed = splat::content::formats::fixture(
        "World.md",
        &format!(
            "splat_id: {id}\nsplat_kind: world\nsplat_name: Broken\nsplat_world:\n  type: npc\n"
        ),
        "\n# Broken\n",
    )
    .unwrap();
    shell.update_app(|app| {
        app.world_page.edit_repair(&fixed);
    });
    // Ctrl+S makes no choice between two versions. A chosen draft that is still wrong is back
    // in the editor, with the reason.
    let outside = read_note(&path) + "From a sync.\n";
    std::fs::write(&path, &outside).unwrap();
    shell.press("ctrl-s");
    shell.press("ctrl-s");
    expect_disk(&path, &outside, "the DM did not choose");
    shell.click("Overwrite with my draft");
    shell.expect_target("Replace file", "the confirmation is open");
    let outside = outside + "A second sync.\n";
    std::fs::write(&path, &outside).unwrap();
    shell.reload_index(None);
    shell.expect_no_target(
        "Replace file",
        "a new comparison needs its own confirmation",
    );
    shell.expect_target("Use disk version", "both versions still wait");
    expect_disk(&path, &outside, "the second sync stays");
    let wrong = fixed.replace("splat_name: Broken", "splat_name: [Broken");
    shell.update_app(|app| app.world_page.edit_repair(&wrong));
    shell.click_through(&["Overwrite with my draft", "Replace file"]);
    expect_disk(&path, &outside, "a wrong draft is not written");
    shell.expect_bounds("Repair text", "the editor is back");
    shell.update_app(|app| app.world_page.edit_repair(&fixed));
    let mut shell = shell.reopen("world-broken-note");
    shell.show_page(Page::World);
    assert!(!shell.read_app(|app| app.world_page.repair_open("NPCs/Broken.md")));
    shell.click("Library");
    shell.open_draft("NPCs/Broken.md · World");
    assert!(shell.read_app(|app| app.world_page.repair_open("NPCs/Broken.md")));
    shell.press("ctrl-s");
    assert_eq!(read_note(&path), fixed);
    shell.reload_index(Some(id));
    assert_eq!(shell.selected_world_note(), Some(id));

    let campaign = shell.campaign();
    let draft = |path: &str| format!("---\nsplat_kind: [\n---\nDraft in {path}.\n");
    for path in ["North/Road.md", "South/Road.md"] {
        let file = campaign.path.join(path);
        outside::create(file, "---\nsplat_kind: [\n---\n").unwrap();
        shell.update_app(|app| {
            app.world_page.press_repair(&campaign, path);
            app.world_page.edit_repair(&draft(path));
        });
    }
    shell.click("Library");
    shell.open_draft("North/Road.md · World");
    assert!(shell.read_app(|app| app.world_page.repair_open("North/Road.md")));
    shell.reload_index(None);
    shell.type_in("Search the world", "Broken");
    shell.click("2 notes cannot be read");
    shell.expect_unclipped("North/Road.md");
    shell.click("South/Road.md");
    assert!(shell.read_app(|app| app.world_page.repair_open("South/Road.md")));
    // An editor puts the words of the draft in the file. The draft opens, as a file with no change.
    let road = "North/Road.md";
    std::fs::write(campaign.path.join(road), draft(road)).unwrap();
    shell.click_through(&["2 notes cannot be read", road]);
    shell.expect_bounds("Repair text", "the pane is not empty");
    shell.read_app(|app| {
        let page = &app.world_page;
        let open = page.open_repair().unwrap();
        assert_eq!((&*open.path, open.draft.as_str()), (road, &*draft(road)));
        assert!(!open.dirty(), "the file holds these words");
        let dirty: Vec<_> = page.dirty_repairs().collect();
        assert_eq!(dirty, ["South/Road.md"], "the other draft stays");
    });
    // A file that is gone cannot open: what is open stays, and the keyboard goes to its row.
    let gone = campaign.path.join("West/Ford.md");
    outside::create(&gone, "---\nsplat_kind: [\n---\n").unwrap();
    shell.reload_index(None);
    shell.click("Clear world search");
    std::fs::remove_file(&gone).unwrap();
    for open in ["South/Road.md", "Broken · "] {
        let row = shell.target_starting(open);
        shell.click(&row);
        let file = shell.target_starting("West/Ford.md");
        shell.click(&file);
        shell.expect_contains("West/Ford.md");
        shell.press("shift-tab tab");
        let ring = shell.expect_bounds("Keyboard row", "the keyboard is in the list");
        let row = shell.expect_unclipped(&row);
        assert!(row.contains(&ring.center()), "{open}: {row:?} {ring:?}");
    }
    shell.expect_world_note(id, "the note stays open");

    // A sync removes the only note of a campaign under its repair.
    let mut shell = world_over("world-only-repair", Seed::Campaign, default_size());
    let campaign = shell.campaign();
    let only = campaign.path.join("Road.md");
    std::fs::write(&only, "---\nsplat_kind: [\n---\n").unwrap();
    shell.reload_index(None);
    shell.update_app(|app| {
        app.world_page.press_repair(&campaign, "Road.md");
        app.world_page.edit_repair(&draft("Road.md"));
    });
    std::fs::remove_file(&only).unwrap();
    shell.reload_index(None);
    shell.expect_bounds("Repair text", "the unsaved words stay in view");
    shell.click("Close note");
    shell.expect_words("Repair drafts");
    shell.expect_unclipped("Road.md · Unsaved repair");
    shell.capture_layout("world-only-repair");

    // Keep this draft while the list has many files to repair and one readable note.
    use crate::gui::kit::key_list::take_visits;
    use splat_content::matching::{NAMES_TESTED, POSTINGS_READ};
    let visits = || take_visits() + NAMES_TESTED.replace(0) + POSTINGS_READ.replace(0);
    let mut previous = 0;
    let costs = [(200, 960., 640.), (2_000, 1200., 800.)].map(|(count, width, height)| {
        shell.resize(width, height);
        let path = "Ferry crossing.md";
        let note = shell.flat_note(path, "splat_type: location", "At the quay.\n");
        for n in previous..count {
            let file = campaign.path.join(format!("Harbour/Ferry {n:04}.md"));
            outside::create(file, "---\nsplat_kind: [\n---\n").unwrap();
        }
        previous = count;
        shell.open_note(note);
        shell.replace_in("Search the world", "");
        let heading = format!("Cannot be read {}", crate::design::count(count, "", ""));
        let first = "Harbour/Ferry 0000.md · ";
        let mut costs = Vec::new();
        for (word, status) in [("", "Open"), ("f", "Shut"), ("e", "Locked")] {
            if !word.is_empty() {
                visits();
                shell.insert_text(word);
                shell.settle();
                costs.push(visits());
            }
            shell.expect_target(&heading, "each unreadable file has a row");
            let row = shell.target_starting(first);
            let top = shell.expect_unclipped(&row).top();
            costs.push(shell.sample_frames(1, visits).1);
            let generation = shell.index_generation().unwrap();
            let fields = format!("splat_type: location\nsplat_status: {status}");
            shell.flat_note(path, &fields, "At the quay.\n");
            visits();
            shell.update_app(|app| {
                app.lookup
                    .files_written(crate::lookup::Changed::note(campaign.id, path));
            });
            shell.settle();
            costs.push(visits());
            shell.read_app(|app| {
                let index = app.lookup.index().unwrap();
                assert_eq!(
                    index.changed_since(generation),
                    Some([index.at_path(path).unwrap()].as_slice())
                );
            });
            assert!(shell.target_starting("Ferry crossing · ").contains(status));
            assert_eq!(shell.expect_unclipped(&row).top(), top);
        }
        assert_eq!(shell.read_app(|app| app.world_page.at.search.clone()), "fe");
        shell.capture(&format!("world-repair-search__{count}__{width}x{height}"));

        // A partial name and a folder find the same file regardless of case or word order.
        shell.replace_in("Search the world", "RY 0003 HAR");
        shell.expect_target("Cannot be read 1", "only one file matches");
        let here = "Harbour/Ferry 0003.md";
        let row = shell.target_starting(&format!("{here} · "));
        shell.expect_unclipped(&row);
        shell.press("enter");
        assert!(shell.read_app(|app| app.world_page.repair_open(here)));
        shell.click("Close note");
        shell.replace_in("Search the world", "Ferry 0003");
        shell.expect_no_target("Create “Ferry 0003”…", "this name belongs to a repair");
        shell.replace_in("Search the world", "Missing");
        shell.expect_words("Repair drafts");
        shell.click("Road.md · Unsaved repair");
        assert!(shell.read_app(|app| app.world_page.repair_open("Road.md")));
        shell.click("Close note");
        shell.expect_unclipped("Road.md · Unsaved repair");
        eprintln!("World repair visits at {count} files: {costs:?}");
        costs
    });
    assert!(
        costs.iter().flatten().all(|n| (1..=512).contains(n)),
        "quiet frame, search and save visits at 200 and 2,000 repairs: {costs:?}"
    );
}

/// What a picker answers to a typed name.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Says {
    /// This note has the name, and nothing new can have it.
    Shows(&'static str),
    /// The command for a new note, with its path.
    Makes(&'static str),
    /// The usual new note cannot have this file. A note of another type can.
    Blocks(&'static str),
    /// The name is no choice, and this line says why.
    Line(&'static str),
}

/// Types each name in the search of the open picker `id`. No name writes in the note at `file`.
fn typed_names(
    shell: &mut Shell,
    (way, id): (&str, gpui::ElementId),
    file: &Path,
    names: &[(&str, Says)],
) {
    const CREATE: &str = "No existing note matches.";
    let before = read_note(file);
    for &(name, says) in names {
        shell.press("ctrl-a");
        shell.type_text(name);
        let starts = ["“", "A link cannot", "No choices match", CREATE];
        let line = |words: &String| {
            let ends = ["already exists", "has this name already"];
            starts.iter().any(|start| words.starts_with(start))
                || ends.iter().any(|end| words.contains(end))
        };
        let lines: Vec<_> = shell.visible_words().filter(line).collect();
        let row = |words: &str| Query::child(id.clone(), "list", words).starting();
        let made = row("Create location “").or_else(|| row("Create organization “"));
        let by_type = row("Create by type…").is_some();
        let (makes, why, types) = match says {
            Says::Shows(_) => (None, vec![], false),
            Says::Makes(row) => (Some(row), vec![CREATE], true),
            Says::Blocks(why) => (None, vec![why], true),
            Says::Line(why) => (None, vec![why], false),
        };
        assert_eq!(
            (made.as_deref(), lines, by_type),
            (makes, why.iter().map(ToString::to_string).collect(), types),
            "{way}: {name}"
        );
        // A note that is no choice has no row. The line names it, or the DM typed its name.
        let named = why.first().and_then(|why| why.split(['“', '”']).nth(1));
        let shown = match says {
            Says::Shows(note) => (row(note), Some(note.to_owned())),
            _ => (row(named.unwrap_or(name)), None),
        };
        assert_eq!(shown.0, shown.1, "{way}: {name}");
        if let Says::Line(_) | Says::Blocks(_) = says {
            shell.press("enter");
            assert_eq!(
                read_note(file),
                before,
                "{way}: Enter takes no other note for {name}"
            );
            assert_eq!(
                shell.visible_words().filter(line).count(),
                1,
                "{way}: {name} stays"
            );
        }
    }
    shell.press("escape escape");
}

/// Each picker of a value has one answer to a name: its note, a new note, or why there is none.
#[test]
fn a_typed_name_has_one_answer_in_each_picker() {
    use Says::{Blocks, Line, Makes, Shows};
    const NONE: Says = Line("No choices match. Try fewer words.");
    const HAND: Says = Line("“Gilded Hand” is not a location. Its type is Organization.");
    const PLAIN: Says = Line("“Warehouse” has no type. Give it a type in World first.");
    const SELF: Says = Line("“Rook” is this note.");
    const TAKEN: Says = Line(
        "Organizations/Gilded Hand.md has this name already. Choose “Gilded Hand”, or change the name.",
    );
    // The note of this file has another name. A link finds it by the file.
    const QUAY: Says = Line(
        "Locations/Quay.md has this name already. Choose “The old landing”, or change the name.",
    );
    const BROKEN: Says = Line(
        "Locations/Broken Ford.md has this name already, and Splat cannot read it. Repair that file, or change the name.",
    );
    const PLACE: &[(&str, Says)] = &[
        (
            "Harbor Gate",
            Makes("Create location “Harbor Gate” · Locations/Harbor Gate.md"),
        ),
        (
            "Écluse",
            Makes("Create location “Écluse” · Locations/Écluse.md"),
        ),
        (
            "Harbor #2",
            Makes("Create location “Harbor #2” · Locations/Harbor 2.md"),
        ),
        // The file of the new note is `Palm 2.md`, and links to `Palm 2` lead to the organization.
        ("Palm #2", TAKEN),
        ("Quay", QUAY),
        ("quay", QUAY),
        ("The old landing", Shows("The old landing")),
        ("Broken Ford", BROKEN),
        // The file of an item is no World note. The new note can stand beside it in another folder.
        (
            "Old Toll",
            Blocks("Locations/Old Toll.md already exists. Change the name, then try again."),
        ),
        (
            "old toll",
            Blocks(
                "A link cannot tell Locations/old toll.md from another file of that name. Change the name, then try again.",
            ),
        ),
        (
            "Old Ford",
            Makes("Create location “Old Ford” · Locations/Old Ford.md"),
        ),
        ("Emberfall", Shows("Emberfall")),
        ("EMBERFALL", Shows("Emberfall")),
        ("écho HARBOR", Shows("Écho Harbor")),
        ("Long Marsh", Shows("Long Marsh")),
        ("Gilded Hand", HAND),
        ("Elsewhere/Palm", TAKEN),
        ("gilded hand", HAND),
        ("Palm", HAND),
        ("Warehouse", PLAIN),
        ("Rook", SELF),
        ("type:npc", NONE),
    ];
    let mut shell = world("world-typed-names", default_size());
    shell.world_entry("Locations/Emberfall.md", "location", "");
    shell.world_entry("Locations/Écho Harbor.md", "location", "");
    flat_entry(
        &mut shell,
        "Locations/Quay.md",
        "The old landing",
        "splat_type: location",
        "",
    );
    shell.world_entry("Regions/Long Marsh.md", "region", "");
    let hand = shell.flat_note(
        "Organizations/Gilded Hand.md",
        "splat_type: organization\naliases: [Palm, Palm 2]",
        "",
    );
    let base = shell.campaign().path;
    std::fs::write(base.join("Warehouse.md"), "# Warehouse\n").unwrap();
    let broken = "---\nsplat_kind: [\n---\n";
    std::fs::write(base.join("Locations/Broken Ford.md"), broken).unwrap();
    let toll = splat::content::formats::fixture(
        "Locations/Old Toll.md",
        &format!(
            "splat_id: {}\nsplat_kind: item\nsplat_name: Old Toll\nsplat_item:\n  category: gear\n",
            Uuid::from_u128(901)
        ),
        "\n# Old Toll\n",
    );
    std::fs::write(base.join("Locations/Old Toll.md"), toll.unwrap()).unwrap();
    shell.world_entry("NPCs/Reed.md", "npc", "");
    let rook = shell.flat_note(
        "NPCs/Rook.md",
        "splat_type: npc\nsplat_in: '[[Old Ford]]'\n\
         splat_part_of: ['[[Night Ferry]]', '[[Gilded Hand]]']",
        "Keeps the yard.\n",
    );
    let file = base.join("NPCs/Rook.md");
    let original = read_note(&file);
    shell.open_note(rook);
    shell.choose_menu("Add field", "Home base");
    shell.expect_no_target("Clear value", "there is no value");
    shell.press("escape");
    shell.click("Change Place");
    let heading = shell.unique_text(|words, _| words == "Your own types");
    let heading = heading.expect("the campaign's own types").1;
    let list = |name| Query::child("world-picker-in", "list", name);
    let place = shell.expect_bounds(list("Emberfall"), "a location");
    let region = shell.expect_bounds(list("Long Marsh"), "a note of the campaign's own type");
    assert!(place.top() < heading.top() && heading.top() < region.top());
    assert!(list("Gilded Hand").starting().is_none() && list("Rook").starting().is_none());
    // Part of an organization's name or alias matches a note, but no place. The name is still free.
    let partial = |shell: &mut Shell, view: &str| {
        for words in ["Gilded", "Pal"] {
            shell.press("ctrl-a");
            shell.type_text(words);
            shell.settle();
            if words == "Gilded" {
                shell.capture(&format!("world-typed-names__{view}-place__1200x800"));
            }
            shell.expect_words("No matching place.");
            assert!(!shell.shows_text("No existing note matches."));
            shell.expect_unclipped(&format!("Create location “{words}” · Locations/{words}.md"));
            shell.expect_unclipped("Create by type…");
        }
    };
    partial(&mut shell, "world");
    typed_names(
        &mut shell,
        ("World", "world-picker-in".into()),
        &file,
        PLACE,
    );

    shell.choose_menu("Change Member of", "Add another…");
    let id = "world-picker-part_of".into();
    let member = [
        (
            "Night Watch",
            Makes("Create organization “Night Watch” · Organizations/Night Watch.md"),
        ),
        ("Gilded Hand", Line("“Gilded Hand” is linked here already.")),
        ("palm", Line("“Gilded Hand” is linked here already.")),
        ("Elsewhere/Palm", TAKEN),
        ("Quay", QUAY),
        ("Broken Ford", BROKEN),
        ("emberfall", Shows("Emberfall")),
        ("Warehouse", PLAIN),
        ("Rook", SELF),
    ];
    typed_names(&mut shell, ("Member of", id), &file, &member);

    shell.choose_menu("Add field", "Relationships as text");
    shell.type_text("Guards");
    shell.click("Link a note");
    let id = ("world-relation", rook.as_u128() as u64).into();
    let link = [
        ("Harbor Gate", NONE),
        ("emberfall", Shows("Emberfall")),
        ("Warehouse", PLAIN),
        ("Rook", SELF),
    ];
    typed_names(&mut shell, ("Link a note", id), &file, &link);
    shell.press("escape");
    shell.click("Discard relationships");

    shell.show_note(hand);
    shell.click("Add member");
    let member = [
        ("Harbor Gate", NONE),
        ("reed", Shows("Reed")),
        ("rook", Line("“Rook” is linked here already.")),
        (
            "Emberfall",
            Line("“Emberfall” is not an NPC. Its type is Location."),
        ),
    ];
    typed_names(
        &mut shell,
        ("Add member", "world-add-member".into()),
        &file,
        &member,
    );

    shell.click_through(&["New ▾", "NPC…"]);
    shell.click("Place for new note");
    let new = [
        ("Harbor Gate", NONE),
        ("emberfall", Shows("Emberfall")),
        (
            "Long Marsh",
            Line("“Long Marsh” is not a location. Its type is Region."),
        ),
        ("Warehouse", PLAIN),
    ];
    shell.expect_no_target("Clear place", "there is no place");
    typed_names(
        &mut shell,
        ("New note", "world-new-place".into()),
        &file,
        &new,
    );
    shell.click("Cancel");

    shell.show_page(Page::Sessions);
    look_up(&mut shell, "Rook");
    shell.edit_fields();
    shell.click("Change Place");
    partial(&mut shell, "lookup");
    typed_names(
        &mut shell,
        ("Lookup", "lookup-world-picker-in".into()),
        &file,
        PLACE,
    );
    shell.click("Close Lookup");

    // The form for another type has the same rule as the list.
    shell.show_page(Page::World);
    shell.open_note(rook);
    shell.type_in("Change Place", "Old Toll");
    shell.choose_menu("Create by type…", "Organization");
    shell.expect_contains("A note of type Organization cannot be a place.");
    shell.click("Create and link");
    assert_eq!(read_note(&file), original);
    assert!(!base.join("Organizations/Old Toll.md").exists());
    shell.choose_menu("Choose linked type", "Another type…");
    shell.insert_text("city/town");
    shell.press("enter");
    shell.expect_contains("“city/town” cannot be a type.");
    shell.expect_no_target("Use “city/town”", "a note cannot keep it");
    shell.press("ctrl-a");
    shell.insert_text("region");
    shell.press("enter");
    shell.click("Create and link");
    assert!(read_note(&file).contains("splat_in: '[[Regions/Old Toll|Old Toll]]'"));
    let toll = read_note(base.join("Regions/Old Toll.md"));
    assert!(toll.contains("splat_type: region"), "{toll}");
    shell.click("Undo change to Place");
    assert_eq!(read_note(&file), original);

    // A link that finds no note finds the new one. Its words stay. A file that a sync put there
    // stays too, and the keyboard stays in the search.
    for (label, name, made) in [
        ("Place", "Old Ford", "Locations/Old Ford.md"),
        ("Member of", "Night Ferry", "Organizations/Night Ferry.md"),
    ] {
        shell.reload_index(Some(rook));
        shell.click(&format!("Change {label}"));
        if label == "Member of" {
            shell.click(Query::menu("Add another…"));
        }
        shell.type_text(name);
        std::fs::write(base.join(made), "From a sync.\n").unwrap();
        shell.press("enter");
        shell.expect_contains(&format!("{made} already exists."));
        assert_eq!(read_note(base.join(made)), "From a sync.\n");
        std::fs::remove_file(base.join(made)).unwrap();
        shell.press("ctrl-a");
        shell.type_text(name);
        shell.press("enter");
        assert_eq!(read_note(&file), original, "{label}");
        assert!(base.join(made).exists(), "{made}");
        shell.expect_contains(&format!("Created “{name}”. Saved in {made}."));
        shell.expect_bounds(Query::link(name), "the value leads to its note");
        shell.press("enter");
        match label {
            "Place" => shell.expect_bounds("Find a location", "the keyboard is on Change Place"),
            _ => shell.expect_bounds(Query::menu("Add another…"), "or on Change Member of"),
        };
        shell.press("escape");
        shell.click(&format!("Undo create {name}"));
        assert_eq!(read_note(&file), original, "{label}: Undo");
        assert!(!base.join(made).exists(), "{made}: Undo");
    }

    // The place of a note that is in a region: the new place is in no note of another type.
    let ember = shell.world_entry(
        "Locations/Emberfall.md",
        "location",
        "  in: '[[Long Marsh]]'\n",
    );
    shell.open_note(ember);
    shell.type_in("Change Place", "Harbor Gate");
    let template = base.join("Sessions/Templates/Location.md");
    outside::create(&template, [0xff]).unwrap();
    shell.press("enter");
    assert!(!base.join("Locations/Harbor Gate.md").exists());
    shell.repair_template(&template, None);
    assert!(!base.join("Locations/Harbor Gate.md").exists());
    shell.expect_contains("Create location “Harbor Gate”");
    shell.press("enter");
    assert!(read_note(base.join("Locations/Emberfall.md")).contains("splat_in: '[[Harbor Gate]]'"));
    let gate = read_note(base.join("Locations/Harbor Gate.md"));
    assert!(!gate.contains("splat_in"), "{gate}");

    // Keep exact names, prefixes, whole words and other matches in that
    // order within each part. An alias in the other part can veto Enter.
    let places = [
        shell.world_entry("Locations/Këll.md", "location", ""),
        shell.flat_note(
            "Locations/Rafter.md",
            "splat_type: location\naliases: [Këll Ford]",
            "",
        ),
        shell.world_entry("Locations/The Këll Watch.md", "location", ""),
        shell.world_entry("Locations/Darkëll.md", "location", ""),
        shell.flat_note(
            "Regions/Basin.md",
            "splat_type: region\naliases: [Këll]",
            "",
        ),
    ];
    shell.reload_index(Some(ember));
    shell.read(|root| {
        use kit::PickerSource as _;
        for (omit, count, active) in [(ember, 5, None), (places[4], 4, Some(0))] {
            let source = super::reader::place_choices(omit);
            let found = source.find(root, "këll");
            assert_eq!(source.count(&found), count);
            assert_eq!(source.second_part(&found), Some((4, "Your own types")));
            let rows = source.rows(root, &found, 0..count);
            assert!(
                rows.iter()
                    .map(|row| row.key)
                    .eq(places[..count].iter().copied())
            );
            assert!(rows[1].words.starts_with("Këll Ford → Rafter"));
            assert_eq!(source.preselect(root, &found, "këll"), active);
        }
    });
}

#[test]
fn world_escape_closes_a_picker() {
    let mut shell = world("world-escape", default_size());
    shell.world_entry("Locations/Old Yard.md", "location", "");
    let rook = shell.flat_note(
        "NPCs/Rook.md",
        "splat_type: npc\nsplat_in: '[[Old Yard]]'",
        "Keeps the yard.\n",
    );
    shell.world_entry("Locations/North/Gate House.md", "location", "");
    shell.world_entry("Locations/South/Gate House.md", "location", "");
    let salt_pan = |shell: &mut Shell, folder: &str, kind: &str, alias: &str| {
        let fields = format!("splat_type: {kind}\naliases: [{alias}]");
        shell.flat_note(&format!("{folder}/Salt Pan.md"), &fields, "");
    };
    salt_pan(&mut shell, "Locations", "location", "Pan Wharf");
    let path = shell.campaign().path.join("NPCs/Rook.md");
    shell.open_note(rook);
    shell.show_note(rook);
    // Two notes with one name wait for a choice, also in two parts of the list and for a part of it.
    // The second one can come from a sync while the first one is marked.
    let original = read_note(&path);
    shell.type_in("Change Place", "salt");
    salt_pan(&mut shell, "Regions", "region", "Pan District");
    shell.reload_index(Some(rook));
    shell.press("enter");
    assert_eq!(read_note(&path), original, "the mark went with the sync");
    // So does a note whose title is an alias of the first one.
    let fields = "splat_type: location\naliases: [Reed Marsh]";
    shell.flat_note("Locations/Reed Bank.md", fields, "");
    shell.world_entry("Regions/Reed Marsh.md", "region", "");
    // And two notes with one alias, also when it is written with a blank at its end.
    for (path, kind) in [
        ("Locations/Old Stile.md", "location"),
        ("Regions/Low Acre.md", "region"),
    ] {
        let fields = format!("splat_type: {kind}\naliases: ['Fen Road ']");
        shell.flat_note(path, &fields, "");
    }
    shell.reload_index(Some(rook));
    for words in [
        "fen",
        "fen road",
        "reed",
        "reed marsh",
        "salt",
        "pan",
        "salt pan",
    ] {
        shell.press("ctrl-a");
        shell.type_text(words);
        shell.press("enter");
        assert_eq!(read_note(&path), original, "{words}");
    }
    shell.press("enter");
    let saved = read_note(&path);
    assert!(saved.contains("[[Locations/Salt Pan"), "{saved}");
    // A blank alias is no name, so these two share none.
    for (path, kind) in [
        ("Locations/Elm.md", "location"),
        ("Regions/Elm Field.md", "region"),
    ] {
        shell.flat_note(path, &format!("splat_type: {kind}\naliases: ['']"), "");
    }
    shell.reload_index(Some(rook));
    shell.click("Change Place");
    shell.type_text("elm");
    shell.press("enter");
    let saved = read_note(&path);
    assert!(saved.contains("[[Locations/Elm|Elm]]"), "{saved}");
    shell.reload_index(Some(rook));
    shell.click("Change Place");
    assert!(shell.read_app(|app| app.world_page.reader.picker.is_some()));
    shell.type_text("gate house");
    let original = std::fs::read(&path).unwrap();
    shell.key_down("enter");
    shell.repeat_key("enter");
    shell.key_down("enter");
    shell.key_up("enter");
    shell.settle();
    shell.expect_unclipped("Find a location");
    assert_eq!(
        std::fs::read(&path).unwrap(),
        original,
        "a tie waits for a choice"
    );
    shell.press("down enter");
    let saved = read_note(&path);
    assert!(
        saved.contains("[[Locations/South/Gate House|Gate House]]"),
        "the second Gate House, by its file: {saved}"
    );
    shell.reload_index(None);
    shell.click("Change Place");
    shell.expect_bounds("Find a location", "its search is open");
    shell.press("escape");
    assert!(shell.read_app(|app| app.world_page.reader.picker.is_none()));
    shell.expect_no_target("Find a location", "and its search");
    assert_eq!(shell.selected_world_note(), Some(rook));
    shell.press("enter");
    shell.expect_bounds(
        "Find a location",
        "Escape gave the keyboard to Change Place",
    );
    shell.press("escape");
    shell.choose_menu("Add field", "Relationships as text");
    for (role, folder) in [("Guards", "North"), ("Avoids", "South")] {
        shell.type_text(role);
        shell.type_in("Link a note", "Gate House");
        shell.expect_no_target("Discard relationships", "the search is part of the field");
        shell.click(&format!(
            "Gate House · Location · Locations/{folder}/Gate House.md"
        ));
    }
    shell.press("enter");
    let saved = read_note(&path);
    assert!(
        saved.contains("Guards [[Locations/North/Gate House|Gate House]]")
            && saved.contains("Avoids [[Locations/South/Gate House|Gate House]]"),
        "{saved}"
    );
    shell.reload_index(Some(rook));
    shell.capture("world-escape__02-relationships__1200x800");
    shell.expect_words(
        "Set Relationships for Rook to “Guards Gate House (North), Avoids Gate House (South)”.",
    );
    shell.type_in("Search the world", "North");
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
    shell.expect_world_note(rook, "no automatic choice between namesakes");
    std::fs::write(shell.campaign().path.join("Warehouse.md"), "# Warehouse\n").unwrap();
    shell.reload_index(Some(rook));
    shell.type_in("Change Place", "Warehouse");
    shell.capture("world-escape__01-no-choice__1200x800");
    // The removal stands under the places. Up from the search reaches it.
    shell.press("ctrl-a backspace");
    let last = shell.expect_bounds("Place choices", "the places");
    let clear = shell.expect_unclipped("Clear value");
    assert!(clear.top() >= last.bottom(), "{clear:?} is under {last:?}");
    let before = read_note(&path);
    shell.press("up enter");
    let saved = read_note(&path);
    assert!(!saved.contains("splat_in: '[["), "{saved}");
    shell.click("Undo change to Place");
    assert_eq!(read_note(&path), before);
}

#[test]
fn world_note_renamed_takes_the_file_name() {
    let mut shell = world("world-note-renamed", default_size());
    let rook = shell.world_entry("NPCs/Rook Ambry.md", "npc", "");
    let root_path = shell.campaign().path;
    std::fs::rename(
        root_path.join("NPCs/Rook Ambry.md"),
        root_path.join("NPCs/Rook Vale.md"),
    )
    .unwrap();
    let links = "See [[Rook Vale]], [[NPCs/Rook Vale#Past|the rook]] and ![[rook vale]].\n";
    std::fs::write(root_path.join("Harbor.md"), format!("# Harbor\n\n{links}")).unwrap();
    std::fs::write(root_path.join("Quay.md"), "# Quay\n\n[[Rook]] waits.\n").unwrap();
    std::fs::write(root_path.join("Tower.md"), "Rook Ambry waits.\n").unwrap();
    shell.open_note(rook);
    assert!(shell.has_target("Rename the file to Rook Ambry.md"));
    let harbor = || read_note(root_path.join("Harbor.md"));
    shell.click("Rename the file to Rook Ambry.md");
    assert_eq!(
        harbor(),
        "# Harbor\n\nSee [[Rook Ambry]], [[NPCs/Rook Ambry#Past|the rook]] and ![[Rook Ambry]].\n"
    );
    assert!(root_path.join("NPCs/Rook Ambry.md").exists());
    shell.click("Undo rename file");
    assert_eq!(harbor(), format!("# Harbor\n\n{links}"));
    assert!(root_path.join("NPCs/Rook Vale.md").exists());
    assert_eq!(
        read_note(root_path.join("Quay.md")),
        "# Quay\n\n[[Rook]] waits.\n"
    );
    shell.open_note(rook);
    let file = root_path.join("NPCs/Rook Vale.md");
    let before = read_note(&file);
    let outside = before.replace("Rook Ambry", "Corin");
    assert_ne!(outside, before);
    std::fs::write(&file, &outside).unwrap();
    shell.click("Rename the note to Rook Vale");
    expect_disk(&file, &outside, "the old question cannot replace Corin");
    shell.wait_until("the question now refers to Corin", |root| {
        let Some(index) = root.app.lookup.index() else {
            return false;
        };
        index
            .position(rook)
            .is_some_and(|at| index.items[at].entry.name == "Corin")
    });
    shell.expect_target(
        "Rename the file to Corin.md",
        "the choice follows the new name",
    );
    std::fs::write(&file, &before).unwrap();
    shell.open_note(rook);
    shell.click("Rename the note to Rook Vale");
    let text = read_note(&file);
    assert!(text.contains("splat_name: Rook Vale"), "{text}");
    // Tower uses the old name without a link.
    shell.expect_words("Name changed to Rook Vale. “Rook Ambry” stays as an alias.");
    std::fs::write(
        &file,
        text.replace("splat_name: Rook Vale", "splat_name: Rooke"),
    )
    .unwrap();
    shell.click("Undo change to Name");
    shell.expect_contains("The property “Name” changed.");
    std::fs::write(&file, &text).unwrap();
    shell.reload_index(None);
    let tower = note_id(&mut shell, "Tower");
    let leads = shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        index
            .mentions_of(rook)
            .contains(&index.position(tower).unwrap())
    });
    assert!(leads, "Tower still leads to the note");
    // The id of Quay comes from its path. Lookup follows the note there and back.
    let quay = note_id(&mut shell, "Quay");
    shell.open_note(quay);
    shell.update_app(|app| app.lookup.open_id(quay));
    let open = |shell: &mut Shell| {
        shell.reload_index(None);
        shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            let at = index.position(app.lookup.current_id()?)?;
            Some(index.items[at].entry.path.clone())
        })
    };
    assert_eq!(open(&mut shell).as_deref(), Some("Quay.md"));
    // With an NPC over the note, the NPC stays, and Back goes to the note.
    for npc in [false, true] {
        if npc {
            shell.update_app(|app| app.lookup.generate());
        }
        shell.click_through(&["id:world-file-more", "Rename…"]);
        shell.replace_in("New name", "Wharf");
        shell.press("enter");
        assert_eq!(open(&mut shell).as_deref(), Some("Wharf.md"), "npc: {npc}");
        let shows_npc = shell.read_app(|app| app.lookup.showing() == Showing::Generated);
        assert_eq!(shows_npc, npc);
        if npc {
            shell.update_app(|app| app.lookup.go(Step::Back));
            let showing = shell.read_app(|app| app.lookup.showing());
            assert!(matches!(showing, Showing::Entry(_)), "{showing:?}");
            assert_eq!(open(&mut shell).as_deref(), Some("Wharf.md"));
        }
        shell.update_app(|app| {
            let files = &mut app.world_page.files;
            let mut acts = files.acts.newest_first();
            let rename = acts.find(|act| act.undo.as_deref() == Some("Undo rename Wharf"));
            let id = rename.expect("the rename").id;
            drop(acts);
            let undone = crate::design::acts::undo(files, |files| &mut files.acts, id);
            assert_eq!(undone, None);
        });
        assert_eq!(open(&mut shell).as_deref(), Some("Quay.md"), "npc: {npc}");
    }
    // An entry with a link to the note has a draft in Library: the rename would change its file.
    let lantern = root_path.join("Items/Lantern.md");
    let saved = crate::library::note_text("Lantern", "item", None) + "\nOf [[Rook Vale]].\n";
    outside::create(&lantern, &saved).unwrap();
    shell.reload_index(None);
    shell.click("Library");
    shell.wait_until("the Library is read", |root| root.app.library.settled());
    shell.click("id:library-search");
    shell.insert_text("Lantern");
    let row = shell.target_starting("Lantern · ");
    shell.click(&row);
    shell.click("Markdown");
    shell.press("ctrl-end");
    shell.type_text("Mine.");
    assert!(shell.library_dirty());
    shell.click("World");
    let refused = |shell: &mut Shell| {
        shell.open_note(rook);
        shell.click_through(&["id:world-file-more", "Rename…"]);
        shell.replace_in("New name", "Rook Ash");
        shell.press("enter");
        shell.expect_words("Items/Lantern.md has unsaved words. Save or discard them first.");
        assert_eq!(read_note(&lantern), saved);
        assert_eq!(harbor(), format!("# Harbor\n\n{links}"));
        assert!(root_path.join("NPCs/Rook Vale.md").exists());
    };
    refused(&mut shell);
    let draft = |app: &crate::Splat| {
        let mut words = app.library.draft_words();
        words.any(|(_, words)| words.contains("Mine."))
    };
    assert!(shell.library_dirty() && shell.read_app(draft));
    shell.press("escape");
    let mut shell = shell.reopen("world-note-renamed");
    shell.show_page(Page::World);
    assert!(shell.read_app(|app| app.library.loaded.is_none()));
    refused(&mut shell);
    shell.capture("world-note-renamed__01-waiting-library-draft__1200x800");
    shell.press("escape");
    // An unrelated note can still move while the draft waits.
    shell.open_note(quay);
    shell.press("f2");
    shell.replace_in("New name", "Wharf");
    shell.press("enter");
    assert!(root_path.join("Wharf.md").exists());
    shell.click("Library");
    shell.wait_until("the Library is read", |root| root.app.library.settled());
    assert!(shell.library_dirty() && shell.read_app(draft));
}

#[test]
fn world_rows_go_to_another_place() {
    let mut shell = world_over("world-moves", Seed::Campaign, small_size());
    let keep = shell.world_entry("Locations/Ashfall Keep.md", "location", "");
    let hall = "  in: '[[Ashfall Keep]]'\n";
    let hall = shell.world_entry("Locations/Long Hall.md", "location", hall);
    let rook = shell.world_entry("NPCs/Rook Ambry.md", "npc", "");
    shell.reload_index(None);
    shell.open_note(keep);
    let row = |id: Uuid| format!("id:world-note-{}", id.as_u128() as u64);
    let place = |shell: &mut Shell, id: Uuid| {
        shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            index.place_of(id).map(|at| index.items[at].entry.id)
        })
    };
    let path = shell.campaign().path.join("NPCs/Rook Ambry.md");
    let before = std::fs::read(&path).unwrap();
    assert!(shell.drag_starts(&row(rook)), "a row drags");
    shell.drag_target(&row(rook), &row(hall));
    shell.reload_index(Some(rook));
    assert_eq!(place(&mut shell, rook), Some(hall), "the drag moved it");
    shell.expect_world_note(keep, "the open note stays");
    shell.capture("world-moves");
    shell.click("Undo change to Place");
    assert_eq!(
        std::fs::read(&path).unwrap(),
        before,
        "one Undo gives the file back"
    );
    shell.reload_index(Some(rook));
    shell.right_click(&row(rook));
    shell.click("Move to…");
    shell.type_text("Long Hall");
    shell.press("enter");
    shell.reload_index(Some(rook));
    assert_eq!(place(&mut shell, rook), Some(hall), "the menu moved it");
    // The menu of the title has the order of a row menu, and the same way to another place.
    shell.open_note(rook);
    shell.click("More actions for Rook Ambry");
    let items = [
        "Move to…",
        "Add to canvas",
        "Open in Lookup",
        "Copy link",
        "Edit in Obsidian",
        "Show file",
        "Rename…",
        "Delete note",
    ];
    let tops = items.map(|item| shell.expect_bounds(Query::menu(item), item).top());
    assert!(tops.is_sorted(), "{tops:?}");
    shell.capture("world-title-menu");
    shell.click("Move to…");
    shell.type_text("Ashfall Keep");
    shell.press("enter");
    shell.reload_index(Some(rook));
    assert_eq!(place(&mut shell, rook), Some(keep), "the title moved it");
    let undo = "Undo change to Place";
    shell.expect_unclipped(undo);
    // A place that is only text opens the same list, from the value and from the menu.
    let text = read_note(&path);
    let line = text.lines().find(|line| line.starts_with("splat_in:"));
    let line = line.expect("the place").to_owned();
    std::fs::write(&path, text.replace(&line, "splat_in: Drowned Hall")).unwrap();
    shell.reload_index(Some(rook));
    shell.expect_contains("Drowned Hall");
    shell.expect_unclipped(Query::from("No linked place 1").role(gpui::Role::Button));
    assert!(!shell.shows_text("Place not found"));
    shell.expect_no_target(undo, "the file superseded the saved Place");
    shell.click("Recent actions");
    shell.expect_unclipped(undo);
    shell.press("escape");
    shell.click("Change Place");
    shell.expect_target("Find a location", "Change Place opens the list");
    shell.capture("world-text-place");
    shell.press("escape");
    shell.choose_menu("More actions for Rook Ambry", "Move to…");
    shell.type_text("Ashfall Keep");
    shell.press("enter");
    shell.reload_index(Some(rook));
    assert_eq!(place(&mut shell, rook), Some(keep), "text became a link");
    // A place that Splat cannot read blocks the move with its reason, in the row and in the title.
    let text = read_note(&path);
    let line = text.lines().find(|line| line.starts_with("splat_in:"));
    let text = text.replace(line.expect("the place"), "splat_in:\n  x: 1");
    std::fs::write(&path, text).unwrap();
    shell.reload_index(Some(rook));
    let why = "Use one place name or link. Correct it in Obsidian first.";
    shell.open_note(keep);
    assert!(!shell.has_text(|text| text.contains(why)));
    shell.scroll_into_view(&row(rook));
    shell.right_click(&row(rook));
    shell.expect_contains(why);
    shell.press("escape");
    shell.open_note(rook);
    shell.click("More actions for Rook Ambry");
    let item = shell.expect_bounds(Query::menu("Move to…"), "the title menu");
    let says = |text: &str, at: Bounds<Pixels>| text.contains(why) && item.contains(&at.center());
    assert!(shell.unique_text(says).is_some(), "the title says it too");
    shell.press("escape");
    shell.right_click(&row(keep));
    shell.click("Move to…");
    shell.type_text("Long Hall");
    shell.press("enter");
    shell.expect_contains("This would create a place loop.");
    // The refused choice stays open with its reason. The first press outside only closes it.
    shell.right_click(&row(hall));
    shell.expect_no_target("New NPC here…", "the press closed the list of places");
    shell.right_click(&row(hall));
    shell.click("New NPC here…");
    let named = shell.read_app(|app| {
        let form = app.world_page.new_form().unwrap();
        (form.kind.clone(), form.place.as_ref().unwrap().name.clone())
    });
    assert_eq!(named, ("npc".into(), "Long Hall".into()));
}

#[test]
fn a_log_draft_waits_for_the_files_that_share_its_note_id() {
    use super::reader::Host;
    for (host, name) in [
        (Host::World, "world-log-copies"),
        (Host::Lookup, "lookup-log-copies"),
    ] {
        let rooms = harness::layouts(name, Seed::Campaign, |shell| {
            let file = "Factions/Garrow Watch.md";
            let other = "Factions/Garrow Watch copy.md";
            let prose = "A watchman takes the north bridge at dusk.\n\n".repeat(90);
            let id = shell.flat_note(file, "splat_type: faction", &prose);
            let root = shell.campaign().path;
            let original = root.join(file);
            let copy = root.join(other);
            let before = read_note(&original);
            if host == Host::Lookup {
                shell.show_page(Page::Party);
                shell.reload_index(Some(id));
                look_up(shell, "Garrow Watch");
            } else {
                shell.show_page(Page::World);
                shell.open_note(id);
            }
            let words = "The bridge is clear.";
            shell.type_in("Add to Log", words);
            std::fs::copy(&original, &copy).unwrap();
            shell.reload_index(None);
            shell.settle();
            shell.expect_contains("These files have the same note ID");
            shell.expect_contains(file);
            shell.expect_contains(other);
            assert!(!shell.has_text(|s| s.contains("was deleted")));
            let check = "Check copies of Garrow Watch";
            shell.expect_unclipped(check);
            shell.expect_unclipped("Copy my draft");
            shell.expect_unclipped("Discard");
            let separate = "Make Garrow Watch copy.md a separate note";
            let second = "Make Garrow Watch.md a separate note";
            let choices = |shell: &mut Shell, others: &[&str]| {
                let first = shell.expect_unclipped(separate);
                let draft = shell.expect_unclipped(check);
                for action in others {
                    let button = shell.expect_unclipped(*action);
                    assert!(button.top() > first.top() && button.bottom() < draft.top());
                }
                shell.expect_unclipped("Copy my draft");
                shell.expect_unclipped("Discard");
            };
            let expanded = if host == Host::Lookup {
                choices(shell, &[second]);
                let row = shell.read_app(|app| app.lookup.here.highlight.unwrap());
                shell.expect_unclipped(&format!("id:lookup-result-{row}"));
                shell.expect_unclipped("Results").size.height
            } else {
                Pixels::ZERO
            };
            shell.capture_layout(name);
            shell.click(check);
            let expand = |shell: &mut Shell| {
                let open = shell.read_app(|app| app.lookup.entry_to_open().unwrap().file);
                assert_eq!(open.path, other);
                let recent = shell.read_app(|app| app.lookup.recent_to_keep());
                shell.click("Show the results");
                shell.settle();
                let row = shell.read_app(|app| {
                    let lookup = &app.lookup;
                    assert_eq!(lookup.entry_to_open().unwrap().file, open);
                    assert_eq!(lookup.recent_to_keep(), recent);
                    let row = (0..lookup.result_count())
                        .find(|&row| lookup.result_row(row).unwrap().file.as_ref() == Some(&open))
                        .expect("the open file is among the results");
                    assert_eq!(lookup.here.highlight, Some(row), "mark the open copy");
                    let marked = lookup.result_row(row).unwrap();
                    assert!(marked.selected);
                    assert_eq!(marked.file.as_ref(), Some(&open));
                    row
                });
                shell.expect_unclipped(&format!("id:lookup-result-{row}"));
            };
            if host == Host::Lookup {
                shell.expect_unclipped("Show the results");
                choices(shell, &[second]);
                expand(shell);
                choices(shell, &[second]);
                shell.capture_layout("lookup-log-copies-two-results");
                shell.click(check);
            }
            shell.scroll_into_view(separate);
            shell.expect_contains("2 files share this ID.");
            shell.expect_contains("Path links still open the same files.");
            shell.expect_contains("A name can match several notes.");
            for (at, action, changed, kept) in
                [(0usize, separate, other, file), (1, second, file, other)]
            {
                let button = shell.expect_unclipped(action);
                let key = host.id(("world-separate", at));
                shell.expect_unclipped(Query::under(key, "label:Separate"));
                assert_eq!(shell.drawn_in(button), "Separate");
                assert!(
                    shell.drawn_words().iter().any(|(words, bounds)| {
                        words == changed
                            && bounds.left() >= button.right()
                            && bounds.top() < button.bottom()
                            && bounds.bottom() > button.top()
                    }),
                    "show the whole path beside {action}"
                );
                shell.expect_contains(&format!("{kept} keeps the ID. Save the Log draft there."));
            }
            // The message follows the content, even when no note is open. Measure the
            // reader once Check copies has opened the long note above the message.
            shell.capture_layout(&format!("{name}-repair"));
            let room = shell.update(|root, _, _| {
                let shown = host.reader(root).showing().expect("a copy is open");
                host.jump(root).scroll(shown).bounds().size
            });
            // The file the reader opened now has a third claimant. Separate a file
            // with the same name and keep the other two choices in this reader.
            let third = "South/Garrow Watch.md";
            outside::create(root.join(third), &before).unwrap();
            shell.reload_index(None);
            shell.settle();
            shell.screen_reader();
            shell.expect_contains("3 files share this ID.");
            shell.expect_contains("2 files will still share the ID. The Log draft waits.");
            let others = [
                "Make Factions/Garrow Watch.md a separate note",
                "Make South/Garrow Watch.md a separate note",
            ];
            if host == Host::Lookup {
                shell.expect_unclipped("Show the results");
                choices(shell, &others);
            }
            for path in [file, third] {
                let action = format!("Make {path} a separate note");
                shell.scroll_into_view(&action);
                let button = shell.expect_unclipped(&action);
                shell.accessible("Button", &action);
                assert_eq!(shell.drawn_in(button), "Separate");
                assert!(shell.drawn_words().iter().any(|(words, bounds)| {
                    words == path
                        && bounds.left() >= button.right()
                        && bounds.top() < button.bottom()
                        && bounds.bottom() > button.top()
                }));
            }
            shell.capture_layout(&format!("{name}-three"));
            let three = if host == Host::Lookup {
                expand(shell);
                choices(shell, &others);
                let height = shell.expect_unclipped("Results").size.height;
                shell.capture_layout("lookup-log-copies-three-results");
                shell.click(check);
                height
            } else {
                Pixels::ZERO
            };
            shell.click("Make South/Garrow Watch.md a separate note");
            shell.reload_index(None);
            shell.settle();
            shell.expect_contains("2 files share this ID.");
            shell.expect_target(separate, "the remaining repairs stay in the reader");
            expect_disk(&original, &before, "the Log still waits");
            expect_disk(&copy, &before, "the second file still has the shared ID");
            assert_ne!(read_note(root.join(third)), before);
            shell.click(separate);
            shell.reload_index(Some(id));
            expect_disk(&original, &before, "repair does not submit the draft");
            let repaired = read_note(&copy);
            assert_ne!(before, repaired, "the copy has a new ID");
            if host == Host::Lookup {
                shell.update_and_notify(|root| root.app.lookup.open_id(id));
            } else {
                shell.show_note(id);
            }
            shell.click("Log line for Garrow Watch");
            shell.press("enter");
            assert!(read_note(&original).contains(words));
            expect_disk(&copy, &repaired, "only the original gets the line");

            shell.type_in("Add to Log", "A second line.");
            std::fs::remove_file(&original).unwrap();
            shell.reload_index(None);
            shell.settle();
            shell.expect_contains("was deleted");
            shell.expect_no_target(check, "the copy no longer has that ID");
            shell.click("Copy my draft");
            assert_eq!(shell.clipboard_text().as_deref(), Some("A second line."));
            (room, expanded, three)
        });
        if host == Host::Lookup {
            let two = rooms.map(|view| view.1);
            let three = rooms.map(|view| view.2);
            assert!(
                two.minimum < two.narrow
                    && two.minimum < two.compact
                    && three.minimum < three.compact
                    && three.compact < three.desktop,
                "a taller panel shows more matches beside the repairs: {two:?} {three:?}"
            );
        }
        let rooms = rooms.map(|view| view.0);
        assert!(
            rooms.minimum.height < rooms.narrow.height && rooms.desktop.height < rooms.tall.height,
            "{name}: a taller reader shows more of the copy above the draft: {rooms:?}"
        );
        assert!(
            rooms.minimum.width < rooms.desktop.width && rooms.desktop.width <= rooms.full_4k.width,
            "{name}: a wider reader gives the paths more room: {rooms:?}"
        );
    }
}

#[test]
fn world_note_duplicated_offers_each_repair() {
    let mut shell = world_over("world-note-duplicated", Seed::Campaign, default_size());
    let guard = note_id(&mut shell, "Guard");
    let rook = shell.world_entry(
        "NPCs/Rook Ambry.md",
        "npc",
        &format!("  creature: {{id: {guard}}}\n"),
    );
    let root_path = shell.campaign().path;
    let original = root_path.join("NPCs/Rook Ambry.md");
    let copy = root_path.join("NPCs/Rook Ambry copy.md");
    shell.reload_index(Some(rook));
    let row = format!("id:world-note-{}", rook.as_u128() as u64);
    shell.click(&row);
    let before = read_note(&original);
    std::fs::copy(&original, &copy).unwrap();
    shell.reload_index(None);
    shell.click(&format!(
        "Rook Ambry.md · {} Same note in two files",
        crate::gui::icons::WARN
    ));
    shell.click("Make Rook Ambry copy.md a separate note");
    shell.wait_until("the repair gives the copy its own identity", |root| {
        root.app
            .lookup
            .index()
            .is_some_and(|index| index.duplicate_world.is_empty())
    });
    expect_disk(&original, &before, "the original keeps its bytes");
    let undo = "Undo separate Rook Ambry copy.md";
    assert!(shell.has_target(undo), "{:?}", probe::names());
    shell.show_note(rook);
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text(" Typed before the copy.");
    let copied = shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        let at = index.at_path("NPCs/Rook Ambry copy.md").unwrap();
        index.items[at].entry.id
    });
    shell.show_note(copied);
    shell.click("Recent actions");
    shell.expect_target(undo, "the earlier repair");
    // Add from the reader after the button was drawn. Only the parked draft uses the new ID.
    let shrine = root_path.join("Encounters/Shrine of Cinders.md");
    let saved = read_note(&shrine);
    let encounter = crate::content_workspace::note_id(&saved).unwrap();
    let repaired = read_note(&copy);
    assert_ne!(copied, rook);
    let add = shell.update_app(|app| {
        let campaign = app.campaigns.active_campaign().unwrap();
        app.encounters
            .refresh_now(&campaign, app.campaigns.modules());
        app.encounters
            .add_to_encounter(Some(encounter), copied, 1)
            .unwrap()
    });
    let roster = |shell: &mut Shell| {
        shell.read_app(|app| {
            app.encounters
                .editor(encounter)?
                .draft
                .as_ref()
                .map(|draft| draft.rows.clone())
        })
    };
    let draft = roster(&mut shell).expect("the parked encounter");
    let row = draft.last().unwrap();
    assert_eq!(row.extra["npc_id"], copied.to_string());
    assert_eq!(row.creature.as_ref().unwrap().id, Some(guard));
    let original_with_edit = read_note(&original);
    shell.click(undo);
    shell.settle();
    expect_disk(&copy, &repaired, "the parked roster still needs the new ID");
    expect_disk(
        &original,
        &original_with_edit,
        "the other note stays as edited",
    );
    expect_disk(&shrine, &saved, "the draft stays off disk");
    assert_eq!(roster(&mut shell), Some(draft));
    shell.expect_contains("parked roster uses this creature in “Shrine of Cinders”");
    shell.update_app(|app| {
        assert_eq!(
            crate::design::acts::undo(&mut app.encounters, |page| &mut page.acts, add),
            None
        );
    });
    shell.click(undo);
    shell.settle();
    expect_disk(&shrine, &saved, "retry leaves the encounter alone");
    expect_disk(&copy, &before, "Undo gives the copy its identity back");
    assert!(
        read_note(&original).ends_with(" Typed before the copy."),
        "the typed words are saved to the file Splat read"
    );
}

#[test]
fn world_at_960() {
    let mut shell = world("world-places", small_size());
    let rook = shell.world_entry("NPCs/Rook Ambry.md", "npc", "  in: '[[Ashfall Keep]]'\n");
    let keep = shell.world_entry("Locations/Ashfall Keep.md", "location", "");
    shell.reload_index(Some(rook));
    shell.click("Search the world");
    shell.press("down enter");
    let first = shell.selected_world_note().expect("Enter opened a note");
    assert!(first == rook || first == keep, "a note, not a heading");
    shell.press("down enter");
    let second = shell.selected_world_note().expect("a note is open");
    assert!(
        second != first && (second == rook || second == keep),
        "Down skipped the heading to the other note"
    );
    let name = if second == rook {
        "Rook Ambry"
    } else {
        "Ashfall Keep"
    };
    let subject = shell.target_starting(&format!("{name} · "));
    shell.click(&format!("More actions for {subject}"));
    shell.expect_unclipped("Open in Lookup");
    shell.press("escape");
    let above = shell.world_entry("Locations/Aaron’s Rest.md", "location", "");
    shell.reload_index(Some(above));
    shell.press("shift-f10");
    shell.expect_bounds("Open in Lookup", "the row’s menu is open");
    shell.click(Query::menu("Copy link"));
    let link = shell.read_app(move |app| {
        let index = app.lookup.index().expect("the notes");
        index.link_to(index.position(second).expect("the note"))
    });
    let clipboard = shell.clipboard_text();
    assert_eq!(
        clipboard,
        Some(link),
        "Copy link acts on the row of the keyboard"
    );
    let row = |note: uuid::Uuid| format!("id:world-note-{}", note.as_u128() as u64);
    shell.expect_copied_on(&row(second));
    shell.right_click(&row(first));
    shell.expect_bounds("Open in Lookup", "a right-click opens it");
    shell.press("escape");
    let name = "Keeper of the Long Stair";
    for (path, status) in [("Aldo", "alive"), (name, "dead")] {
        let words =
            format!("splat_type: npc\nsplat_status: {status}\nsplat_in: '[[Ashfall Keep]]'");
        shell.flat_note(&format!("NPCs/{path}.md"), &words, "- [ ] Who knows?\n");
    }
    shell.reload_index(None);
    let keeper = format!("{name} · Dead");
    let title = |shell: &mut Shell| {
        let labels = shell.drawn_words().into_iter();
        let mut rows =
            labels.filter(|(words, at)| words.starts_with("Keeper") && at.left() < px(300.));
        rows.next().expect("the name in the list")
    };
    let before = title(&mut shell);
    assert_eq!(before.0, name, "the whole name is drawn");
    shell.expect_unclipped(keeper.as_str());
    assert!(!shell.has_target("Aldo · Alive"), "an NPC is alive");
    shell.capture("world-list");
    shell.click(keeper.as_str());
    shell.settle();
    assert_eq!(
        title(&mut shell),
        before,
        "the open note keeps its name and the width of it"
    );
    let rows = Query::under("column-world_list_panel", "Notes");
    let rows = shell.expect_bounds(rows, "the list");
    let filter = shell.expect_bounds("Filter notes", "the filter");
    let questions = shell.target_starting("Tasks and questions · ");
    let questions = shell.expect_bounds(questions.as_str(), "the questions");
    assert!(
        rows.top() - filter.bottom() <= px(8.),
        "{filter:?} {rows:?}"
    );
    assert!(questions.top() >= rows.bottom());
    shell.show_note(second);
    let at = shell.scroll_into_view(&row(first));
    shell.button_at(at, gpui::MouseButton::Middle, gpui::Modifiers::default());
    let beside = shell.read_app(move |app| {let index = app.lookup.index().expect("the notes");
        let at = index.position(first).expect("the note");
        matches!(app.lookup.showing(), crate::lookup::panel_view::Showing::Entry(shown) if shown == at)});
    assert!(beside, "a middle click opens the note in Lookup");
    shell.expect_world_note(second, "and the open note stays");
}

#[test]
fn the_rows_stay_in_place_while_the_dm_writes() {
    let mut shell = world("world-rows-unsaved", small_size());
    shell.world_entry("Locations/Ashfall Keep.md", "location", "");
    // The unsaved mark takes room from a long name, and from a short name with a status.
    let notes = [
        ("Warden of the Stairs", "alive"),
        ("Rook Dane", "captured"),
        ("Rook Pell", "imprisoned"),
        ("Yarrow", "alive"),
    ];
    let ids = notes.map(|(name, status)| {
        let words =
            format!("splat_type: npc\nsplat_status: {status}\nsplat_in: '[[Ashfall Keep]]'");
        shell.flat_note(&format!("NPCs/{name}.md"), &words, "At the gate.\n")
    });
    shell.reload_index(None);
    shell.show_page(Page::World);
    let places = |shell: &mut Shell| {
        let drawn = shell.drawn_words();
        notes
            .iter()
            .zip(ids)
            .map(|((name, _), id)| {
                // The mark can cut the end of the name.
                let start = &name[..6];
                let mut words = drawn.iter();
                let words =
                    words.find(|(words, at)| words.starts_with(start) && at.left() < px(300.));
                let row = format!("id:world-note-{}", id.as_u128() as u64);
                let row = shell.expect_bounds(&row, "the row");
                (*name, words.expect("the name in its row").1.origin, row)
            })
            .collect::<Vec<_>>()
    };
    for (id, (name, _)) in ids.into_iter().zip(notes) {
        shell.show_note(id);
        shell.settle();
        let before = places(&mut shell);
        shell.choose_menu("Add field", "Relationships as text");
        shell.type_text("Guards");
        assert!(shell.read_app(|app| app.world_note_unsaved(id)), "{name}");
        assert_eq!(places(&mut shell), before, "words in {name} move no row");
        // The buttons of the field come when the keyboard leaves it.
        shell.press("escape");
        assert_eq!(places(&mut shell), before, "leaving {name} moves no row");
        shell.click("Discard relationships");
        assert!(!shell.read_app(|app| app.world_note_unsaved(id)), "{name}");
    }
}

#[test]
fn world_entry_rolls_and_links_to_a_heading() {
    links_to_a_heading();
    a_first_open_of_an_editable_note_reaches_its_heading();
    headings_the_reader_draws_anywhere();
    links_to_missing_headings_end_at_once();
}

fn links_to_a_heading() {
    let mut shell = world("world-entry-links", default_size());
    let body = format!(
        "[[Night Watch#Later that night|Night roster]] is hers to keep.\n\n{}",
        "She walks the wall at night.\n\n".repeat(60)
    );
    let warden = shell.flat_note("NPCs/Gate Warden.md", "splat_world:\n  type: npc", &body);
    std::fs::write(
        shell.campaign().path.join("Night Watch.md"),
        format!(
            "# Night Watch\n\n{}## Later that night\n\nThe end.\n",
            "Words on a line.\n\n".repeat(60)
        ),
    )
    .unwrap();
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
    shell.open_note(warden);
    let quiet = crate::gui::pages::reader::entry::quiet_frame(&mut shell, "World, an entry");
    assert_eq!(quiet, Ok(()));
    shell.click(Query::link("Night roster"));
    let night = note_id(&mut shell, "Night Watch");
    shell.expect_world_note(night, "the link opened Night Watch in World");
    shell.settle();
    let night_at = shell.world_offset(night);
    assert!(
        night_at < px(-200.0),
        "the reader scrolled to Later that night: {night_at:?}"
    );
    shell.press("alt-left");
    shell.expect_world_note(warden, "Alt+Left returns to Gate Warden");
    shell.press("alt-right");
    assert_eq!(
        (shell.selected_world_note(), shell.world_offset(night)),
        (Some(night), night_at),
        "Alt+Right returns to Night Watch at its heading"
    );
    shell.show_note(warden);
    assert_eq!(
        shell.world_offset(warden),
        px(0.0),
        "Gate Warden opens at its top"
    );
    shell.show_note(night);
    assert_eq!(
        shell.world_offset(night),
        night_at,
        "Night Watch keeps its place"
    );
    plain_note_properties(&mut shell);
}

fn plain_note_properties(shell: &mut Shell) {
    let drawn = |shell: &mut Shell, words: &str| shell.has_text(|text| text.contains(words));
    let harbor = crate::world::note_id("Harbor Log.md");
    shell.show_note(harbor);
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
    let path = shell.campaign().path.join("Harbor Log.md");
    let before = std::fs::read(&path).unwrap();
    let undo_type = "Undo change to Type";
    let mut board = crate::canvas::Board::create(shell.campaign().place(), "Harbor").unwrap();
    board.add("Harbor Log.md", None, 20, 40, 240, 280).unwrap();
    shell.choose_menu("Give this note a type", "NPC");
    shell.reload_index(None);
    let assigned = note_id(shell, "Harbor Log");
    assert_ne!(assigned, harbor);
    assert_eq!(shell.selected_world_note(), Some(assigned));
    shell.expect_unclipped(undo_type);
    let card = board
        .add("Harbor Log.md", Some(assigned), 300, 40, 240, 280)
        .unwrap();
    shell.click(undo_type);
    shell.settle();
    assert!(
        drawn(shell, "Harbor.canvas"),
        "the board needs the assigned ID"
    );
    board.remove_cards(&[card].into()).unwrap();
    shell.click(undo_type);
    shell.reload_index(Some(harbor));
    assert_eq!(shell.selected_world_note(), Some(harbor));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let tide = crate::world::note_id("Tide Notes.md");
    shell.show_note(tide);
    assert!(
        drawn(shell, "The tide turned.") && drawn(shell, "cannot be read (line 3)."),
        "the note opens under its warning"
    );
}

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
        (
            "Vault.md",
            "# Vault\n\n> [!secret]- The vault code\n> Seven, four, nine.\n> The culprit is Ada. \
             %%needle%%\n\n> [!note]- Outer\n> A **brass** lamp.\n>\n> > [!tip]+ Inner\n> > Inner words.\n\n\
             ## Approach\n\n![[Ferry Landing]]\n\n![[Gatehouse#Guards]]\n\n![[Riddle#Answer]]\n\n![[Vault]]\n\n\
             ## Gate\n\nThe vault gate.\n",
        ),
    ] {
        let file = shell.campaign().path.join(path);
        outside::create(file, words).unwrap();
    }
    let vault = crate::world::note_id("Vault.md");
    shell.reload_index(Some(vault));
    let file = shell.campaign().path.join("Vault.md");
    let written = read_note(&file);
    shell.show_note(vault);
    let drawn = |shell: &mut Shell, words: &str| shell.has_text(|text| text.contains(words));
    let fold = "Callout: Secret \u{b7} The vault code";
    let code = "Seven, four, nine.";
    assert!(!drawn(shell, code), "a folded callout shows its title only");
    for (words, why) in [
        ("An iron gate on the north road.", "the whole note"),
        ("Two guards stand watch at night.", "the note's heading"),
        ("This note embeds itself (Vault)", "the note itself"),
        ("Riddle has no heading", "a heading inside a comment"),
    ] {
        assert!(
            drawn(shell, words),
            "the embed of {why}: {words}: {:?}",
            shell.texts()
        );
    }
    for (words, why) in [
        ("The gatehouse is shut.", "words above the heading"),
        ("The answer is fog.", "a comment's words"),
    ] {
        assert!(!drawn(shell, words), "an embed leaves out {why}");
    }
    shell.click(fold);
    assert!(
        drawn(shell, code) && shell.bounds(&format!("{fold} (open)")).is_some(),
        "the fold control opens the callout"
    );
    shell.click(fold);
    assert!(!drawn(shell, code), "and closes it");
    shell.press("ctrl-f");
    shell.type_text("four, nine");
    assert!(
        drawn(shell, code) && drawn(shell, "1 of 1"),
        "the find opens the callout it matches in: {:?}",
        shell.texts()
    );
    shell.press("escape ctrl-c");
    shell.expect_clipboard("four, nine", "Escape selects the match in the callout");
    shell.press("ctrl-end");
    assert!(!drawn(shell, code), "the callout closes behind the caret");
    shell.click(fold);
    assert!(drawn(shell, code), "open again");
    shell.click("the gate");
    assert_eq!(
        shell.read(|root| root.app.world_page.at.note),
        Some(crate::world::note_id("Gatehouse.md")),
        "the embed's link opens the embedded note's heading"
    );
    expect_disk(&file, &written, "a fold and a find write nothing");
}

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
        ("Block Note", "The ford is deep. ^ford-1", "^ford-1"),
    ];

    let mut links = String::from("");
    for (name, heading, words) in cases {
        let top = match name {
            "Block Note" => "## Ford-1\n\nThe bank.\n\n",
            _ => "",
        };
        std::fs::write(
            shell.campaign().path.join(format!("{name}.md")),
            format!("# {name}\n\n{top}{filler}{heading}\n\n{filler}"),
        )
        .unwrap();
        links.push_str(&format!("[[{name}#{words}|To {name}]]\n\n"));
    }
    let linker = shell.flat_note("NPCs/Linker.md", "splat_type: npc", &links);
    shell.reload_index(Some(linker));
    for (name, _, words) in cases {
        let note = crate::world::note_id(&format!("{name}.md"));
        shell.show_note(linker);
        shell.click(Query::link(&format!("To {name}")));
        let world = shell.world_offset(note);
        assert!(
            world < px(-200.0),
            "World opens {name} at {words}: {world:?}"
        );
    }
}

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
    shell.click("Names.md");
    assert!(shell.lookup_open(), "Lookup opens");
    assert_eq!(
        shell.lookup_entry_name().as_deref(),
        Some("Names"),
        "the table's note"
    );
    assert_eq!(
        shell.lookup_query(),
        "",
        "the note opens by its path, not by a search"
    );
}

#[test]
fn world_table_rolls_with_no_marker() {
    let mut shell = world("world-roll-table", size(px(960.0), px(1080.0)));
    let table = "\n## Gifts\n\n| d6 | Gift |\n| --- | --- |\n| 1-2 | A copper bell |\n| 3-4 | A dried flower |\n| 5-6 | A clay token |\n";
    let notes = ["Factions/Bell Keepers.md", "Factions/Mill Guild.md"].map(|path| {
        let id = shell.world_entry(path, "faction", "");
        let file = shell.campaign().path.join(path);
        let mut words = read_note(&file);
        words.push_str(table);
        std::fs::write(&file, words).unwrap();
        (id, file)
    });
    let [(keepers, keepers_path), (guild, guild_path)] = notes;
    let hidden = "\n%%\n| d6 | Gift |\n| --- | --- |\n| 1-2 | A copper bell |\n| 3-4 | A dried flower |\n| 5-6 | A clay token |\n%%\n\n```\n| d6 | Gift |\n| --- | --- |\n| 1-2 | A copper bell |\n| 3-4 | A dried flower |\n| 5-6 | A clay token |\n```\n";
    let words = read_note(&keepers_path);
    std::fs::write(
        &keepers_path,
        words.replacen("\n## Gifts\n", &format!("{hidden}\n## Gifts\n"), 1),
    )
    .unwrap();
    shell.reload_index(Some(guild));
    shell.show_note(keepers);
    let result = kit::markdown::ROLL_RESULT;
    shell.expect_no_target(result, "no roll before the press");
    shell.click("Roll 1d6");
    shell.expect_bounds(result, "a table with no marker rolls");
    shell.type_in("Your roll for Gift", "2");
    shell.press("enter");
    shell.expect_unclipped(&format!("{result}: Typed 2 on 1d6: A copper bell"));
    shell.click("Copy the roll on Gift");
    let copied = shell.clipboard_text().unwrap_or_default();
    assert!(
        ["A copper bell", "A dried flower", "A clay token"]
            .iter()
            .any(|gift| copied.contains(gift)),
        "Copy gives the roll's words: {copied:?}"
    );
    let unlogged = read_note(&keepers_path);
    shell.click("Add the roll on Gift to the Log");
    shell.expect_bounds(result, "the result stays while the Log line is open");
    shell.press("enter");
    let logged = read_note(&keepers_path);
    assert!(
        logged.contains(&format!("- {copied}")),
        "Add to Log writes the roll's words: {logged}"
    );
    shell.click("Undo add Log line");
    assert_eq!(read_note(&keepers_path), unlogged);
    let writable = std::fs::metadata(&keepers_path).unwrap().permissions();
    let mut locked = writable.clone();
    locked.set_readonly(true);
    // The write sees the lock before the reader's next permission check.
    shell.settle();
    shell.update_app(|app| {
        let later = std::time::Instant::now() + std::time::Duration::from_secs(60);
        assert_eq!(app.world_notes.poll(later), crate::lookup::Changed::Nothing);
    });
    std::fs::set_permissions(&keepers_path, locked.clone()).unwrap();
    shell.press("ctrl-shift-z");
    shell.expect_contains("Press again to redo.");
    assert_eq!(read_note(&keepers_path), unlogged);
    shell.press("ctrl-shift-z");
    assert_eq!(read_note(&keepers_path), unlogged);
    shell.expect_contains("copy the text from Recent actions");
    let advice = "This file is read only. Make it writable, then try Redo again. You can also copy the text from Recent actions.";
    let one_refusal = |shell: &mut Shell| {
        shell.settle();
        let reasons = shell
            .visible_words()
            .filter(|text| text.contains("This file is read only."));
        assert_eq!(reasons.collect::<Vec<_>>(), [advice]);
    };
    one_refusal(&mut shell);
    assert!(
        shell.read(|root| root.undo.notice.is_none()),
        "the reader gives the reason"
    );
    shell.capture("world-refused-redo__log-read-only__960x1080");
    shell.clip("other".to_owned());
    shell.click("Recent actions");
    let copy = shell.target_starting("Copy text · Redo failed · ");
    let at = shell.expect_unclipped(copy.as_str()).center();
    shell.mouse(harness::MouseInput::Down, at, Default::default());
    let poll = |shell: &mut Shell| {
        shell.update_app(|app| app.world_notes.check_next_poll());
        shell.settle();
    };
    poll(&mut shell);
    let button = shell.bounds(&copy);
    shell.release(at);
    assert!(
        button.is_some_and(|button| button.contains(&at)),
        "Copy must stay under the pointer through the permission check"
    );
    shell.expect_unclipped("Window results");
    one_refusal(&mut shell);
    shell.expect_words("Changes stay in your local draft.");
    shell.expect_clipboard(
        &copied,
        "the Log line remains available while the file is locked",
    );
    assert_eq!(read_note(&keepers_path), unlogged);
    std::fs::set_permissions(&keepers_path, writable.clone()).unwrap();
    shell.press("ctrl-shift-z");
    shell.expect_contains("Press again to redo.");
    assert_eq!(read_note(&keepers_path), unlogged);
    shell.press("ctrl-shift-z");
    assert_eq!(read_note(&keepers_path), logged);
    shell.press("ctrl-z");
    shell.expect_contains("Press again to undo.");
    assert_eq!(read_note(&keepers_path), logged);
    shell.press("ctrl-z");
    assert_eq!(read_note(&keepers_path), unlogged);

    // The same refusal still needs the keyboard notice when the reader is hidden.
    std::fs::set_permissions(&keepers_path, locked).unwrap();
    // This time the poll sees the lock before Redo.
    let warning = "This file is read only. Changes stay in your local draft.";
    poll(&mut shell);
    shell.expect_words(warning);
    shell.click("Party");
    shell.press("ctrl-shift-z");
    shell.expect_contains("Press again to redo.");
    shell.press("ctrl-shift-z");
    one_refusal(&mut shell);
    assert_eq!(
        shell.read(|root| root.undo.notice.clone()).as_deref(),
        Some(advice)
    );
    assert_eq!(read_note(&keepers_path), unlogged);
    shell.click("World");
    shell.show_note(keepers);
    one_refusal(&mut shell);
    shell.expect_words("Changes stay in your local draft.");
    // Lookup shares the text but does not show World's refusal.
    look_up(&mut shell, "Bell Keepers");
    shell.expect_words(warning);
    shell.click("Close Lookup");
    one_refusal(&mut shell);
    shell.click("Dismiss this message");
    shell.expect_words(warning);
    assert!(!shell.shows_text(advice));
    std::fs::set_permissions(&keepers_path, writable).unwrap();
    poll(&mut shell);
    let campaign = shell.campaign().id;
    shell.update(|root, window, cx| {
        let editor = root.pages.world.jump.editor(campaign, keepers);
        editor.focus(window, cx);
    });
    assert_eq!(
        shell.read_root_window(kit::undo_key::Keyboard::of),
        kit::undo_key::Keyboard::Note
    );
    shell.press("ctrl-shift-z");
    shell.expect_contains("Press again to redo.");
    assert_eq!(read_note(&keepers_path), unlogged);
    shell.press("ctrl-shift-z");
    assert_eq!(read_note(&keepers_path), logged);
    shell.press("ctrl-z");
    shell.expect_contains("Press again to undo.");
    assert_eq!(read_note(&keepers_path), logged);
    shell.press("ctrl-z");
    assert_eq!(read_note(&keepers_path), unlogged);
    shell.click("Add Gift to roll tables");
    let marked = read_note(&keepers_path);
    assert!(
        marked.contains("## Gifts\n\n<!-- splat:rolls key=gift dice=1d6 -->\n\n| d6 | Gift |"),
        "the marker is written above the drawn table: {marked}"
    );
    assert!(
        marked.contains(hidden),
        "the hidden copies stay as they were: {marked}"
    );
    shell.show_note(guild);
    shell.click("Add Gift to roll tables");
    let guild_marked = read_note(&guild_path);
    assert!(
        guild_marked
            .contains("## Gifts\n\n<!-- splat:rolls key=gift_2 dice=1d6 -->\n\n| d6 | Gift |"),
        "a second table takes a key of its own: {guild_marked}"
    );
    shell.show_note(keepers);
    shell.click_through(&["Recent actions", "Undo add roll table"]);
    expect_disk(
        &keepers_path,
        &unlogged,
        "Undo puts back the note's exact bytes",
    );
    expect_disk(
        &guild_path,
        &guild_marked,
        "the other note keeps its marker",
    );
}

#[test]
fn the_world_draft_link_opens_its_reader() {
    let mut shell = world("world-rail", default_size());
    let home = "The Old Watchtower Above the Narrows";
    let watch = shell.world_entry(
        "Factions/Garrow Watch.md",
        "faction",
        &format!("  home: '[[{home}]]'\n"),
    );
    let ferry = shell.world_entry("Factions/Reed Ferry.md", "faction", "");
    shell.reload_index(Some(watch));
    shell.show_note(ferry);
    look_up(&mut shell, "Garrow Watch");
    shell.edit_fields();
    shell.choose_menu("id:lookup-world-add-field", "Relationships as text");
    shell.type_text("Waits for");
    shell.click("Close Lookup");
    shell.open_draft("Garrow Watch · Lookup");
    assert_eq!(shell.selected_world_note(), Some(ferry));
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Garrow Watch"));
    assert!(shell.lookup_open() && shell.has_target("Relationships"));
    assert!(shell.read_app(|app| {
        app.lookup.reader.field_words(InlineField::Relationships) == Some("Waits for")
    }));
    shell.click("Close Lookup");
    shell.choose_menu("Add field", "Relationships as text");
    shell.type_text("Docks by");
    shell.click("Library");
    shell.open_draft("Garrow Watch · Lookup");
    assert_eq!(shell.page(), Page::Library);
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Garrow Watch"));
    shell.expect_unclipped("Relationships");
    shell.click("Close Lookup");
    shell.open_draft("Reed Ferry · World");
    assert_eq!(shell.page(), Page::World);
    assert_eq!(shell.selected_world_note(), Some(ferry));
    assert!(
        shell.read_app(
            |app| app.lookup.reader.unsaved(watch) && app.world_page.reader.unsaved(ferry)
        )
    );
}

#[test]
fn an_image_drop_follows_the_open_lookup_panel_across_pages() {
    let mut shell = world_over("lookup-image-panel", Seed::Campaign, default_size());
    let body = "By the ford.\n";
    let file = "Locations/Quay.md";
    let quay = shell.flat_note(file, "splat_type: location", body);
    shell.reload_index(Some(quay));
    let campaign = shell.campaign();
    shell.click("Timeline");
    look_up(&mut shell, "Quay");
    let panel = shell.read(|root| root.pages.lookup.jump.editor(campaign.id, quay));
    let path = campaign.path.join(file);
    let before = read_note(&path);
    shell.drop_in_panel_before_world(&panel, &path);
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Quay"));
    shell.capture("lookup-image-panel__1200x800");
    shell.click("Undo add “Ford.png”");
    assert!(
        !path.with_file_name("Ford.png").exists(),
        "Undo kept the copy. {:?}",
        shell.visible_words().collect::<Vec<_>>()
    );
    assert_eq!(shell.inspect(|cx| panel.read(cx).words.to_string()), body);
    shell.update(|_, window, cx| panel.focus(window, cx));
    shell.press("ctrl-s");
    expect_disk(&path, &before, "Undo keeps the Lookup note");
}

#[test]
fn world_log_and_inline_fields_in_lookup() {
    let mut shell = world("world-log-line", default_size());
    let faction = shell.world_entry("Factions/Garrow Watch.md", "faction", "");
    shell.reload_index(Some(faction));
    let campaign = shell.campaign();
    let log_open = |shell: &mut Shell| shell.has_target("Log line for Garrow Watch");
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
    shell.click("Undo discard of Log line");
    assert!(log_open(&mut shell));
    shell.click("Discard Log line");
    shell.press("escape");
    let takes = shell.read_app(|app| app.lookup.reader.takes_escape());
    assert!(
        !shell.lookup_open(),
        "with no field, Escape closes Lookup: takes {takes}"
    );
    look_up(&mut shell, "Garrow Watch");
    let path = campaign.path.join("Factions/Garrow Watch.md");
    shell.edit_fields();
    shell.choose_menu("Add field", "Relationships as text");
    shell.type_text("Guards");
    shell.press("escape");
    shell.expect_contains("Give each relationship a name");
    // Past Link a note, Add field and Done, to the first button of the message.
    shell.click("Relationships");
    shell.press("tab tab tab tab escape");
    assert!(shell.lookup_open(), "the message is a part of its field");
    shell.click("Discard relationships");
    shell.expect_no_target("Discard relationships", "discard closes the field");
    shell.click("Undo discard of Relationships");
    let words = |shell: &mut Shell| {
        shell.read_app(|app| {
            let reader = &app.lookup.reader;
            (reader.field_words(InlineField::Relationships)).map(str::to_owned)
        })
    };
    assert_eq!(words(&mut shell).as_deref(), Some("Guards"));
    shell.press("ctrl-a backspace escape");
    assert_eq!(words(&mut shell), None);
    let before = read_note(&path);
    shell.choose_menu("Add field", "Relationships as text");
    shell.type_text("Guards [[Setting]]");
    shell.press("enter");
    shell.settle();
    shell.expect_words("Set Relationships for Garrow Watch to “Guards Setting”.");
    shell.click("Undo change to Relationships");
    expect_disk(
        &path,
        &before,
        "Lookup restores the exact relationship field",
    );
    shell.choose_menu("Add field", "Status");
    shell.type_text("Ready");
    shell.press("escape");
    assert!(
        shell.lookup_open() && read_note(&path).contains("Ready"),
        "Escape saves the field and keeps Lookup open"
    );
    shell.click_through(&["Undo change to Status", "Close Lookup"]);
    shell.show_note(faction);
    look_up(&mut shell, "Garrow Watch");
    let id = faction.as_u128() as u64;
    let text = |pane: &'static str| Query::under((pane, id), "Text");
    let lookup = shell.expect_bounds(text("lookup-entry"), "the Lookup editor");
    shell.click_at(lookup.center());
    shell.press("ctrl-end");
    shell.type_text(" Holds the bridge.");
    shell.press("escape");
    assert!(shell.lookup_open(), "Lookup stays open");
    let words = shell.update(|root, window, cx| {
        assert!(root.pages.lookup.jump.writing(window, cx).is_none());
        let world = &mut root.pages.world.jump;
        let editor = world.editor(campaign.id, faction);
        editor.read(cx).words.to_string()
    });
    assert!(words.ends_with(" Holds the bridge."), "one draft: {words}");
    let world = shell.expect_bounds(text("world-reader"), "the World editor");
    shell.click_at(world.center());
    shell.press("ctrl-z");
    let texts = shell.read_app(|app| app.lookup.reader.texts().clone());
    let words = texts.words(campaign.id, faction).unwrap();
    assert!(!words.contains("Holds the bridge."), "one history: {words}");
}

#[test]
fn a_linked_note_is_made_only_by_create() {
    let mut shell = world("world-link-drafts", default_size());
    let guild = |shell: &mut Shell, name: &str| {
        shell.flat_note(
            &format!("Organizations/{name}.md"),
            "splat_type: organization\nsplat_leader: '[[Reed]]'",
            "",
        )
    };
    let watch = guild(&mut shell, "Bridge Watch");
    let quay = shell.world_entry("Locations/Quay.md", "location", "");
    let dir = shell.campaign().path.clone();
    let source = dir.join("Organizations/Bridge Watch.md");
    let current = || read_note(&source);
    let original = current();
    let propose = |shell: &mut Shell, field, name| {
        shell.type_in(field, name);
        shell.choose_menu("Create by type…", "Another type…");
        shell.insert_text("captain");
        shell.press("enter");
    };
    let tower = guild(&mut shell, "Tower Watch");
    shell.open_note(tower);
    shell.click_through(&["More actions for Tower Watch", "Delete note"]);
    shell.click_starting("Things to check · ");
    shell.press("down");
    shell.wait(std::time::Duration::from_millis(150));
    shell.expect_world_note(quay, "the walk from Things to check opens Quay");
    let bridge = "Bridge Watch ·";
    shell.click_starting(bridge);
    propose(&mut shell, "Change Leader", "Nerava");
    shell.type_in("Place for new note", "Quay");
    shell.press("enter");
    assert_eq!(current(), original, "the form leaves the source alone");
    let kept = |shell: &mut Shell| {
        let pane = if shell.lookup_open() {
            "lookup-entry"
        } else {
            "world-reader"
        };
        let field = |name| Query::under((pane, watch.as_u128() as u64), name);
        shell.expect_words("Nerava · Captain");
        let place = shell.expect_unclipped(field("Place for new note"));
        assert!(
            shell
                .texts()
                .iter()
                .any(|(words, at)| words == "Quay" && place.contains(&at.center()))
        );
        shell.expect_unclipped(field("Create and link"));
    };
    shell.press("alt-left");
    shell.expect_world_note(quay, "Back goes to the last stop");
    shell.press("alt-right");
    shell.expect_world_note(watch, "Forward goes to the source");
    kept(&mut shell);
    shell.click("Search the world");
    shell.press("down");
    shell.wait(std::time::Duration::from_millis(150));
    assert_ne!(
        shell.selected_world_note(),
        Some(watch),
        "the reader can leave a kept draft"
    );
    shell.click_starting(bridge);
    shell.press("down enter");
    assert_ne!(shell.selected_world_note(), Some(watch));
    shell.expect_no_target("Create and link", "another note has no form");
    let row = shell.target_starting(bridge);
    let row = shell.expect_unclipped(&row);
    assert!(
        probe::find_all("Unsaved")
            .iter()
            .any(|m| row.contains(&m.center()))
    );
    shell.expect_reader_frame("world-link-drafts__away__1200x800", "Plain note");
    shell.click_starting(bridge);
    kept(&mut shell);
    shell.type_in("Search the world", "Quay");
    shell.press("enter");
    shell.expect_world_note(quay, "Enter opens the search result");
    shell.press("ctrl-a backspace");
    shell.click_starting(bridge);
    kept(&mut shell);
    shell.click("Undo delete Tower Watch");
    shell.expect_world_note(tower, "Undo opens the restored note");
    propose(&mut shell, "Change Leader", "Hest");
    look_up(&mut shell, "Bridge Watch");
    kept(&mut shell);
    shell.capture("world-link-drafts__two-sources__1200x800");
    shell.click("Close Lookup");
    shell.expect_words("Hest · Captain");
    shell.click("Discard draft");
    shell.click("Undo discard of Hest");
    shell.expect_words("Hest · Captain");
    shell.click("Discard draft");
    shell.expect_no_target("Create and link", "only Tower Watch lost its form");
    shell.click_starting(bridge);
    kept(&mut shell);
    shell.click_starting("Things to check · ");
    shell.press("down");
    shell.wait(std::time::Duration::from_millis(150));
    shell.expect_world_note(quay, "a kept form lets the reader follow");
    shell.click_starting(bridge);
    kept(&mut shell);
    assert_eq!(current(), original, "returning leaves the source alone");
    let moved = source.with_file_name("Watch.md");
    std::fs::rename(&source, &moved).unwrap();
    shell.reload_index(Some(watch));
    kept(&mut shell);
    std::fs::remove_file(&moved).unwrap();
    shell.reload_index(None);
    shell.expect_contains("“Bridge Watch” is missing");
    shell.capture("world-link-drafts__missing__1200x800");
    std::fs::write(&source, &original).unwrap();
    shell.open_note(watch);
    kept(&mut shell);
    shell.capture("world-link-drafts__returned__1200x800");
    let made = dir.join("Captains/Nerava.md");
    assert!(!made.exists(), "only Create and link can make the note");
    let template = dir.join("Sessions/Templates/Captain.md");
    outside::create(&template, [0xff]).unwrap();
    shell.click("Create and link");
    assert!(!made.exists());
    assert_eq!(current(), original);
    shell.repair_template(&template, None);
    kept(&mut shell);
    assert!(!made.exists());
    let outside = original.replace("Reed", "Finch");
    std::fs::write(&source, &outside).unwrap();
    shell.click("Create and link");
    assert_eq!(current(), outside, "keep the outside leader");
    shell.reload_index(Some(watch));
    shell.click("Create and link");
    shell.reload_index(Some(watch));
    let captain = note_id(&mut shell, "Nerava");
    shell.expect_no_target(
        "Create and link",
        "a successful creation ends its own draft",
    );
    let place = shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        index.place_of(captain).map(|at| index.items[at].entry.id)
    });
    assert_eq!(place, Some(quay), "the chosen place reaches the file");
    assert!(shell.has_target("Change Leader"), "Creation ends the draft");

    // Unsaved words in a session that link the note keep its file and its name.
    shell.show_page(Page::Sessions);
    crate::gui::pages::sessions::tests::fixture_session(&mut shell, "Fog");
    let write = |shell: &mut Shell, words: &str| {
        shell.update_app(|app| app.sessions.gv_note_set(words));
        shell.show_page(Page::World);
    };
    write(&mut shell, "# Fog\n\n[[Nerava]] waits.\n");
    shell.show_note(captain);
    shell.click_through(&["More actions for Nerava", "Rename…"]);
    shell.replace_in("New name", "Ada");
    shell.click("Rename and keep alias");
    assert!(made.exists(), "the session still names Nerava");
    shell.press("escape");
    shell.show_note(watch);
    let undo = "Undo change to Leader";
    shell.click_through(&["Recent actions", undo]);
    assert!(made.exists(), "nor does Undo take the note away");
    write(&mut shell, "# Fog\n\nNo one waits.\n");
    shell.click(undo);
    assert!(!made.exists());
    shell.settle();
    let restored = shell
        .read_app(|app| app.world_page.reader.link_draft(watch))
        .unwrap();
    assert_eq!(restored.key, "leader");
    assert_eq!(restored.creation.name, "Nerava");
    assert_eq!(restored.creation.kind.as_str(), "captain");
    assert_eq!(restored.creation.place, Some(quay));
    shell.expect_unclipped("Create and link");
}

#[test]
fn a_link_definition_in_a_list_survives_a_restart() {
    let name = "world-link-definition";
    let mut shell = world(name, default_size());
    let note = "NPCs/Gate.md";
    let id = shell.flat_note(note, "splat_type: npc", "- [Gate]: closed\n");
    let path = shell.campaign().path.join(note);
    let before = read_note(&path);
    shell.open_note(id);
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text("      ");
    shell.update(|root, _, _| root.checkpoint());
    expect_disk(&path, &before, "the spaces are only in the draft");

    let mut shell = shell.restart(name, harness::Exit::Crash);
    shell.show_page(Page::World);
    shell.expect_index();
    shell.show_note(id);
    let campaign = shell.campaign().id;
    assert_eq!(
        shell
            .read_app(|app| app.world_page.reader.texts().words(campaign, id))
            .as_deref(),
        Some("- [Gate]: closed\n      ")
    );
    shell.click("Text");
    shell.press("ctrl-s");
    expect_disk(
        &path,
        &format!("{before}      "),
        "the file keeps all six spaces",
    );

    let mut shell = shell.restart(name, harness::Exit::Crash);
    shell.show_page(Page::World);
    shell.expect_index();
    shell.show_note(id);
    shell.expect_unclipped("Text");
}

#[test]
fn world_status_survives_a_crash_while_the_body_saves() {
    use std::time::Duration;
    const NAME: &str = "world-status-autosave";
    let mut shell = world(NAME, default_size());
    let id = shell.world_entry("NPCs/Finch.md", "npc", "");
    let file = shell.campaign().path.join("NPCs/Finch.md");
    let show = |shell: &mut Shell| {
        shell.show_page(Page::World);
        shell.open_note(id);
    };
    show(&mut shell);
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text(" Waits by the gate.");
    shell.choose_menu("Add field", "Status");
    shell.click(Query::menu("Other…"));
    shell.type_text("Watching");
    shell.advance_clock(Duration::from_secs(2));
    shell.update_app(|app| app.world_page.reader.texts().save_pending());
    shell.settle();
    shell.update_app(|app| app.recovery.finish_writes(true));
    let saved = read_note(&file);
    assert!(
        saved.contains("Waits by the gate.") && !saved.contains("Watching"),
        "{saved}"
    );
    let mut shell = shell.restart(NAME, harness::Exit::Crash);
    show(&mut shell);
    assert!(shell.read_app(|app| {
        app.world_page.reader.field_words(InlineField::Status) == Some("Watching")
    }));
    assert_eq!(read_note(&file), saved);
    shell.expect_words("Your words for Status are not saved.");
    shell.capture("world-status-crash__01-words-wait__1200x800");
    // The form saves what the DM types in it. Words that came back wait, also when Tab passes them.
    shell.choose_menu("Add field", "Edit text fields");
    shell.type_text("Guard");
    shell.click("Status");
    shell.press("tab escape");
    let guard = read_note(&file);
    assert_eq!(guard.replace("splat_occupation: Guard\n", ""), saved);
    assert_ne!(guard, saved);
    shell.expect_words("Your words for Status are not saved.");
    shell.reload_index(Some(id));
    shell.click("Save status");
    let watching = read_note(&file);
    assert!(watching.contains("Watching"));
    shell.click("Undo change to Status");
    assert_eq!(read_note(&file), guard);
    shell.press("ctrl-shift-z");
    assert_eq!(read_note(&file), watching);
    shell.press("ctrl-z");
    assert_eq!(read_note(&file), guard);
    let outside = watching.replace("Watching", "Gone");
    std::fs::write(&file, &outside).unwrap();
    shell.press("ctrl-shift-z");
    assert_eq!(read_note(&file), outside);
    shell.expect_contains("Finch.md changed.");
    // The name that the page shows, and not the key in the file.
    shell.expect_contains("The property “Status” changed.");
    shell.expect_contains("Nothing was put back.");
    shell.expect_contains("Gone");
    shell.expect_no_target("Undo change to Status", "a refused Redo has no button");
    shell.capture("world-status-autosave__01-refused-redo__1200x800");
    std::fs::write(&file, &guard).unwrap();
    shell.press("ctrl-shift-z");
    shell.expect_contains("Nothing more to redo.");
    assert_eq!(read_note(&file), guard);
    shell.click("Recent actions");
    shell.click_starting("Copy text · Redo failed · ");
    shell.expect_clipboard("Watching", "the saved field is still available to copy");
    assert_eq!(read_note(&file), guard);
}

#[test]
fn world_note_moved() {
    let mut shell = world("world-note-moved", small_size());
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
    let npc = shell.world_entry("NPCs/Rook Ambry.md", "npc", "  in: '[[Watch House]]'\n");
    shell.world_entry("Locations/North Gate.md", "location", "");
    shell.reload_index(Some(npc));
    shell.click_starting("Rook Ambry · ");
    shell.expect_contains("Watch House · 2 matches");
    shell.click("Lookup");
    shell.expect_unclipped("Always use Locations/Watch House.md");
    shell.click("Close Lookup");
    shell.click("Always use Locations/Watch House.md");
    assert!(shell.has_target("Undo change to Place"));
    shell.reload_index(None);
    shell.click("Undo change to Place");
    shell.reload_index(None);
    shell.click_starting("North Gate · ");
    assert_eq!(
        shell.selected_world_note(),
        Some(note_id(&mut shell, "North Gate"))
    );
    shell.expect_unclipped("Add field");
    shell.click_through(&["1 note needs fixing", "Rook Ambry"]);
    assert_eq!(shell.selected_world_note(), Some(npc));
    let npc_path = folder.join("NPCs/Rook Ambry.md");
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
    let moved = folder.join("Locations/Moved/Rook Ambry.md");
    let external = format!(
        "{}\n## Patrol after the move\n\nRook keeps the east gate key in the watch room. The relief patrol leaves at midnight and checks the bridge before it returns to the north gate.\n\nKeep this note from Obsidian when the place changes.\n",
        read_note(&moved)
    );
    std::fs::write(&moved, &external).unwrap();
    shell.reload_index(None);
    shell.type_in("Change Place", "North Gate");
    shell.click("North Gate");
    let written = read_note(&moved);
    assert!(
        written.contains("Keep this note from Obsidian"),
        "{written}"
    );
    assert!(!npc_path.exists(), "the Change writes the moved file");
}

#[test]
fn world_note_deleted() {
    let mut shell = world("world-note-deleted", default_size());
    shell.world_entry("Locations/Watch House.md", "location", "");
    let npc = shell.world_entry("NPCs/Watchkeeper.md", "npc", "  in: '[[Watch House]]'\n");
    shell.reload_index(Some(npc));
    shell.click_starting("Watchkeeper · ");
    assert!(shell.has_target("Watch House"));
    let house = note_id(&mut shell, "Watch House");
    shell.click("Watch House");
    shell.expect_world_note(house, "the link opens Watch House");
    shell.click("Timeline");
    shell.press("alt-left alt-left");
    shell.expect_world_note(npc, "Back twice returns to the NPC");
    std::fs::remove_file(shell.campaign().path.join("Locations/Watch House.md")).unwrap();
    shell.reload_index(None);
    shell.click("id:nav-forward");
    assert_eq!(
        shell.page(),
        crate::Page::Timeline,
        "Forward skips the deleted Watch House"
    );
    shell.press("alt-left");
    assert_eq!(
        shell.read_app(|app| (app.page, app.world_page.at.note)),
        (crate::Page::World, Some(npc)),
        "Back returns to the NPC"
    );
    let gate = shell.world_entry("NPCs/Gatekeeper.md", "npc", "");
    shell.world_entry("Locations/Gate.md", "location", "");
    shell.reload_index(Some(gate));
    let campaign = shell.campaign().id;
    let unsaved = move |shell: &mut Shell| {
        shell.read_app(move |app| app.world_page.reader.texts().unsaved(campaign))
    };
    let type_in = |shell: &mut Shell, id: Uuid, words: &str| {
        shell.show_note(id);
        shell.click("Text");
        shell.press("ctrl-end");
        shell.type_text(words);
    };
    type_in(&mut shell, gate, " Moved in Obsidian.");
    let old = shell.campaign().path.join("NPCs/Gatekeeper.md");
    let moved = shell.campaign().path.join("Locations/Gatekeeper.md");
    std::fs::rename(&old, &moved).unwrap();
    shell.open_note(gate);
    shell.press("ctrl-s");
    shell.update_app(|app| app.world_page.reader.texts().save_pending());
    assert!(
        read_note(&moved).ends_with(" Moved in Obsidian."),
        "the words follow the moved note"
    );
    assert!(!old.exists(), "no file where the note was");
    type_in(&mut shell, gate, " Then deleted.");
    std::fs::remove_file(&moved).unwrap();
    let bell = shell.world_entry("NPCs/Bellkeeper.md", "npc", "");
    shell.reload_index(Some(bell));
    type_in(&mut shell, bell, " Bell words.");
    let bell_path = shell.campaign().path.join("NPCs/Bellkeeper.md");
    let bell_file = read_note(&bell_path);
    std::fs::remove_file(&bell_path).unwrap();
    let gate_place = note_id(&mut shell, "Gate");
    shell.show_note(gate_place);
    // The messages stand after a short note, so a low window has them where the bar is.
    shell.resize(960., 640.);
    shell.update_app(|app| {
        let act = "The river rose in the night, and the road at the lower ford is under water.";
        app.world_page.acts.say(format!("{campaign}/tide"), act);
    });
    let bar = shell.expect_unclipped("Window results");
    shell.pointer_batch(vec![crate::gui::harness::pointer::hover(bar.center())]);
    shell.reload_index(None);
    assert_eq!(unsaved(&mut shell), 2, "the words wait");
    let gone = "The note for your unsaved text of Gatekeeper is gone from its folder. It was deleted or moved out of the campaign.";
    assert!(
        shell.has_text(|words| words.contains(gone)),
        "the footer says so: {:?}",
        probe::names()
    );
    // The words that wait come where the result is, so it closes and does not go away from the
    // pointer.
    let copies = probe::find_all("Copy my draft");
    let meets = copies.iter().any(|copy| copy.intersects(&bar));
    assert!(meets, "{bar:?} is not over {copies:?}");
    shell.expect_no_target("Window results", "a message came under it");
    shell.update_app(|app| app.world_page.acts.clear());
    shell.resize(1200., 800.);
    let copy_of = |note: Uuid| format!("id:world-waiting-copy-{note}-text");
    let discard_of = |note: Uuid| format!("id:world-waiting-discard-{note}-text");
    assert_eq!(probe::find_all("Copy my draft").len(), 2);
    for (note, typed, other) in [(bell, " Bell words.", gate), (gate, " Then deleted.", bell)] {
        let copy = shell.expect_unclipped(&copy_of(note));
        let expected = shell
            .read_app(|app| app.world_page.reader.texts().words(campaign, note))
            .unwrap();
        assert!(expected.contains(typed));
        shell.click_at(copy.center());
        assert!(shell.has_target("Copied"));
        assert_eq!(shell.clipboard_text(), Some(expected));
        shell.expect_unclipped(&copy_of(other));
    }
    assert_eq!(unsaved(&mut shell), 2, "Copy keeps both drafts");
    shell.click(&discard_of(bell));
    shell.click(&discard_of(gate));
    assert_eq!(unsaved(&mut shell), 0, "Discard lets the words go");
    shell.click("1 older result");
    shell.click("Undo discard of Bellkeeper");
    assert_eq!(unsaved(&mut shell), 1, "A's Undo gives A's words back");
    shell.click("Undo discard of Gatekeeper");
    assert_eq!(unsaved(&mut shell), 2, "its Undo gives them back");
    std::fs::write(&bell_path, &bell_file).unwrap();
    shell.open_note(bell);
    shell.click("Text");
    shell.press("ctrl-s");
    assert!(
        read_note(&bell_path).contains(" Bell words."),
        "the words are saved to the note that came back"
    );
    let keep = shell.world_entry("NPCs/Keep Warden.md", "npc", "");
    shell.reload_index(Some(keep));
    type_in(&mut shell, keep, " Unreadable next.");
    std::fs::write(
        shell.campaign().path.join("NPCs/Keep Warden.md"),
        "---\nsplat_schema: 2\nsplat_id: [\n---\n",
    )
    .unwrap();
    shell.show_note(gate_place);
    shell.reload_index(None);
    assert!(
        shell.has_text(|words| words.contains(
            "Your unsaved text of Keep Warden waits: its note changed on disk and cannot be written now."
        )),
        "an unreadable note's words wait"
    );
}

#[test]
fn world_part_of_safety() {
    let mut shell = world("world-part-of-safety", default_size());
    shell.flat_note("District.md", "", "A note.\n");
    shell.flat_note(
        "District #2/Old Guard.md",
        "splat_type: faction",
        "A faction.\n",
    );
    let company = shell.flat_note(
        "District #2/Old Company.md",
        "splat_type: organization",
        "A company.\n",
    );
    shell.flat_note("District #2/Old.md", "splat_type: location", "A place.\n");
    let rook = shell.flat_note(
        "NPCs/Rook.md",
        "splat_type: npc\nsplat_part_of:\n- '[[Old Guard]]'",
        "Keeps the yard.\n",
    );
    shell.reload_index(Some(rook));
    let base = shell.campaign().path;
    let rook_path = base.join("NPCs/Rook.md");
    let rook_before = read_note(&rook_path);
    let made = |name: &str| base.join(format!("District #2/{name}.md"));
    shell.show_note(rook);
    shell.choose_menu("Change Member of", "Add another…");
    // The file has another name than the note, so the link needs the path.
    shell.type_text("Watch?");
    shell.press("enter");
    assert!(!made("Watch").exists(), "a link would name District");
    assert_eq!(read_note(&rook_path), rook_before);
    shell.expect_contains("A link cannot name District #2/Watch.md");
    shell.expect_no_target(
        "Create organization “Watch?” · District #2/Watch.md",
        "the picker says why before a press",
    );
    // Groups come first, and Enter does not pass over a better name among the others.
    for words in ["", "Old"] {
        shell.click("Find an organization");
        shell.press("ctrl-a backspace");
        shell.type_text(words);
        let group = shell.expect_bounds("Old Company", "a group").top();
        let other = shell.unique_text(|text, _| text == "Other notes");
        assert!(
            other.is_some_and(|(_, other)| group < other.top()),
            "the group stands before the others"
        );
    }
    shell.capture("world-part-of__01-groups-first__1200x800");
    shell.press("enter");
    assert_eq!(read_note(&rook_path), rook_before);
    shell.press("down up enter");
    let saved = read_note(&rook_path);
    let (guard, company) = ("- '[[Old Guard]]'\n", format!("- {company}\n"));
    let list = format!("{guard}{company}");
    assert!(saved.contains(&list), "{saved}");
    // The rows of an open menu keep their links when the file changes the order.
    shell.reload_index(Some(rook));
    let first = shell.expect_unclipped(Query::link("Old Guard"));
    let comma = shell
        .drawn_words()
        .into_iter()
        .any(|(words, at)| words == "," && first.contains(&at.center()));
    assert!(
        comma,
        "a comma separates the two group links inside the first target"
    );
    shell.click("Change Member of");
    shell.press("down");
    let turned = saved.replace(&list, &format!("{company}{guard}"));
    std::fs::write(&rook_path, &turned).unwrap();
    shell.reload_index(Some(rook));
    shell.press("enter");
    assert_eq!(read_note(&rook_path), turned.replace(guard, ""));
    std::fs::write(&rook_path, &rook_before).unwrap();
    shell.reload_index(Some(rook));
    shell.choose_menu("Change Member of", "Add another…");
    shell.type_text("Watch");
    shell.click("Create organization “Watch” · District #2/Watch.md");
    let saved = read_note(&rook_path);
    assert!(made("Watch").exists(), "the organization note is made");
    assert!(
        read_note(made("Watch")).contains("splat_type: organization"),
        "a new group offers the built-in organization fields"
    );
    assert!(
        saved.contains("[[Watch]]"),
        "Rook joins Watch by its name: {saved}"
    );
    let undo = "Undo change to Member of";
    shell.click(undo);
    assert_eq!(read_note(&rook_path), rook_before);
    assert!(!made("Watch").exists(), "Undo removes the note it made");
    shell.reload_index(Some(rook));
    shell.choose_menu("Change Member of", "Remove Old Guard");
    let saved = read_note(&rook_path);
    assert!(
        !saved.contains("Old Guard"),
        "Remove takes Old Guard away: {saved}"
    );
    shell.click(undo);
    assert_eq!(read_note(&rook_path), rook_before);
    shell.reload_index(Some(rook));
    look_up(&mut shell, "Rook");
    shell.edit_fields();
    shell.choose_menu("id:lookup-world-change-part_of", "Remove Old Guard");
    let saved = read_note(&rook_path);
    assert!(
        !saved.contains("Old Guard"),
        "Lookup also takes the group away: {saved}"
    );
}

fn world_link(body: &str) -> (Shell, Uuid) {
    let mut shell = world("world-entry-links", default_size());
    let from = shell.flat_note("NPCs/Linker.md", "splat_type: npc", body);
    (shell, from)
}

pub(crate) fn press_link(shell: &mut Shell, words: &str) {
    let link = shell
        .text_bounds(|s| s.contains(words))
        .unwrap_or_else(|| panic!("no text {words}"));
    shell.click_at(gpui::point(link.left() + px(5.), link.center().y));
}

fn a_first_open_of_an_editable_note_reaches_its_heading() {
    let (mut shell, from) = world_link("[[Fern#Ford|Find Ford]]\n");
    let to = shell.flat_note(
        "NPCs/Fern.md",
        "splat_type: npc",
        &format!(
            "[[#Ford|Ford again]]\n\n## Road\n\n{}### Ford\n\n{}",
            "On the road.\n\n".repeat(65),
            "More words.\n\n".repeat(50)
        ),
    );
    shell.reload_index(Some(to));
    shell.show_note(from);
    press_link(&mut shell, "Find Ford");
    assert_eq!(shell.selected_world_note(), Some(to));
    let offset = shell.world_offset(to);
    assert!(
        offset < px(-500.),
        "first visit to a typed NPC linked at its H3: {offset:?}"
    );
    shell.update(move |root, _, _| {
        root.pages
            .world
            .jump
            .scroll(to)
            .set_offset(gpui::point(px(0.), px(0.)))
    });
    let road = probe::find_all("Section: Road");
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
    let offset = shell.world_offset(to);
    assert!(
        offset < px(-500.) && shown(&mut shell, "More words."),
        "the jump opens Road and lands on Ford: {offset:?}"
    );
    shell.press("alt-left");
    shell.settle();
    shell.expect_world_note(to, "Back stays in Fern");
    assert!(
        shell.has_text(|words| words.contains("Ford again")),
        "Back returns to the source sentence"
    );
    shell.press("alt-right");
    shell.settle();
    assert_eq!(shell.selected_world_note(), Some(to));
    assert_eq!(shell.world_offset(to), offset);
    shell.insert_text("Fog.");
    let campaign = shell.campaign().id;
    let words =
        shell.update(|root, _, cx| root.pages.world.jump.editor(campaign, to).read(cx).words);
    assert!(
        words.contains("### Ford\nFog.\n"),
        "typing after a jump leaves the heading intact: {words}"
    );
}

#[test]
fn ambiguous_links_end_when_either_reader_changes() {
    for lookup in [false, true] {
        let mut shell = world("world-changing-choices", default_size());
        let dir = shell.campaign().path;
        let source = shell.flat_note("Road.md", "splat_type: location", "[[Zzzzzz]]");
        let other = shell.flat_note("Ford.md", "splat_type: location", "A boat.");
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
        for change in ["source", "delete"] {
            shell.update_and_notify(|root| {
                let index = root.app.lookup.index().unwrap();
                let to = index.note_link("Zzzzzz", None);
                if lookup {
                    root.app.lookup.open_destination(&to);
                } else {
                    root.app.world_page.reader.follow(&index, &to);
                }
            });
            assert_eq!(
                count(&mut shell),
                2,
                "Lookup {lookup} offers both files before {change}"
            );
            if change == "source" {
                open(&mut shell, other);
            } else {
                std::fs::remove_file(dir.join("South/Zzzzzz.md")).unwrap();
                shell.reload_index(Some(source));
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

/// Find has the title, each value and the text of a note. Replace looks in the text only, and it
/// starts at a match there that is in view.
#[test]
fn find_reads_the_title_and_the_values_of_a_note() {
    let mut shell = world("world-find-values", small_size());
    shell.world_entry("Locations/Emberfall.md", "location", "");
    shell.world_entry("Organizations/Emberfall Watch.md", "organization", "");
    let road = "Beside the road.\n\n".repeat(40);
    let written = |first, second| {
        format!(
            "{road}The {first} sleeps. A guard hits for 7 (2d4 + 2) damage.\n\n{road}The {second} wakes.\n"
        )
    };
    let (same, both) = (written("watch", "watch"), written("patrol", "patrol"));
    let pell = shell.flat_note(
        "NPCs/Captain Pell.md",
        "splat_type: npc\nsplat_status: alive\nsplat_occupation: watch captain\n\
         splat_in: '[[Emberfall]]'\nsplat_part_of: ['[[Emberfall Watch]]', '[[Lost Guild]]']\n\
         tags: [gate, toll]",
        &same,
    );
    shell.reload_index(Some(pell));
    let path = shell.campaign().path.join("NPCs/Captain Pell.md");
    let file = read_note(&path);
    let campaign = shell.campaign().id;
    for lookup in [true, false] {
        match lookup {
            true => look_up(&mut shell, "Captain Pell"),
            false => {
                shell.click("Close Lookup");
                shell.show_note(pell);
            }
        }
        let (find, scroll) = shell.update(|root, _, _| {
            let jump = match lookup {
                true => &mut root.pages.lookup.jump,
                false => &mut root.pages.world.jump,
            };
            (jump.find.clone(), jump.scroll(pell))
        });
        let text = match lookup {
            true => Query::under(("lookup-entry", pell.as_u128() as u64), "Text"),
            false => Query::under(("world-reader", pell.as_u128() as u64), "Text"),
        };
        let (body, view) = (shell.expect_bounds(text, "the text"), scroll.bounds());
        let buttons = ["Pin…", "Add to Log", "Add field", "Start fight"];
        let head = shell.texts().into_iter().filter(|(words, at)| {
            let above = at.top() >= view.top() && at.bottom() <= body.top();
            above && at.left() >= view.left() && !buttons.contains(&&**words)
        });
        let head: std::collections::BTreeSet<_> = head.map(|(words, _)| words).collect();
        for words in ["Alive", "watch captain", "Emberfall Watch"] {
            assert!(head.contains(words), "{words} among {head:?}");
        }
        // Lookup keeps the name and the type over the text that scrolls.
        for words in ["Captain Pell", "NPC"] {
            assert_eq!(head.contains(words), !lookup, "{words} among {head:?}");
            assert!(shell.finds(&find, words), "Lookup {lookup}: {words}");
            assert_eq!(shell.marks_miss(words), None, "Lookup {lookup}");
        }
        assert_eq!(
            shell.not_found(&find, &scroll, &head),
            Vec::<String>::new(),
            "Lookup {lookup}"
        );
        assert!(
            shell.finds(&find, "NPCs/Captain Pell.md"),
            "File and source"
        );
        assert!(
            shell.finds(&find, "Member of Emberfall Watch"),
            "a value with its label"
        );
        assert!(shell.finds(&find, "watch"));
        shell.expect_words("1 of 4");
        let reader = if lookup { "01-lookup" } else { "02-world" };
        shell.capture(&format!("world-find-values__{reader}__960x640"));
        shell.press("escape");

        // The words, the current match in Find and the count then. The count in Replace, and the
        // text after one Replace.
        for (words, at, before, after, one) in [
            ("watch", 0, "1 of 4", "1 of 2", written("patrol", "watch")),
            ("watch", 1, "2 of 4", "1 of 2", written("patrol", "watch")),
            ("watch", 3, "4 of 4", "2 of 2", written("watch", "patrol")),
            ("captain", 1, "2 of 3", "No matches", same.clone()),
            ("zebra", 0, "No matches", "No matches", same.clone()),
        ] {
            let all = if one == same { &same } else { &both };
            for (act, end) in [("Replace", &one), ("Replace all", all), ("escape", &same)] {
                let case = format!("Lookup {lookup}, {words} {at}, {act}");
                shell.update(|root, window, cx| {
                    let jump = match lookup {
                        true => &mut root.pages.lookup.jump,
                        false => &mut root.pages.world.jump,
                    };
                    let editor = jump.editor(campaign, pell);
                    editor.focus(window, cx);
                });
                shell.in_window(|window, cx| find.excerpt(words, at, window, cx));
                shell.settle();
                assert!(shell.shows_text(before), "{case}: Find says {before}");
                shell.press("ctrl-h");
                assert!(shell.shows_text(after), "{case}: Replace says {after}");
                if after != "No matches" {
                    let (view, found) = (scroll.bounds(), shell.current_match());
                    let found = found.expect(&case);
                    assert!(view.intersect(&found) == found, "{case}: {found:?}");
                }
                match act {
                    "escape" => shell.press("escape"),
                    _ => {
                        shell.replace_in("Replace with", "patrol");
                        shell.click(act);
                        shell.press("escape");
                    }
                }
                shell.expect_no_target("Replace with", &case);
                shell.press("ctrl-s");
                assert_eq!(read_note(&path), file.replace(&same, end), "{case}");
                if *end != same {
                    shell.press("ctrl-z ctrl-s");
                    assert_eq!(read_note(&path), file, "{case}: Undo");
                }
            }
        }
    }

    // A creature has no text to change: Ctrl+H does nothing, in Find and before it.
    look_up(&mut shell, "Aboleth");
    let find = shell.read(|root| root.pages.lookup.jump.find.clone());
    let aboleth = shell.read_app(|app| app.lookup.current_id()).unwrap();
    shell.in_window(|window, cx| find.focus_reader(window, cx));
    shell.press("ctrl-h");
    shell.expect_no_target("Find count", "Find stays closed");
    for (words, at) in [("history", 0), ("tentacle", 1), ("zebra", 0)] {
        shell.in_window(|window, cx| find.excerpt(words, at, window, cx));
        shell.settle();
        let seen = |shell: &mut Shell| {
            let counts = shell.visible_words();
            let count = counts.filter(|text| text.contains(" of ") || text == "No matches");
            (count.collect::<Vec<_>>(), shell.current_match())
        };
        let before = seen(&mut shell);
        assert_eq!(before.1.is_some(), words != "zebra", "{before:?}");
        for keys in ["ctrl-h", "ctrl-alt-enter"] {
            shell.press(keys);
            shell.expect_no_target("Replace with", words);
            assert_eq!(seen(&mut shell), before, "{words}, {keys}");
        }
        shell.press("escape");
        shell.expect_no_target("Find count", words);
    }
    assert_eq!(shell.read_app(|app| app.lookup.current_id()), Some(aboleth));
    // Replace that the DM opened in a note stays out of the creature, and so do its keys.
    look_up(&mut shell, "Captain Pell");
    shell.in_window(|window, cx| find.focus_reader(window, cx));
    shell.press("ctrl-h");
    shell.expect_target("Replace with", "a note takes changes");
    shell.press("alt-left");
    assert_eq!(shell.read_app(|app| app.lookup.current_id()), Some(aboleth));
    shell.press("ctrl-f");
    shell.type_text("grappled");
    shell.expect_no_target("Replace with", "Aboleth");
    let counts = |shell: &mut Shell| {
        let all = shell.visible_words();
        all.filter(|text| text.starts_with("1 of ") || text.starts_with("Replaced"))
            .collect::<Vec<_>>()
    };
    let before = counts(&mut shell);
    assert_eq!(before.len(), 1, "{before:?}");
    shell.press("ctrl-alt-enter");
    assert_eq!(
        counts(&mut shell),
        before,
        "the hidden Replace says nothing"
    );
}

#[test]
fn one_walk_through_world_search_is_one_visit() {
    let mut shell = world_over("world-walk", Seed::Campaign, default_size());
    let notes = ["Ash", "Bay", "Cove", "Dune"].map(|name| {
        shell.flat_note(
            &format!("{name}.md"),
            "splat_type: location",
            "A vesperbell rings.",
        )
    });
    shell.reload_index(None);
    shell.type_in("Search the world", "vesperbell");
    assert!(row_shown(&mut shell, "Ash"));
    shell.update(|root, window, cx| root.pages.world.list.keys.focus(window, cx));
    shell.press("enter");
    shell.expect_world_note(notes[0], "Enter opens the first note");
    shell.expect_no_target("Keyboard row", "Enter goes into the first reader");
    shell.click_starting("Ash ·");
    for id in &notes[1..] {
        shell.press("down");
        shell.wait(std::time::Duration::from_millis(150));
        shell.expect_world_note(*id, "each pause shows its row");
    }
    let passage = shell.read_app(|app| app.world_page.passage());
    assert_ne!(passage, 0, "the last search result opened at a passage");
    shell.press("enter");
    assert_eq!(shell.read_app(|app| app.world_page.passage()), passage);
    shell.press("alt-left");
    shell.expect_world_note(notes[0], "one Back goes before the walk");
    shell.press("alt-right");
    shell.expect_world_note(notes[3], "Forward goes to the final preview");
    assert_eq!(shell.read_app(|app| app.world_page.passage()), passage);

    shell.click("Search the world");
    for id in [notes[2], notes[1]] {
        shell.press("up");
        shell.wait(std::time::Duration::from_millis(150));
        shell.expect_world_note(id, "the field starts a new walk");
    }
    shell.press("enter");
    shell.expect_focus("Search the world");
    shell.press("alt-left");
    shell.expect_world_note(notes[3], "Enter in the field adds no visit");
    shell.press("alt-right");
    shell.expect_world_note(notes[1], "Forward reaches the end of the new walk");

    // A walk can end on a file that Splat cannot read. Forward opens that file again.
    let broken = "Eddy vesperbell.md";
    let path = shell.campaign().path.join(broken);
    std::fs::write(path, "---\nsplat_kind: world\nsplat_name: [Eddy\n---\n").unwrap();
    shell.reload_index(None);
    let shows = |shell: &mut Shell, path: &str| -> bool {
        shell.read_app(|app| app.world_page.repair_open(path))
    };
    shell.click_starting("Bay ·");
    shell.click_starting(broken);
    assert!(shows(&mut shell, broken), "the row opens the file");
    shell.press("alt-left");
    assert!(!shows(&mut shell, broken));
    shell.press("alt-right");
    assert!(
        shows(&mut shell, broken),
        "Forward opens the last thing that the DM read"
    );
    // A file that Splat can read again is no stop.
    shell.press("alt-left");
    shell.flat_note(broken, "splat_type: location", "It rings.");
    shell.reload_index(None);
    shell.press("alt-right");
    shell.expect_world_note(notes[1], "Forward has nothing to open");
    // The file of the open note itself can break.
    let bay = "Bay.md";
    std::fs::write(shell.campaign().path.join(bay), "---\nsplat_kind: [\n---\n").unwrap();
    shell.reload_index(None);
    shell.click("Clear world search");
    shell.click_starting(bay);
    shell.press("alt-left");
    assert!(!shows(&mut shell, bay));
    shell.press("alt-right");
    assert!(
        shows(&mut shell, bay),
        "Forward opens the broken file of the note"
    );
}

#[test]
fn a_search_excerpt_keeps_its_occurrence_in_world() {
    for lookup in [false, true] {
        let mut shell = world("world-search-passage", default_size());
        let body = format!(
            "## Quay\n\nA vesperbell rings.\n\n{}## Quay\n\nA vesperbell rings.\n\n{}",
            "Beside the wall.\n\n".repeat(70),
            "After the crossing.\n\n".repeat(60)
        ) + "A lanternfish. A bonbon.\n\n"
            + &"Past the ford.\n\n".repeat(40);
        let expected = body.rfind("vesperbell").unwrap();
        let id = shell.flat_note("Road.md", "splat_type: location", &body);
        shell.reload_index(Some(id));
        if lookup {
            shell.click("Lookup");
        } else {
            shell.click("Search the world");
        }
        shell.insert_text("vesperbell");
        if lookup {
            // The first match is on the first screen, so the note opens at its top. A match
            // further down comes to the name, which stays. The mark waits for the DM.
            let (first, far) = (body.find("vesperbell"), body.find("lanternfish"));
            let campaign = shell.campaign().id;
            for (words, at, moves) in [("lanternfish", far, true), ("vesperbell", first, false)] {
                shell.press("ctrl-k");
                shell.replace_in(crate::lookup::SEARCH_NAME, words);
                shell.wait(std::time::Duration::from_secs(5));
                let (offset, marked) = shell.update(|root, _, cx| {
                    let reader = &mut root.pages.lookup.jump;
                    let marked = reader.editor(campaign, id).marked(cx);
                    (reader.scroll(id).offset().y, marked)
                });
                assert_eq!(offset < px(-200.), moves, "{words}: {offset:?}");
                assert_eq!(marked.map(|marked| marked.start), at, "{words}");
                let name = shell.unique_text(|text, at| text == "Road" && at.left() > px(700.));
                assert!(name.is_some(), "{words}: the name stays in view");
            }
            let marked = |shell: &mut Shell| {
                shell.update(|root, _, cx| {
                    let reader = root.pages.lookup.jump.editor(campaign, id);
                    reader.marked(cx).map(|marked| marked.start)
                })
            };
            let find = |shell: &mut Shell, words: &str| {
                shell.press("ctrl-k");
                shell.replace_in(crate::lookup::SEARCH_NAME, words);
                shell.settle();
            };
            find(&mut shell, "lanternfish");
            shell.update(|root, window, cx| {
                let reader = root.pages.lookup.jump.editor(campaign, id);
                reader.set_caret(0, window, cx);
            });
            assert_eq!(marked(&mut shell), far, "the caret can move");
            find(&mut shell, "Road");
            assert_eq!(marked(&mut shell), None, "the name matches, not the text");
            // Both halves of a marked passage need their own Find mark.
            find(&mut shell, "bonbon");
            shell.press("enter ctrl-f ctrl-a");
            shell.type_text("bon");
            shell.settle();
            shell.expect_words("1 of 2");
            assert_eq!(marked(&mut shell), body.find("bonbon"));
            let picture = shell.capture_pixels("world-search-passage__two-matches__1200x800");
            let first = shell.current_match().expect("the first half of bonbon");
            let edge = crate::gui::theme::colors().result.warning;
            let x = first.center().x;
            let next = x + first.size.width;
            assert!(shell.has_ink(&picture, gpui::point(x, first.top()), edge));
            assert!(!shell.has_ink(&picture, gpui::point(next, first.top()), edge));
            assert!(
                shell.has_ink(&picture, gpui::point(next, first.bottom() - px(2.)), edge),
                "the second bon needs its own edge in the marked passage at {first:?}"
            );
            shell.press("escape");
            // The controls of the fields are far above the passage. They come into view.
            find(&mut shell, "lanternfish");
            shell.edit_fields();
            let first = shell.expect_unclipped("Change type");
            let focused = crate::gui::kit::probe::focused().map(|(at, _)| at);
            assert_eq!(focused, Some(first), "the first control has the keyboard");
            shell.press("escape");
            assert_eq!(marked(&mut shell), far, "and the text did not change");
            shell.update(|root, window, cx| {
                let reader = root.pages.lookup.jump.editor(campaign, id);
                reader.focus(window, cx);
            });
            shell.insert_text("x");
            assert_eq!(marked(&mut shell), None, "an edit ends the mark");
            shell.press("ctrl-z");
            find(&mut shell, "vesperbell");
        }
        if !lookup {
            shell.press("enter");
            let marked = |shell: &mut Shell| {
                let campaign = shell.campaign().id;
                shell.update(|root, _, cx| {
                    let reader = root.pages.world.jump.editor(campaign, id);
                    reader.marked(cx).is_some()
                })
            };
            assert!(marked(&mut shell), "World marks the match");
            for (words, marks) in [("Road", false), ("vesperbell", true)] {
                shell.replace_in("Search the world", words);
                shell.press("enter");
                assert_eq!(marked(&mut shell), marks, "{words}");
            }
        }
        shell.click(if lookup {
            "id:lookup-world-sections"
        } else {
            "id:world-sections"
        });
        let line = body[..expected].lines().count();
        shell.click(&format!("Quay · Line {line}"));
        shell.reload_index(Some(id));
        if lookup {
            shell.click("Open in World");
        }
        shell.settle();
        assert_eq!(shell.selected_world_note(), Some(id));
        let campaign = shell.campaign().id;
        let offset = shell.world_offset(id);
        let caret = shell.world_caret(campaign, id);
        assert_eq!(caret, expected, "Lookup {lookup}: second occurrence");
        assert!(
            offset < px(-500.),
            "Lookup {lookup}: passage in view {offset:?}"
        );
    }
}

fn quay(shell: &mut Shell) -> Uuid {
    shell.flat_note("Quay.md", "splat_type: location", "By the sea.")
}

#[test]
fn expand_mentions_and_open_the_source_line() {
    let mut shell = world("world-from-other-notes", default_size());
    let id = quay(&mut shell);
    let body = format!(
        "[[Quay]] sent a letter.\n\nQuay is near.\n\nQuay is quiet.\n\nQuay is small.\n\n{}Quay has lights.\n\n{}",
        "Beside the road.\n\n".repeat(70),
        "After the crossing.\n\n".repeat(60)
    );
    let source = shell.flat_note("Road.md", "splat_type: location", &body);
    for day in 1..=30 {
        shell.flat_note(
            &format!("Day {day:02}.md"),
            "splat_type: lore",
            "At [[Quay]].",
        );
    }
    shell.open_note(id);
    shell.click("Backlinks · Lore 30");
    shell.expect_no_target("Day 25", "the first notes only");
    shell.click("Show 6 more");
    shell.expect_target("Day 30", "the button shows the rest");
    shell.click("Backlinks · Lore 30");
    shell.target_starting("Backlinks · Locations");
    shell.target_starting("Mentions · ");
    shell.expect_no_target("Quay has lights.", "only three mentions initially");
    shell.click("Show 1 more");
    shell.click(Query::link("Quay has lights."));
    shell.settle();
    assert_eq!(shell.selected_world_note(), Some(source));
    let campaign = shell.campaign().id;
    let caret = shell.world_caret(campaign, source);
    assert_eq!(caret, body.find("Quay has lights.").unwrap());
    shell.press("alt-left");
    shell.settle();
    shell.expect_bounds(Query::link("Quay has lights."), "Back keeps Road expanded");
    let source_at = shell.read_app(|app| app.lookup.index().unwrap().position(source).unwrap());
    let number = body[..caret].lines().count();
    shell.click(&format!("id:world-link-mention-{source_at}-{number}"));
    shell.settle();
    let linked = shell.world_caret(campaign, source);
    assert_eq!(
        linked,
        caret + "[[".len(),
        "Link mention opens the edited occurrence"
    );
    shell.press("alt-left");
    shell.choose_menu("Add field", "Status");
    shell.click(Query::menu("Other…"));
    shell.type_text("waiting");
    shell.press("ctrl-s");
    shell.open_note(source);
    shell.click_through(&["Recent actions", "Undo change to Road"]);
    let root = shell.campaign().path;
    assert!(read_note(root.join("Road.md")).ends_with(&body));
    let edited = read_note(root.join("Quay.md"));
    assert!(
        edited.contains("waiting"),
        "the other note keeps its change"
    );
    // The new link has a blank, which ends the definition that a footnote is. The definition in the
    // next line stays, and the pane opens the link.
    let front = "splat_type: location\naliases: [Pier]";
    let pier = shell.flat_note("Old Pier.md", front, "Wet planks.");
    for (name, quote) in [("Bill", ""), ("Letter", "> ")] {
        let note = |shown: &str, gap: &str| {
            format!(
                "See [the map][map].\n\n{quote}[^1]: {shown}\n{gap}{quote}[map]: Maps/Keep.md\n"
            )
        };
        let (before, gap) = (note("Pier", ""), format!("{}\n", quote.trim_end()));
        let after = note("[[Old Pier|Pier]]", &gap);
        let source = shell.flat_note(&format!("{name}.md"), "splat_type: lore", &before);
        shell.open_note(pier);
        let index = shell.read_app(|app| app.lookup.index().unwrap());
        let at = index.position(source).unwrap();
        shell.click(&format!("id:world-link-mention-{at}-2"));
        shell.settle();
        let file = root.join(format!("{name}.md"));
        let written = read_note(&file);
        assert!(written.ends_with(&after), "{written:?} has not {after:?}");
        let caret = shell.world_caret(campaign, source);
        assert_eq!(caret, after.find("|Pier").unwrap() + 1, "{name}");
        shell.click(&format!("Undo change to {name}"));
        assert!(read_note(&file).ends_with(&before));
    }
    // No empty line helps a footnote over two lines, so the note stays.
    let split = "See [the map][map].\n\n[^1]:\nPier\n[map]: Maps/Keep.md\n";
    let source = shell.flat_note("Split.md", "splat_type: lore", split);
    shell.open_note(pier);
    let index = shell.read_app(|app| app.lookup.index().unwrap());
    let at = index.position(source).unwrap();
    shell.click_starting(&format!("id:world-link-mention-{at}-"));
    shell.expect_words(
        "A link here would break another link in this note. Open the note to edit this mention.",
    );
    assert!(read_note(root.join("Split.md")).ends_with(split));
}

#[test]
fn a_session_excerpt_opens_the_actual_occurrence() {
    use crate::gui::pages::sessions::tests::{new_session_on_page, session_file};

    let mut shell = world_over("world-session-passage", Seed::Campaign, default_size());
    let id = quay(&mut shell);
    new_session_on_page(&mut shell, "The crossing");
    let file = session_file(&mut shell);
    let source = crate::world::note_id(&crate::world::indexed_path(&shell.campaign().path, &file));
    let body = format!(
        "# The crossing\n\n## What happened\n\nSilver coins fell at DC 230.\n\n[[Quay|The pier]] was empty.\n\n{}[[Quay|The pier]] was empty.\n\nA vesperbell rang.\n\n{}The silver key glowed at DC 23.\n\nBeyond the ford.\n\n{}",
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
    let landed = shell.world_offset(source);
    assert!(
        landed < px(-500.) && shell.shows_text("A vesperbell rang."),
        "Recent play opened the second link at {landed:?}"
    );
    shell.click("id:nav-back");
    assert_eq!(shell.selected_world_note(), Some(id));
    shell.click("id:nav-forward");
    shell.settle();
    assert_eq!(shell.selected_world_note(), Some(source));
    assert_eq!(shell.world_offset(source), landed);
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
    shell.expect_world_note(source, "Back returns to the session preview");
    let stale = shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        let item = &index.items[index.position(source).unwrap()];
        item.lines
            .iter()
            .find_map(|line| line.search_excerpt(&["vesperbell".into()]))
            .unwrap()
            .1
    });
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
    shell.expect_contains("The passage changed.");

    // Lookup leaves out the line of the template. It read the note before the campaign got another name.
    // The row and the reader show the place with all the words, and the session opens there.
    let campaign = shell.campaign();
    let headed = shell.read_app(|app| {
        let note = app.sessions.gv_selected_note().unwrap();
        let heading = format!("# Session {}: {}", note.number, note.title);
        format!("{heading}\n\n{}, {}\n\n{body}", note.date, campaign.name)
    });
    shell.click("Session");
    shell.update_and_notify(|root| {
        root.app.sessions.gv_note_set(&headed);
        root.app.sessions.flush();
    });
    for (search, found) in [("silver key", "silver key"), ("dc 23", "DC 23.")] {
        shell.show_page(Page::World);
        shell.press("ctrl-k");
        shell.type_text(search);
        let row = shell.read_app(|app| app.lookup.result_row(0).unwrap());
        assert!(row.title.ends_with("The crossing"), "{}", row.title);
        assert!(row.line.unwrap().ends_with("silver key glowed at DC 23."));
        if search == "silver key" {
            let words = std::fs::read_to_string(campaign.path.join("Campaign.md")).unwrap();
            let words = words.replace(&*campaign.name, "Ash Coast");
            shell.outside_change_of("Campaign.md", words.as_bytes(), |root| {
                root.app.campaigns.switcher_label() == "Ash Coast"
            });
        }
        shell.click("id:lookup-open");
        shell.settle();
        let caret = shell.update(|root, _, cx| {
            let editor = crate::gui::pages::sessions::note::visible_editor(root).unwrap();
            editor.caret(cx)
        });
        assert_eq!(caret, headed.find(found).unwrap(), "{search}");
    }
}

fn links_to_missing_headings_end_at_once() {
    let (mut shell, from) = world_link("[[Road Log#Ford|Find ford]]\n");
    let dir = shell.campaign().path;
    std::fs::write(
        dir.join("Road Log.md"),
        "# Road Log\n\nRoad notes.\n\n[[Road Log#Mill|Find mill]] here.\n\n[[Other book|Other book without heading]] here.\n",
    )
    .unwrap();
    std::fs::write(dir.join("Other book.md"), "# Other book\n\nOther words.\n").unwrap();
    shell.reload_index(None);
    let id = note_id(&mut shell, "Road Log");
    shell.show_note(from);
    let wanted = |shell: &mut Shell| shell.read(|root| root.pages.world.jump.asked.pending());
    press_link(&mut shell, "Find ford");
    assert_eq!(shell.selected_world_note(), Some(id));
    assert_eq!(wanted(&mut shell), None, "Ford");
    shell.expect_contains("no heading “Ford”");
    press_link(&mut shell, "Find mill");
    assert_eq!(wanted(&mut shell), None, "Mill");
    shell.expect_contains("no heading “Mill”");
    press_link(&mut shell, "Other book without heading");
    assert_eq!(wanted(&mut shell), None);
    shell.show_note(id);
    assert_eq!(wanted(&mut shell), None);
    assert_eq!(shell.world_offset(id), px(0.));
}

#[test]
fn world_answers_stay_with_their_questions() {
    const NAME: &str = "world-answers";
    let mut shell = world_over(NAME, Seed::Campaign, small_size());
    let ira = shell.flat_note("Ira.md", "splat_type: npc", "- [ ] Who sent Ira?\n");
    let esen = shell.flat_note("Esen.md", "splat_type: npc", "- [ ] Has Esen arrived?\n");
    let toll =
        "The map is at https://a.example/ford_map.\n\n## Questions\n\n- Who takes the toll?\n";
    let ford = shell.flat_note("Ford.md", "splat_type: location", toll);
    let path = shell.campaign().path.join("Ira.md");
    shell.reload_index(Some(ira));
    shell.resize(1200., 800.);
    shell.open_note(ford);
    shell.capture("world-answers__01-address__1200x800");
    shell.click_starting("Tasks and questions ·");
    // An item without a box takes its answer here too.
    shell.expect_unclipped("Resolve: Who takes the toll?");
    shell.capture("world-answers__02-question__1200x800");
    shell.resize(960., 640.);
    shell.click("Answer Who takes the toll?");
    shell.insert_text("The miller");
    shell.press("enter");
    let ford = read_note(shell.campaign().path.join("Ford.md"));
    assert!(
        ford.ends_with("- [x] Who takes the toll? The miller\n"),
        "{ford}"
    );
    shell.click("Answer Who sent Ira?");
    shell.press("escape");
    shell.expect_focus("Answer Who sent Ira?");
    shell.click("Answer Who sent Ira?");
    shell.update(|root, window, cx| root.pages.world.list.keys.focus(window, cx));
    shell.press("end");
    shell.wait(std::time::Duration::from_millis(150));
    shell.expect_world_note(ira, "a blank answer lets the reader follow");
    assert!(!shell.read_app(|app| app.world_page.has_answers()));
    shell.click_starting("Tasks and questions ·");
    let original = "  The ferryman  ";
    for (question, words) in [
        ("Who sent Ira?", original),
        ("Has Esen arrived?", "At dusk"),
    ] {
        shell.click(&format!("Answer {question}"));
        shell.insert_text(words);
        shell.press("escape");
        shell.expect_focus(&format!("Save answer to {question}"));
        shell.press("escape");
        shell.expect_focus(question);
        shell.expect_unclipped(&format!("Save answer to {question}"));
        let field = shell.expect_unclipped(&format!("Your answer to {question}"));
        let words = shell.expect_unclipped(Query::link(question));
        assert!(
            (field.left() - words.left() - XS).abs() <= px(1.),
            "the answer stands under the words of its question"
        );
        shell.expect_unclipped(&format!("Resolve: {question}"));
    }
    shell.expect_no_target("Answer Who sent Ira?", "an answer opens once");
    shell.click("Discard answer to Has Esen arrived?");
    shell.expect_unclipped("Resolve: Has Esen arrived?");
    shell.expect_focus("Answer Has Esen arrived?");
    // A result as high as a short list leaves it a row.
    let head = shell.expect_unclipped("Filter tasks and questions");
    let bar = shell.expect_unclipped("Window results");
    let mut rows = shell.texts();
    rows.retain(|(words, at)| {
        words.ends_with('?') && at.top() > head.bottom() && !bar.intersects(at)
    });
    assert!(!rows.is_empty());
    shell.resize(960., f32::from(head.bottom()) + 100.);
    let bar = shell.expect_unclipped("Window results");
    let row = rows.iter().any(|(words, _)| shell.shows_text(words));
    assert!(row, "{bar:?} takes the whole list of {rows:?}");
    shell.resize(960., 640.);
    shell.click("Undo discard of Has Esen arrived?");
    shell.expect_unclipped("Save answer to Has Esen arrived?");
    shell.show_note(esen);
    shell.expect_unclipped("Save answer to Has Esen arrived?");
    shell.expect_no_target("Save answer to Who sent Ira?", "Ira's answer is Ira's");
    shell.click("Search the world");
    shell.press("down");
    shell.wait(std::time::Duration::from_millis(150));
    shell.expect_words("Kept the draft open because it had unsaved changes.");
    shell.expect_unclipped("Save answer to Has Esen arrived?");
    shell.click_starting("Tasks and questions ·");
    shell.press("end");
    shell.wait(std::time::Duration::from_millis(150));
    assert_eq!(
        shell.read_app(|app| app.world_page.at.view),
        View::Questions
    );
    shell.expect_words("“Esen” has unsaved changes.");
    shell.click("Open note");
    shell.expect_world_note(esen, "the refusal leads back to the draft");
    shell.expect_unclipped("Save answer to Has Esen arrived?");
    let mut shell = shell.reopen(NAME);
    shell.show_page(Page::World);
    shell.open_note(esen);
    shell.click("Save answer to Has Esen arrived?");
    let esen_file = shell.campaign().path.join("Esen.md");
    assert!(read_note(&esen_file).contains("- [x] Has Esen arrived? At dusk"));
    let old = read_note(&path);
    let changed =
        |to: &str| old.replace("- [ ] Who sent Ira?", &format!("From the bridge.\n\n{to}"));
    shell.click_starting("Tasks and questions ·");
    shell.type_in("Filter tasks and questions", "Who sent");
    for question in [
        "- [ ] Where is Ira?",
        "- [ ] Who sent Ira?\n- [ ] Who sent Ira?",
    ] {
        std::fs::write(&path, changed(question)).unwrap();
        shell.click("Save answer to Who sent Ira?");
        expect_disk(
            &path,
            &changed(question),
            "Splat does not guess the question",
        );
    }
    std::fs::write(&path, changed("- [ ] Who sent Ira?")).unwrap();
    shell.click("Save answer to Who sent Ira?");
    let answered = changed("- [x] Who sent Ira? The ferryman");
    expect_disk(
        &path,
        &answered,
        "the question moved, and its answer goes there",
    );
    shell.reload_index(None);
    shell.type_text(" Ira");
    assert_eq!(
        shell.read_app(|app| app.world_page.at.question_search.clone()),
        "Who sent Ira"
    );
    shell.click_starting("Undo answer");
    expect_disk(&path, &changed("- [ ] Who sent Ira?"), "Undo answer");
    shell.reload_index(None);
    shell.settle();
    let field = "Your answer to Who sent Ira?";
    shell.expect_unclipped(field);
    shell.expect_unclipped("Save answer to Who sent Ira?");
    shell.capture("world-answers__03-undo__960x640");
    shell.click(field);
    shell.press("ctrl-a ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some(original));
    shell.press("ctrl-shift-z");
    shell.settle();
    expect_disk(&path, &answered, "Redo saves the same answer");
    shell.expect_no_target(field, "Redo closes the restored draft");
    shell.press("ctrl-z");
    shell.settle();
    expect_disk(&path, &changed("- [ ] Who sent Ira?"), "Undo after Redo");
    shell.replace_in(field, "The captain");
    shell.press("ctrl-s");
    expect_disk(
        &path,
        &changed("- [x] Who sent Ira? The captain"),
        "the DM can correct and save the restored draft",
    );
}

#[test]
fn identical_questions_can_be_corrected_from_recent_actions() {
    let mut shell = world_over("world-identical-answers", Seed::Campaign, small_size());
    let open = "## The docks\n- [ ] Who sent Ira?\n- [ ] Who sent Ira?\n";
    let id = shell.flat_note("Docks.md", "splat_type: location", open);
    let path = shell.campaign().path.join("Docks.md");
    let before = read_note(&path);
    let one = before.replacen("[ ] Who sent Ira?", "[x] Who sent Ira? The captain", 1);
    let both = one.replace("[ ] Who sent Ira?", "[x] Who sent Ira? The ferryman");
    shell.reload_index(Some(id));
    shell.click_starting("Tasks and questions ·");
    shell.type_in("Filter tasks and questions", "Who sent Ira");
    let first = "Who sent Ira? (1 of 2)";
    let second = "Who sent Ira? (2 of 2)";
    for label in [first, second] {
        shell.expect_unclipped(Query::link(label));
        shell.expect_unclipped(&format!("Resolve: {label}"));
        shell.expect_unclipped(&format!("Answer {label}"));
    }
    shell.click(&format!("Resolve: {first}"));
    shell.reload_index(None);
    shell.settle();
    shell.click("Resolve: Who sent Ira?");
    shell.reload_index(None);
    shell.settle();
    expect_disk(
        &path,
        &before.replace("[ ]", "[x]"),
        "both lines are ticked",
    );
    shell.click("Recent actions");
    let earlier = "Undo tick “Who sent Ira?” (1 of 2) in Docks";
    let later = "Undo tick “Who sent Ira?” (2 of 2) in Docks";
    shell.expect_unclipped(earlier);
    shell.expect_unclipped(later);
    shell.capture("world-identical-answers__00-ticks__960x640");
    shell.click(later);
    shell.reload_index(None);
    shell.settle();
    expect_disk(&path, &before.replacen("[ ]", "[x]", 1), "the second tick");
    shell.press("ctrl-z");
    shell.reload_index(None);
    shell.settle();
    expect_disk(&path, &before, "the first tick");

    let captain = "Undo discard of Who sent Ira? (1 of 2) · The captain";
    let ferryman = "Undo discard of Who sent Ira? (2 of 2) · The ferryman";
    for (label, answer) in [(first, "The captain"), (second, "The ferryman")] {
        shell.click(&format!("Answer {label}"));
        shell.insert_text(answer);
        shell.press("escape");
        shell.click(&format!("Discard answer to {label}"));
    }
    shell.click("Recent actions");
    shell.expect_unclipped(captain);
    shell.expect_unclipped(ferryman);
    shell.capture("world-identical-answers__00-discards__960x640");
    for (undo, label, answer) in [
        (captain, first, "The captain"),
        (ferryman, second, "The ferryman"),
    ] {
        shell.click(undo);
        shell.settle();
        shell.click(&format!("Your answer to {label}"));
        shell.press("ctrl-a ctrl-c");
        assert_eq!(shell.clipboard_text().as_deref(), Some(answer));
        shell.press("ctrl-a backspace escape");
    }
    expect_disk(&path, &before, "Undo discard does not submit an answer");

    shell.click(&format!("Answer {first}"));
    shell.insert_text("The captain");
    shell.press("enter");
    shell.reload_index(None);
    shell.settle();
    expect_disk(&path, &one, "the first question takes the first answer");
    shell.click("Answer Who sent Ira?");
    shell.insert_text("The ferryman");
    shell.press("enter");
    shell.reload_index(None);
    shell.settle();
    expect_disk(&path, &both, "both answers are saved");
    shell.click("Recent actions");
    let undo = |answer: &str| {
        probe::unique_name(|name| name.starts_with("Undo answer") && name.contains(answer))
            .unwrap_or_else(|| panic!("one Undo for {answer}"))
    };
    let earlier = undo("The captain");
    let later = undo("The ferryman");
    shell.expect_unclipped(&earlier);
    shell.expect_unclipped(&later);
    shell.capture("world-identical-answers__01-history__960x640");
    shell.click(&earlier);
    shell.expect_contains("Undo the later answer “The ferryman” first");
    expect_disk(&path, &both, "the earlier answer must wait");
    shell.capture("world-identical-answers__02-order__960x640");
    shell.click("Recent actions");
    shell.click(&later);
    shell.reload_index(None);
    shell.settle();
    expect_disk(&path, &one, "Undo the later answer");
    shell.press("ctrl-z");
    shell.reload_index(None);
    shell.settle();
    expect_disk(&path, &before, "the earlier answer can now be undone");
    shell.click(&format!("Your answer to {first}"));
    shell.press("ctrl-a");
    shell.insert_text("The harbour master");
    shell.press("enter");
    shell.reload_index(None);
    shell.settle();
    shell.expect_no_target(
        "Move answer to Who sent Ira?",
        "the second draft stays in place",
    );
    shell.click("Save answer to Who sent Ira?");
    expect_disk(
        &path,
        &both.replace("The captain", "The harbour master"),
        "both answers keep their place",
    );
}

#[test]
fn repeated_ticks_and_unfinished_answers_give_the_next_step() {
    let mut shell = world_over("world-repeat-tick", Seed::Campaign, small_size());
    let id = shell.flat_note("Docks.md", "splat_type: location", "- [ ] Who sent Ira?\n");
    let path = shell.campaign().path.join("Docks.md");
    let open = read_note(&path);
    let closed = open.replace("[ ]", "[x]");
    shell.reload_index(Some(id));
    shell.click_starting("Tasks and questions ·");
    shell.type_in("Filter tasks and questions", "Who sent Ira");
    shell.click("Answer Who sent Ira?");
    shell.insert_text("The captain");
    shell.press("escape");
    shell.click("Discard answer to Who sent Ira?");
    shell.click("Resolve: Who sent Ira?");
    shell.reload_index(None);
    shell.click_starting("Resolved ");
    shell.click("Reopen: Who sent Ira?");
    shell.reload_index(None);
    shell.click_starting("Open ");
    shell.click("Resolve: Who sent Ira?");
    shell.reload_index(None);
    shell.settle();
    expect_disk(&path, &closed, "the second tick");
    shell.click("Recent actions");
    let first = "Undo tick “Who sent Ira?” in Docks";
    let latest = "Undo tick “Who sent Ira?” in Docks (2nd time)";
    shell.expect_unclipped(latest);
    shell.expect_unclipped(first);
    shell.capture("world-repeat-tick__01-actions__960x640");
    shell.click(first);
    shell.expect_contains("Undo the latest tick of “Who sent Ira?” first.");
    assert!(!shell.has_text(|s| s.contains("These questions have the same words")));
    expect_disk(&path, &closed, "the first tick must wait");
    shell.click("Recent actions");
    shell.click("Undo discard of Who sent Ira?");
    shell.settle();
    let move_to = "Move answer to Who sent Ira?";
    shell.expect_no_target(move_to, "there is no free question in Docks");
    shell.expect_contains("This answer has no matching question.");
    shell.expect_unclipped("Copy my draft");
    shell.click("Save answer to Who sent Ira?");
    shell.expect_contains("Add or reopen a question in Docks");
    shell.capture("world-repeat-tick__02-closed__960x640");
    expect_disk(&path, &closed, "a draft on its own cannot write");
    shell.click("Recent actions");
    shell.click(latest);
    shell.reload_index(None);
    shell.settle();
    shell.expect_unclipped(move_to);
    shell.click(move_to);
    shell.press("enter");
    shell.click("Your answer to Who sent Ira?");
    shell.press("ctrl-a ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some("The captain"));
    expect_disk(&path, &open, "moving the answer keeps it as a draft");

    // Sync replaces the question with three that have the same words.
    let line = "- [ ] Who sent Ira?\n";
    let sections = open.replace(line, &format!("## East\n{line}{line}\n## West\n{line}"));
    std::fs::write(&path, &sections).unwrap();
    shell.reload_index(None);
    shell.settle();
    shell.click(move_to);
    shell.capture("world-repeat-tick__03-move__960x640");
    let west = "Who sent Ira? under “West”";
    for label in [
        "Who sent Ira? (1 of 2) under “East”",
        "Who sent Ira? (2 of 2) under “East”",
        west,
    ] {
        shell.expect_unclipped(Query::menu(label));
    }
    // Changing the first bullet removes the focused task. Its replacement
    // looks the same, but Enter must wait for the DM to choose again.
    let sections = sections.replacen("- [ ]", "* [ ]", 1);
    std::fs::write(&path, &sections).unwrap();
    shell.reload_index(None);
    shell.settle();
    shell.press("enter");
    shell.settle();
    shell.expect_unclipped(Query::menu("Who sent Ira? (1 of 2) under “East”"));
    shell.expect_unclipped(Query::menu("Who sent Ira? (2 of 2) under “East”"));
    shell.click(Query::menu(west));
    shell.settle();
    expect_disk(&path, &sections, "only Save writes the chosen answer");
    shell.click(&format!("Save answer to {west}"));
    let saved = sections.replace(
        "## West\n- [ ] Who sent Ira?",
        "## West\n- [x] Who sent Ira? The captain",
    );
    expect_disk(&path, &saved, "the two questions in East stay open");
}

#[test]
fn the_note_and_tasks_can_answer_west_by_name() {
    let mut shell = world_over("world-answer-west", Seed::Campaign, small_size());
    let body = "## East\n- [ ] Who sent Ira?\n\n## West\n- [ ] Who sent Ira?\n";
    let id = shell.flat_note("Docks.md", "splat_type: location", body);
    let path = shell.campaign().path.join("Docks.md");
    let open = read_note(&path);
    let west = open.replace(
        "## West\n- [ ] Who sent Ira?",
        "## West\n- [x] Who sent Ira? The captain",
    );
    shell.screen_reader();
    for list in ["note", "tasks"] {
        shell.open_note(id);
        if list == "note" {
            shell.click("Answer questions (2)");
        } else {
            shell.click_starting("Tasks and questions ·");
            shell.type_in("Filter tasks and questions", "Who sent Ira");
        }
        for section in ["East", "West"] {
            let label = format!("Who sent Ira? under “{section}”");
            shell.expect_unclipped(Query::link(&label));
            shell.accessible("Button", &format!("Answer {label}"));
            shell.accessible("CheckBox", &format!("Resolve: {label}"));
        }
        shell.capture_step(&format!("world-answer-west__{list}"));
        shell.click("Answer Who sent Ira? under “West”");
        shell.expect_focus("Your answer to Who sent Ira? under “West”");
        shell.insert_text("The captain");
        shell.press("enter");
        expect_disk(&path, &west, list);
        if list == "note" {
            outside::write(&path, &open).unwrap();
        }
    }
}

#[test]
fn repeated_ticks_under_one_heading_leave_the_other_heading_alone() {
    let mut shell = world_over("world-tick-headings", Seed::Campaign, small_size());
    let body = "## East\n- [ ] Who sent Ira?\n\n## West\n- [ ] Who sent Ira?\n";
    let id = shell.flat_note("Docks.md", "splat_type: location", body);
    let path = shell.campaign().path.join("Docks.md");
    let open = read_note(&path);
    let both = open.replace("[ ]", "[x]");
    let west = both.replacen("[x]", "[ ]", 1);
    shell.reload_index(Some(id));
    shell.click_starting("Tasks and questions ·");
    shell.type_in("Filter tasks and questions", "Who sent Ira");
    let tick_both = |shell: &mut Shell, labels: [&str; 2]| {
        let first = |shell: &mut Shell| {
            let [first, second] = labels.map(|label| {
                shell.expect_unclipped(Query::link(label));
                shell.expect_unclipped(&format!("Resolve: {label}"))
            });
            assert!(first.top() < second.top(), "source order");
            shell.click_at(first.center());
            shell.reload_index(None);
        };
        first(shell);
        shell.click_starting("Resolved ");
        shell.click("Reopen: Who sent Ira?");
        shell.reload_index(None);
        shell.click_starting("Open ");
        first(shell);
        shell.click("Resolve: Who sent Ira?");
        shell.reload_index(None);
        shell.settle();
    };
    tick_both(
        &mut shell,
        ["Who sent Ira? under “East”", "Who sent Ira? under “West”"],
    );
    expect_disk(&path, &both, "both sections are ticked");
    shell.click("Recent actions");
    let first = "Undo tick “Who sent Ira?” under “East” in Docks";
    let reopen = "Undo reopen “Who sent Ira?” under “East” in Docks";
    let latest = "Undo tick “Who sent Ira?” under “East” in Docks (2nd time)";
    let other = "Undo tick “Who sent Ira?” under “West” in Docks";
    shell.capture("world-tick-headings__01-actions__960x640");
    for action in [other, latest, reopen, first] {
        shell.expect_unclipped(action);
    }
    shell.click(first);
    shell.expect_contains("Undo the latest tick of “Who sent Ira?” under “East” first.");
    expect_disk(&path, &both, "an older tick under East waits");
    shell.capture("world-tick-headings__02-order__960x640");
    for (undo, expected) in [
        (latest, &west),
        (reopen, &both),
        (first, &west),
        (other, &open),
    ] {
        shell.click("Recent actions");
        shell.click(undo);
        shell.reload_index(None);
        shell.settle();
        expect_disk(&path, expected, undo);
    }

    // Under one heading different bullets share the visible words, but
    // the dash still has to be undone before the earlier dash.
    let mixed = open.replace("## West\n- [ ]", "* [ ]");
    std::fs::write(&path, &mixed).unwrap();
    shell.reload_index(None);
    shell.settle();
    tick_both(
        &mut shell,
        ["Who sent Ira? (1 of 2)", "Who sent Ira? (2 of 2)"],
    );
    let both = mixed.replace("[ ]", "[x]");
    expect_disk(&path, &both, "both bullets are ticked");
    shell.click("Recent actions");
    let required = "Undo tick “Who sent Ira?” in Docks (2nd time)";
    shell.expect_unclipped(required);
    shell.expect_unclipped("Undo tick “Who sent Ira?” in Docks (3rd time)");
    shell.click("Undo tick “Who sent Ira?” in Docks");
    shell.settle();
    shell.expect_contains(&format!("{required} first."));
    expect_disk(&path, &both, "the earlier dash must wait");
    shell.capture("world-tick-headings__03-bullets__960x640");
    shell.click("Recent actions");
    shell.click(required);
    shell.reload_index(None);
    shell.settle();
    shell.expect_contains("Undo the latest reopening of “Who sent Ira?” first.");
    let star = mixed.replace("* [ ]", "* [x]");
    expect_disk(&path, &star, "only the dash reopens");
    shell.click("Recent actions");
    shell.click("Undo reopen “Who sent Ira?” in Docks");
    shell.reload_index(None);
    shell.settle();
    expect_disk(&path, &both, "Undo of the reopening restores the dash");
    shell.press("ctrl-z");
    shell.reload_index(None);
    shell.settle();
    expect_disk(
        &path,
        &star,
        "the first dash is available and the star stays ticked",
    );
}

/// The message and its choices stay in view as the comparison opens.
pub(crate) fn compare_stopped_save(shell: &mut Shell) -> Bounds<Pixels> {
    shell.click("Compare changes");
    let message = shell.text_bounds(|words| words.starts_with("Iselle changed on disk."));
    let message = message.expect("the message is in view");
    let choice = shell.expect_unclipped("Hide comparison");
    assert!(message.top() < choice.top(), "{message:?} {choice:?}");
    choice
}

pub(crate) fn whole_line_that_differs(shell: &mut Shell) -> Bounds<Pixels> {
    let theirs = shell.text_bounds(|words| words == "Theirs.");
    let theirs = theirs.expect("the line that differs is in view");
    assert_eq!(theirs.size.height, Type::Prose.line_px(), "{theirs:?}");
    theirs
}

/// Another program changes the file while the DM writes in a long note.
#[test]
fn a_stopped_save_is_in_view_at_each_line() {
    let name = "world-stopped-save";
    let stopped = "Iselle changed on disk. Your draft is safe until you choose.";
    let rooms = harness::layouts(name, Seed::Campaign, |shell| {
        let prose = "The ferry runs at night, and no one says who pays the ringers.\n\n".repeat(90);
        let id = shell.flat_note("NPCs/Iselle.md", "splat_type: npc", &prose);
        shell.show_page(Page::World);
        shell.open_note(id);
        shell.click("Text");
        shell.press("ctrl-end");
        shell.type_text("Mine.");
        let path = shell.campaign().path.join("NPCs/Iselle.md");
        std::fs::write(&path, read_note(&path) + "Theirs.\n").unwrap();
        shell.press("ctrl-s");
        let campaign = shell.campaign().id;
        let writes_above = |shell: &mut Shell| {
            shell.settle();
            shell.expect_unclipped("Overwrite with my draft");
            let message = shell.text_bounds(|words| words == stopped);
            let message = message.expect("the message is in view").top();
            let caret = shell.update(|root, _, cx| {
                let jump = &mut root.pages.world.jump;
                jump.editor(campaign, id).caret_bounds(cx)
            });
            let caret = caret.expect("the caret is drawn");
            assert!(
                px(0.) < caret.top() && caret.bottom() <= message,
                "{caret:?} {message}"
            );
            message
        };
        writes_above(shell);
        shell.press("ctrl-home");
        let room = writes_above(shell);
        let above = shell.world_offset(id);
        assert_eq!(above, px(0.), "the first line brings the title");
        shell.capture_layout(&format!("{name}__01-stopped"));
        compare_stopped_save(shell);
        writes_above(shell);
        assert!(!shell.has_target("Pane results"), "the messages scroll too");
        let choices = shell.expect_unclipped("Overwrite with my draft").bottom();
        let head = shell.text_bounds(|words| words == "1 line differs");
        let head = head.expect("the comparison has its head").top();
        let gap = head - choices;
        assert!(
            px(0.) < gap && gap < Type::Prose.line_px(),
            "{gap} is empty"
        );
        whole_line_that_differs(shell);
        shell.capture_layout(&format!("{name}__02-compared"));
        // The Lookup panel has the same draft, beside another page.
        shell.show_page(Page::Party);
        crate::gui::pages::lookup::tests::read(shell, "Iselle");
        let choice = compare_stopped_save(shell);
        assert!(choice.bottom() < whole_line_that_differs(shell).top());
        shell.capture_layout(&format!("{name}__03-lookup"));
        room
    });
    // A higher window shows more of the text above the message.
    assert!(rooms.minimum < rooms.narrow && rooms.desktop < rooms.tall);
}

#[test]
fn a_thread_draft_belongs_to_its_note() {
    use crate::gui::pages::sessions::tests::{new_session_on_page, session_file};
    use crate::gui::theme::{HAIRLINE_WIDTH, MIN_TARGET, S};
    const NAME: &str = "world-threads";
    const FOG: &str = "Thread · Ira · Session 1: Fog · World";
    const COPY_FOG: &str = "Copy my draft of thread on Ira in Session 1: Fog";
    const COPY_NORTH: &str = "Copy my draft of thread on Ira in Session 1: Fog (North/Fog.md)";
    const DAY: &str = "Thread · Ira · Session 2: Daybreak · World";
    let thread = "[[Ira]] owes a chart.";
    let later = "[[Ira]] sails at dawn.";
    let mut shell = Shell::with_size(NAME, Seed::Campaign, default_size());
    let ira = shell.flat_note("Ira.md", "splat_type: npc", "");
    let esen = shell.flat_note("Esen.md", "splat_type: npc", "");
    let show = |shell: &mut Shell, id| {
        shell.show_page(Page::World);
        shell.open_note(id);
    };
    let play = |shell: &mut Shell, name: &str| {
        new_session_on_page(shell, name);
        let session = shell.selected_session().unwrap();
        assert!(shell.update_app(|app| app.sessions.play_shown(session, &app.timeline).is_ok()));
        (session, session_file(shell))
    };
    let views = harness::layouts("world-thread-opener", Seed::Campaign, |shell| {
        let id = shell.flat_note("Ira.md", "splat_type: npc", "");
        let (fog, first) = play(shell, "Fog");
        show(shell, id);
        shell.scroll_into_view("Add thread…");
        shell.click("Add thread…");
        shell.press("escape");
        shell.expect_focus("Add thread…");
        shell.capture_layout("world-thread-opener");
        shell.click("Add thread…");
        shell.replace_in("Thread", thread);
        let copy = first.with_file_name("Fog copy.md");
        outside::create(&copy, read_note(&first)).unwrap();
        shell.refresh_sessions();
        shell.open_draft(FOG);
        shell.expect_focus(COPY_FOG);
        shell.expect_unclipped(COPY_FOG);
        shell.expect_unclipped("Discard thread on Ira in Session 1: Fog");
        shell.expect_unclipped(&format!("id:world-thread-discard-{fog}"));
        shell.capture_layout("world-thread-session-copies");
        shell.expect_contains("On the Session page, choose which file keeps the session history.");
        assert!(!shell.shows_text("Play Session 1: Fog to edit this thread."));
        shell.press("enter");
        assert_eq!(shell.clipboard_text().as_deref(), Some(thread));
        shell.clip("other".to_owned());
        std::fs::remove_file(copy).unwrap();
        shell.refresh_sessions();
        shell.expect_unclipped("Thread");
        assert!(shell.update_app(|app| app.sessions.gv_end_play()));
        let (day, second) = play(shell, "Daybreak");
        show(shell, id);
        shell.scroll_into_view("Add thread…");
        shell.click("Add thread…");
        shell.replace_in("Thread", later);
        shell.update_and_notify(|root| root.checkpoint());
        shell.click("id:rail-saved-drafts-trigger");
        shell.expect_unclipped(Query::menu(FOG));
        shell.expect_unclipped(Query::menu(DAY));
        shell.capture_layout("world-thread-sessions");
        shell.press("escape");
        shell.open_draft(FOG);
        shell.expect_focus(COPY_FOG);
        shell.expect_unclipped(COPY_FOG);
        shell.expect_contains("Play Session 1: Fog to edit this thread.");
        shell.capture_layout("world-thread-earlier");
        shell.press("enter");
        assert_eq!(shell.clipboard_text().as_deref(), Some(thread));
        shell.open_draft(DAY);
        shell.expect_focus("Thread");
        shell.expect_unclipped("Thread");
        shell.press("ctrl-a ctrl-c");
        assert_eq!(shell.clipboard_text().as_deref(), Some(later));
        assert_eq!(shell.update_app(|app| app.sessions.gv_played()), Some(day));
        // After a sync both sessions have the same number, title and file name. The menu
        // does not show their dates. Distinguish them by folder, even after play ends.
        shell.update_app(|app| {
            assert!(app.sessions.gv_end_play());
            app.sessions.select(None);
        });
        for (owner, path, folder, date) in [
            (fog, first, "North", "2026-01-01"),
            (day, second, "South", "2026-01-02"),
        ] {
            let text = format!(
                "---\nsession_id: {owner}\nsession_number: 1\nsession_title: Fog\n\
                 session_date: {date}\n---\n\n## Open threads\n"
            );
            outside::create(path.with_file_name(folder).join("Fog.md"), text).unwrap();
            std::fs::remove_file(path).unwrap();
        }
        shell.refresh_sessions();
        shell.reload_index(Some(id));
        let north = "Thread · Ira · Session 1: Fog (North/Fog.md) · World";
        let south = "Thread · Ira · Session 1: Fog (South/Fog.md) · World";
        shell.click("id:rail-saved-drafts-trigger");
        shell.settle();
        shell.expect_unclipped(Query::menu(north));
        shell.expect_unclipped(Query::menu(south));
        shell.capture_layout("world-thread-twins");
        shell.press("escape");
        // Alternate the words so a missed copy cannot pass with the previous clipboard.
        for (draft, session, folder, words) in
            [(north, fog, "North", thread), (south, day, "South", later)]
        {
            shell.open_draft(draft);
            shell.expect_focus(&format!("id:world-thread-copy-{session}"));
            let name = format!("thread on Ira in Session 1: Fog ({folder}/Fog.md)");
            shell.expect_focus(&format!("Copy my draft of {name}"));
            shell.expect_unclipped(&format!("Discard {name}"));
            shell.press("enter");
            assert_eq!(shell.clipboard_text().as_deref(), Some(words));
            assert_eq!(shell.update_app(|app| app.sessions.gv_played()), None);
        }
        let south_discard = "Discard thread on Ira in Session 1: Fog (South/Fog.md)";
        shell.click(south_discard);
        shell.expect_no_target(south_discard, "only the southern thread was discarded");
        shell.expect_unclipped(COPY_NORTH);
        shell.click("Undo discard of thread on Ira in Session 1: Fog (South/Fog.md)");
        shell.expect_focus("Copy my draft of thread on Ira in Session 1: Fog (South/Fog.md)");
        shell.clip("other".to_owned());
        shell.press("enter");
        assert_eq!(shell.clipboard_text().as_deref(), Some(later));
        shell.update_app(|app| app.sessions.open(day));
        shell.play_shown(day);
        shell.open_draft(north);
        shell.expect_focus(COPY_NORTH);
        // The probe measures inside a button’s frame.
        let copy = shell.expect_unclipped(COPY_NORTH).dilate(HAIRLINE_WIDTH);
        shell.expect_unclipped("Thread");
        shell.expect_contains(&format!(
            "Unfinished thread for Session 1: Fog (North/Fog.md): {thread}"
        ));
        shell.expect_contains("Play Session 1: Fog (North/Fog.md) to edit this thread.");
        shell.expect_unclipped(Query::link("Session 1: Fog (South/Fog.md) · Open threads"));
        shell.capture_layout("world-thread-twins-earlier");
        let discard_id = format!("id:world-thread-discard-{fog}");
        let discard = shell.expect_unclipped(&discard_id);
        for action in [copy, discard] {
            assert!(action.size.width >= MIN_TARGET && action.size.height >= MIN_TARGET);
        }
        let edge = shell
            .text_bounds(|line| line.starts_with("Unfinished thread for Session 1: Fog (North/"))
            .expect("the earlier thread")
            .left();
        assert_eq!(copy.left(), edge);
        // The open thread has a second Discard. Read the words inside the earlier one.
        let (_, ink) = shell
            .drawn_words()
            .into_iter()
            .find(|(label, at)| label == "Discard" && discard.contains(&at.center()))
            .expect("Discard on the earlier thread");
        shell.click(&discard_id);
        let undo = "Undo discard of thread on Ira in Session 1: Fog (North/Fog.md)";
        shell.expect_unclipped(undo);
        shell.capture_layout("world-thread-twins-undo");
        shell.click(undo);
        shell.expect_focus(COPY_NORTH);
        shell.press("enter");
        assert_eq!(shell.clipboard_text().as_deref(), Some(thread));
        shell.open_draft(south);
        shell.expect_focus("Thread");
        shell.click("Discard thread on Ira in Session 1: Fog (South/Fog.md)");
        shell.click("Undo discard of thread on Ira in Session 1: Fog (South/Fog.md)");
        shell.expect_focus("Thread");
        shell.press("ctrl-a ctrl-c");
        assert_eq!(shell.clipboard_text().as_deref(), Some(later));
        assert_eq!(shell.update_app(|app| app.sessions.gv_played()), Some(day));
        let side = shell.read(|root| root.pages.world.separate_connections);
        (side, copy, discard, ink.left())
    });
    let side = views.map(|view| view.0);
    assert!(!side.minimum && !side.narrow);
    assert!(side.desktop && side.tall && side.full_4k);
    let wrapped = views.map(|&(_, copy, discard, ink)| {
        let wraps = discard.top() >= copy.bottom();
        if wraps {
            assert_eq!(
                ink,
                copy.left(),
                "wrapped Discard starts at the message text"
            );
        } else {
            assert_eq!(discard.top(), copy.top());
            assert_eq!(discard.left() - copy.right(), S);
            assert_eq!(ink - discard.left(), S);
        }
        wraps
    });
    assert!(wrapped.compact && !wrapped.desktop && !wrapped.full_4k);
    let (fog, first) = play(&mut shell, "Fog");
    let first_words = read_note(&first);
    show(&mut shell, ira);
    shell.click("Add thread…");
    shell.press("tab escape");
    shell.expect_no_target("Thread", "Escape closes an untouched thread");
    shell.expect_focus("Add thread…");
    shell.click("Add thread…");
    shell.click("Search the world");
    shell.press("up");
    shell.wait(std::time::Duration::from_millis(150));
    shell.expect_world_note(esen, "an automatic link alone lets the reader follow");
    shell.click_starting("Ira · ");
    shell.replace_in("Thread", thread);
    shell.press("escape");
    shell.expect_bounds("Thread", "Escape keeps the words");
    shell.click("Search the world");
    shell.press("up");
    shell.wait(std::time::Duration::from_millis(150));
    shell.expect_world_note(ira, "the thread has words now");
    shell.expect_words("Kept the draft open because it had unsaved changes.");
    shell.click("Discard thread on Ira in Session 1: Fog");
    shell.click("Undo discard of thread on Ira in Session 1: Fog");
    show(&mut shell, esen);
    shell.expect_no_target("Thread", "Ira's thread is Ira's");
    let mut shell = shell.reopen(NAME);
    show(&mut shell, ira);
    assert!(shell.update_app(|app| app.sessions.gv_played().is_none()));
    shell.expect_no_target("Thread", "no session is open to take the thread");
    shell.click(COPY_FOG);
    assert_eq!(shell.clipboard_text().as_deref(), Some(thread));
    let (day, second) = play(&mut shell, "Daybreak");
    show(&mut shell, ira);
    shell.expect_contains("Unfinished thread for Session 1");
    shell.click("Add thread…");
    shell.replace_in("Thread", "The ring is missing.");
    shell.click("Save thread");
    let refused = "Include a link to this note in the thread.";
    shell.expect_words(refused);
    show(&mut shell, esen);
    show(&mut shell, ira);
    assert!(!shell.shows_text(refused), "a refusal ends with its visit");
    shell.replace_in("Thread", later);
    let mut shell = shell.reopen(NAME);
    shell.click_through(&["DM screen", "Resume session"]);
    shell.reload_index(None);
    shell.open_draft(DAY);
    shell.expect_focus("Thread");
    let restore = "Undo discard of thread on Ira in Session 2: Daybreak";
    shell.click("Discard thread on Ira in Session 2: Daybreak");
    shell.click("Add thread…");
    shell.press("escape");
    shell.expect_unclipped(restore);
    shell.click_through(&["Add thread…", "Cancel thread on Ira in Session 2: Daybreak"]);
    shell.expect_unclipped(restore);
    shell.click_through(&["Add thread…", restore]);
    shell.expect_focus("Thread");
    shell.press("ctrl-a ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some(later));
    shell.open_draft(FOG);
    shell.expect_focus(COPY_FOG);
    shell.press("enter");
    assert_eq!(shell.clipboard_text().as_deref(), Some(thread));
    assert_eq!(shell.update_app(|app| app.sessions.gv_played()), Some(day));
    shell.click(&format!("id:world-thread-discard-{fog}"));
    shell.click("Undo discard of thread on Ira in Session 1: Fog");
    shell.expect_focus(COPY_FOG);
    shell.press("enter");
    assert_eq!(shell.clipboard_text().as_deref(), Some(thread));
    shell.open_draft(DAY);
    shell.expect_focus("Thread");
    shell.click("Save thread");
    let written = read_note(&second);
    assert!(written.contains(later) && !written.contains(thread));
    expect_disk(&first, &first_words, "the other session stays as it was");
    shell.update_app(|app| {
        assert!(app.sessions.gv_end_play());
        app.sessions.open(fog);
        assert!(app.sessions.play_shown(fog, &app.timeline).is_ok());
    });
    show(&mut shell, ira);
    shell.click("Save thread");
    shell.expect_no_target("Thread", "the thread is written");
    assert!(read_note(&first).contains(thread));

    // Leave the suggested link alone for Ira. Type exactly the suggested words for Esen.
    shell.click("Add thread…");
    show(&mut shell, esen);
    shell.click("Add thread…");
    shell.press("ctrl-a ctrl-c");
    let link = shell.clipboard_text().unwrap();
    assert!(link.contains("[[Esen]]"));
    shell.replace_in("Thread", "Take the map");
    shell.replace_in("Thread", &link);
    let mut shell = shell.reopen(NAME);
    show(&mut shell, ira);
    shell.expect_no_target(COPY_FOG, "an untouched link does not come back");
    show(&mut shell, esen);
    shell.clip("other".to_owned());
    shell.click("Copy my draft of thread on Esen in Session 1: Fog");
    assert_eq!(shell.clipboard_text().as_deref(), Some(link.as_str()));
    shell.click_through(&["DM screen", "Resume session"]);
    shell.open_draft("Thread · Esen · Session 1: Fog · World");
    shell.press("escape");
    shell.expect_unclipped("Discard thread on Esen in Session 1: Fog");
    shell.click("Discard thread on Esen in Session 1: Fog");
    shell.click("Undo discard of thread on Esen in Session 1: Fog");
    shell.clip("other".to_owned());
    shell.press("ctrl-a ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some(link.as_str()));

    // A real edit replaces the discard.
    let discard = "Discard thread on Esen in Session 1: Fog";
    let undo = "Undo discard of thread on Esen in Session 1: Fog";
    let reopen = |shell: &mut Shell| {
        shell.click_through(&[discard, "Add thread…"]);
        shell.expect_unclipped(undo);
        shell.read(|root| {
            let acts = &root.pages.world.threads.acts;
            acts.newest_first()
                .find(|act| act.undo.as_deref() == Some(undo))
                .expect("the discarded words still have an Undo")
                .id
        })
    };
    let edited = reopen(&mut shell);
    shell.replace_in("Thread", "[[Esen]] sails with [[Ira]].");
    shell.expect_no_target(undo, "Esen has a new draft");
    assert!(shell.read(|root| root.pages.world.threads.acts.applied(edited).is_none()));
    shell.click("Save thread");
    shell.settle();
    show(&mut shell, ira);
    for task in ["Ira owes a chart.", "Esen sails with Ira."] {
        shell.click(&format!("Complete {task}"));
        shell.settle();
    }
    shell.click("Recent actions");
    for task in ["Ira owes a chart.", "Esen sails with Ira."] {
        shell.expect_unclipped(&format!("Undo tick thread “{task}” in Session 1: Fog"));
    }
    shell.press("escape");
    show(&mut shell, esen);
    shell.click("Add thread…");
    shell.replace_in("Thread", "[[Esen]] stays ashore.");
    let submitted = reopen(&mut shell);
    shell.click("Save thread");
    shell.settle();
    shell.expect_bounds("Complete Esen", "the suggested link was saved");
    shell.expect_no_target(undo, "saving also replaces the discard");
    assert!(shell.read(|root| root.pages.world.threads.acts.applied(submitted).is_none()));
}

#[test]
fn world_continuity() {
    const NAME: &str = "world-continuity";
    use crate::gui::pages::sessions::tests::{fixture_session, session_file};
    use splat::content::creature_filter::{Facet, Filter};
    let mut shell = Shell::with_size(NAME, Seed::Campaign, default_size());
    let town = shell.flat_note(
        "Places/Bellhaven.md",
        "splat_type: location",
        "A port below the cliffs.\n",
    );
    let hall = shell.flat_note(
        "Places/Beacon Hall.md",
        "splat_type: location\nsplat_in: '[[Bellhaven]]'",
        "The pilots meet here.\n\n- [ ] Who owns the light?\n",
    );
    let keeper = shell.flat_note("Pilots/Ira.md", "splat_type: pilot\naliases: [Nightjar]\nsplat_home: '[[Beacon Hall]]'\nsplat_in: '[[Bellhaven]]'\nsplat_part_of: ['[[Beacon Hall]]']",
            "Keeps watch on the southern channel.\n",
        );
    let pilot = shell.flat_note(
        "Pilots/Esen.md",
        "splat_type: npc\nsplat_in: '[[Beacon Hall]]'",
        "An apprentice with an old chart.\n",
    );
    shell.click("Session");
    for title in ["Arrival", "Fog", "The promise"] {
        fixture_session(&mut shell, title);
    }
    let third = session_file(&mut shell);
    let task = "[[Ira]] promised [[Esen]] a chart.";
    shell.update_app(|app| {
            assert_eq!(app.sessions.gv_selected_note().unwrap().number, 3);
            app.sessions.gv_note_set(&format!("# The promise\n\n## What happened\n\n[[Ira]] met [[Esen]].\n\n## Next time\n\n- [ ] {task}\n"));
            app.sessions.flush();
        });
    let original = std::fs::read(&third).unwrap();
    fixture_session(&mut shell, "The chart");
    let fourth = session_file(&mut shell);
    shell.click("Carry over");
    let carried = read_note(&fourth);
    let session = shell.selected_session().unwrap();
    assert!(shell.update_app(|app| app.sessions.play_shown(session, &app.timeline).is_ok()));
    assert!(
        carried.contains(&format!("- [ ] {task}")),
        "the promise travelled"
    );
    shell.show_page(Page::World);
    shell.reload_index(Some(hall));
    shell.show_note(hall);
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
    });
    shell.click("id:nav-back");
    assert_eq!(shell.page(), Page::Sessions, "Back crosses pages");
    shell.click("id:nav-forward");
    assert_eq!(shell.page(), Page::World);
    assert_eq!(shell.selected_world_note(), Some(hall));
    shell.click_starting("Esen · ");
    assert_eq!(shell.selected_world_note(), Some(pilot));
    shell.click_starting("Bellhaven · ");
    assert_eq!(shell.selected_world_note(), Some(town));
    shell.show_note(town);
    shell.update_and_notify(|root| {
        let mut places = Filter::default();
        places.toggle(Facet::WorldType, "Location");
        root.app.world_page.set_filter(places);
        root.app.world_page.at.search = "Bellhaven".into();
    });
    assert!(
        !row_shown(&mut shell, "Ira"),
        "the search leaves the keeper out"
    );
    shell.right_click(&format!("id:world-note-{}", town.as_u128() as u64));
    shell.click("Show only this place");
    assert!(row_shown(&mut shell, "Ira") && !row_shown(&mut shell, "Esen"));
    shell.expect_no_target("Clear world search", "a place shows all its notes");
    shell.capture("world-within__direct__1200x800");
    shell.show_note(pilot);
    shell.expect_bounds(
        "Show open note in list",
        "the apprentice is in a nested place",
    );
    shell.click("Show open note in list");
    assert!(row_shown(&mut shell, "Esen"));
    shell.click("id:nav-back");
    assert_eq!(shell.selected_world_note(), Some(pilot));
    assert!(
        !row_shown(&mut shell, "Esen"),
        "Back restores the one place"
    );
    shell.click("Include nested places");
    assert!(row_shown(&mut shell, "Esen"));
    shell.capture("world-within__nested__1200x800");
    shell.click("Show all places");
    shell.show_note(hall);
    for (words, why) in [
        ("nightjar", "Alias · Nightjar"),
        ("pilots/", "File · Pilots/Ira.md"),
    ] {
        shell.replace_in("Search the world", words);
        shell.settle();
        assert!(
            probe::names().iter().any(|name| name.contains(why)),
            "{why}"
        );
    }
    shell.click("Clear world search");
    for key in ["enter", "ctrl-s"] {
        shell.click_through(&["New ▾", "NPC…"]);
        shell.expect_words("Will create a file in Pilots/");
        assert!(
            !shell.has_text(|text| text == "Type a name first."),
            "no fault before {key}"
        );
        shell.press(key);
        shell.expect_words("Type a name first.");
    }
    shell.type_text("Esen");
    shell.expect_contains("Esen.md already exists");
    shell.expect_unclipped("Open existing note");
    shell.press("enter");
    let taken = shell
        .visible_words()
        .filter(|words| words.contains("Esen.md already exists"));
    assert_eq!(taken.count(), 1, "one fault, one line");
    shell.press("escape");
    shell.expect_bounds("Unsaved note Esen", "Escape keeps the form");
    shell.click_starting("Ira · ");
    assert!(shell.read_app(|app| app.world_page.row_selected(keeper)));
    let mut shell = shell.reopen(NAME);
    shell.update_app(|app| app.sessions.open(session));
    assert!(shell.update_app(|app| app.sessions.play_shown(session, &app.timeline).is_ok()));
    shell.show_page(Page::World);
    shell.show_note(hall);
    let kept = |shell: &mut Shell, why: &str| {
        shell.read_app(|app| {
            assert_eq!(new_fields(app), ("Esen", ""), "{why}");
            assert_eq!(proposed_place(app), Some("Beacon Hall"), "{why}");
        });
    };
    shell.click_starting("Unsaved note");
    kept(&mut shell, "after a restart");
    shell.show_note(hall);
    shell.click_through(&["New ▾", "Location…"]);
    kept(&mut shell, "New opens the form that waits");
    shell.expect_words("Create or discard this note to start another.");
    shell.click("Discard");
    shell.click("Undo discard of Esen");
    kept(&mut shell, "Undo");
    shell.click("Discard");
    shell.show_note(pilot);
    let complete = "Complete Ira promised Esen a chart.";
    shell.expect_bounds(complete, "the carried task on the recipient");
    shell.update_app(|app| {
        assert_eq!(app.sessions.gv_selected_note().unwrap().number, 4);
        let (_, body) = crate::sessions::split_note(&carried).unwrap();
        app.sessions
            .gv_note_set(&format!("{body}\nA gull stole the key.\n"));
    });
    expect_disk(
        &fourth,
        &carried,
        "the fourth session still has unsaved text",
    );
    let path = crate::world::indexed_path(&shell.campaign().path, &fourth);
    let mut previous = shell.read_app(|app| app.lookup.index().unwrap());
    let mut followed = |shell: &mut Shell, expected: &str| {
        shell.settle();
        let next = shell.read_app(|app| app.lookup.index().unwrap());
        let at = next.at_path(&path).unwrap();
        let body = &next.items[at].entry.body;
        assert_ne!(body, &previous.items[at].entry.body);
        assert!(body.contains(expected), "{expected} in {body}");
        assert_eq!(
            next.changed_since(previous.generation()),
            Some([].as_slice()),
            "a thread changes only its session"
        );
        previous = next;
    };
    shell.click(complete);
    followed(&mut shell, "- [x]");
    shell.expect_contains("Completed “Ira promised Esen a chart.” in Session 4: The chart.");
    let saved = read_note(&fourth);
    assert!(
        saved.contains("A gull stole the key.") && saved.contains(&format!("- [x] {task}")),
        "completion keeps the live draft: {saved}"
    );
    shell.click("Undo tick thread “Ira promised Esen a chart.” in Session 4: The chart");
    followed(&mut shell, "- [ ]");
    assert_eq!(
        read_note(&fourth),
        saved.replace("- [x]", "- [ ]"),
        "Undo keeps unrelated typing"
    );
    shell.click(complete);
    followed(&mut shell, "- [x]");
    shell.show_note(keeper);
    shell.click("Add thread…");
    shell.update_and_notify(|root| root.checkpoint());
    let campaign = shell.campaign().id;
    assert!(
        shell.read(|root| root.pages.world.thread_drafts(campaign).next().is_none()),
        "the suggested link must not appear in the draft menu"
    );
    assert!(
        shell.read(|root| root.pages.world.thread_uses(campaign).next().is_none()),
        "a suggestion cannot block a rename"
    );
    shell.replace_in("Thread", "[[Ira]] will take [[Esen]] to the beacon.");
    shell.press("ctrl-s");
    followed(&mut shell, "will take");
    shell.expect_contains("Added “Ira will take Esen to the beacon.” in Session 4: The chart.");
    let added = "Complete Ira will take Esen to the beacon.";
    shell.show_note(pilot);
    shell.expect_bounds(added, "a new thread appears on both entries");
    shell.show_note(keeper);
    shell.click("Undo add thread “Ira will take Esen to the beacon.” in Session 4: The chart");
    followed(&mut shell, "- [x]");
    shell.expect_no_target(added, "the addition was undone");
    assert_eq!(read_note(&fourth), saved);
    shell.show_note(pilot);
    shell.replace_in("Search the world", "es");
    shell.show_note(hall);
    shell.show_note(pilot);
    shell.replace_in("Search the world", "esen");
    assert!(shell.read_app(|app| app.world_page.at.search == "esen"));
    shell.click("Timeline");
    shell.right_click("id:nav-back");
    shell.press("down down enter");
    assert_eq!(shell.page(), Page::World);
    assert_eq!(shell.selected_world_note(), Some(pilot));
    assert_eq!(
        shell.read_app(|app| app.world_page.at.search.to_owned()),
        "es",
        "the older World visit restores its own search"
    );
    shell.click("Clear world search");
    shell.show_note(pilot);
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
    assert_eq!(read_note(&fourth), outside);
    shell.expect_bounds("Thread", "the refused words stay editable");
    assert_eq!(std::fs::read(&third).unwrap(), original);
}

#[test]
fn storylines_keep_private_reminders_after_the_party_moves_on() {
    let mut shell = Shell::with_size("storylines", Seed::Campaign, default_size());
    let place = shell.flat_note("Places/Court.md", "splat_type: location", "A busy court.\n");
    for path in ["East/Twin.md", "West/Twin.md"] {
        shell.flat_note(path, "splat_type: location", "");
    }
    let file = "Storylines/The seal.md";
    let story = shell.flat_note(file, "splat_type: storyline\nsplat_status: pursuing",
            "The party has a writ.\n\n## Party plan\n\nFind the clerk at [[Court]].\n\n## Reminders\n\n- [[Court]]: A clerk might warn the judge.\n- [[North Gate]]: Wait here.\n- [[Twin]]: Send a letter.\n\n## Log\n",
        );
    let path = shell.campaign().path.join(file);
    shell.show_page(Page::World);
    shell.reload_index(Some(story));
    group_by(&mut shell, "Stories");
    shell.settle();
    shell.expect_world_note(story, "the journal opens its first story");
    shell.expect_unclipped("The seal · Court");
    shell.click("Canvases");
    let back = shell.expect_unclipped("id:nav-back").center();
    shell.hint_at(back, "Back to Notes (Alt+Left)");
    let tab = |shell: &mut Shell| shell.read_app(|app| app.world_page.place().tab());
    for (key, expected) in [
        ("alt-left", "Notes"),
        ("alt-right", "Canvases"),
        ("alt-left", "Notes"),
    ] {
        shell.press(key);
        assert_eq!(shell.page(), Page::World, "{key} stays in World");
        assert_eq!(tab(&mut shell), expected, "{key} goes one tab");
    }
    shell.expect_world_note(story, "the tab comes back with its story");
    shell.expect_unclipped("Journal");
    // The list groups the stories by stage. Its search still finds each note.
    for list in ["Journal", "Reminders"] {
        shell.click(list);
        shell.replace_in("Search the world", "twin");
        assert!(row_shown(&mut shell, "Twin"), "{list} finds a place");
        shell.replace_in("Search the world", "court");
        let [court, seal] = ["Court", "The seal"].map(|name| {
            assert!(row_shown(&mut shell, name), "{list} finds {name}");
            let id = note_id(&mut shell, name);
            let row = format!("id:world-note-{}", id.as_u128() as u64);
            shell.expect_unclipped(&row).top()
        });
        let others = shell.expect_unclipped("Other notes 1").top();
        let (own, other) = match list {
            "Journal" => (seal, court),
            _ => (court, seal),
        };
        assert!(own < others && others < other, "the notes of {list} first");
        shell.capture(&format!(
            "world-story-search__{}__1200x800",
            list.to_lowercase()
        ));
        shell.click("Clear world search");
    }
    shell.click("Journal");
    shell.show_note(story);
    let linked = shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        let item = &index.items[index.position(story).unwrap()];
        let facts = crate::world::related::related_facts(item, &index);
        let names = facts.linked.into_iter().map(|page| page.name);
        names.collect::<Vec<_>>()
    });
    assert_eq!(linked, ["Court"], "a note with two links is listed once");
    shell.click("Log outcome…");
    for (cue, warning) in [
        ("North Gate · Wait here.", "No note matches [[North Gate]]"),
        ("Twin · Send a letter.", "Several notes match [[Twin]]"),
    ] {
        shell.expect_unclipped(cue);
        assert!(shell.has_text(|text| text.contains(warning)), "{warning}");
    }
    shell.press("escape");
    shell.click("Change Party status");
    shell.click("Set aside");
    shell.wait_until("status changed", |root| {
        root.app.lookup.index().is_some_and(|i| {
            crate::world::status(&i.items[i.position(story).unwrap()].entry) == "set aside"
        })
    });
    let before = read_note(&path);
    let previous = shell.selected_world_note();
    shell.click("Reminders");
    shell.settle();
    assert_eq!(
        shell.selected_world_note(),
        previous,
        "Switching lists keeps the open note"
    );
    shell.click(&format!("id:world-note-{}", place.as_u128() as u64));
    shell.expect_world_note(place, "setting aside does not suppress the cue");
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
                .flat_map(|page| page.2.iter().map(|line| line.0.as_str()))
                .collect();
            assert_eq!(
                lines,
                ["Find the clerk at Court."],
                "only the prompt is omitted"
            );
        });
    };
    check_connections(&mut shell);
    let outcome = "Log outcome for The seal · Court · A clerk might warn the judge.";
    shell.click(outcome);
    shell.insert_text("The judge left.");
    shell.press("escape");
    shell.expect_unclipped("Discard Log line");
    shell.click("Discard Log line");
    let undo = "Undo discard of Log line";
    shell.expect_unclipped(undo);
    shell.click(undo);
    shell.click("Log line for The seal");
    shell.press("enter");
    let after = read_note(&path);
    assert!(
        after.contains("The judge left. · [[Court]]") && !after.contains("might warn"),
        "recorded outcome replaces the cue: {after}"
    );
    let cue_there = |shell: &mut Shell, there: bool| {
        shell.wait_until("the reminder of the place follows", |root| {
            let index = root.app.lookup.index();
            index.is_some_and(|i| {
                let mut cues = i.stories.at(i.position(place).unwrap());
                cues.next().is_some() == there
            })
        });
    };
    cue_there(&mut shell, false);
    shell.expect_world_note(place, "Log returns to the triggering place");
    shell.expect_contains("cleared the reminder");
    shell.click("Undo log and clear");
    assert_eq!(read_note(&path), before);
    cue_there(&mut shell, true);
    check_connections(&mut shell);
}

#[test]
fn world_file_commands() {
    use splat_campaign::file_batch::trash::{TestTrash, set_test_trash};

    let row = |id: Uuid| format!("id:world-note-{}", id.as_u128() as u64);
    let shell = &mut Shell::with_size("world-files", Seed::Campaign, default_size());
    let id = shell.world_entry("NPCs/Aryn.md", "npc", "");
    let guards = [1, 2, 3].map(|n| {
        let name = format!("Guard {n:02}");
        shell.world_entry(&format!("NPCs/{name}.md"), "npc", "")
    });
    shell.show_page(Page::World);
    shell.reload_index(Some(id));
    // Enter goes to the text, also of a short note and before a pause. Escape comes back.
    shell.click(&row(id));
    shell.press("down enter");
    shell.expect_focus("Reading area");
    shell.press("escape");
    let ring = shell.expect_unclipped("Keyboard row");
    let next = shell.expect_unclipped(&row(guards[0]));
    assert!(
        ring.contains(&next.center()),
        "Escape goes back to the open row"
    );
    shell.press("tab");
    shell.press("escape");
    assert_eq!(shell.expect_unclipped("Keyboard row"), ring);
    shell.click(&row(id));
    shell.press("f2");
    shell.replace_in("New name", "Arin");
    shell.expect_contains("NPCs/Arin.md");
    shell.press("escape");
    let focused = shell.expect_unclipped("Keyboard row");
    assert!(
        focused.contains(&shell.expect_unclipped(&row(id)).center()),
        "Rename returns the focus ring to its own row"
    );
    // From its text, F2 names the open note. From Lookup beside it, F2 does nothing.
    let campaign = shell.campaign().id;
    let writes = shell.update(|root, window, cx| {
        let editor = root.pages.world.jump.editor(campaign, id);
        editor.focus(window, cx);
        root.pages.world.jump.writing(window, cx)
    });
    assert_eq!(writes, Some((campaign, id)), "the keyboard is in the text");
    // F2 saves the words just typed. When the save fails, they stay and nothing moves.
    let path = shell.campaign().path.join("NPCs/Aryn.md");
    splat_content_ui::note_draft::FAILING_WRITES.set(Some(28));
    shell.type_text("Waits at the gate. ");
    shell.press("f2");
    shell.expect_no_target("New name", "the save failed");
    shell.expect_words("Save or discard the unsaved changes first.");
    splat_content_ui::note_draft::FAILING_WRITES.set(None);
    shell.press("ctrl-s");
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(saved.contains("Waits at the gate."), "{saved}");
    shell.type_text("The bell rings. ");
    assert!(shell.read_app(|app| app.world_note_unsaved(id)));
    shell.press("f2");
    shell.expect_contains("Rename “Aryn”");
    shell.press("escape");
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(saved.contains("The bell rings."), "{saved}");
    shell.click(&row(id));
    shell.press("ctrl-k");
    let page = shell.update(|root, window, cx| root.focus.contains_focused(window, cx));
    assert!(shell.lookup_open() && !page, "the keyboard is in Lookup");
    shell.press("f2");
    shell.expect_no_target("New name", "F2 in Lookup");
    shell.press("escape");
    let root = shell.campaign().path;
    let before = std::fs::read(&path).unwrap();
    shell.click("More actions for Aryn");
    shell.click("Copy link");
    assert_eq!(shell.clipboard_text().as_deref(), Some("[[Aryn]]"));
    shell.right_click(&row(id));
    shell.click("Rename…");
    shell.replace_in("New name", "Arin");
    shell.click("Rename and keep alias");
    let new = root.join("NPCs/Arin.md");
    assert!(!path.exists() && new.exists());
    assert_eq!(note_id(shell, "Arin"), id);
    assert!(
        shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            crate::world::aliases(&index.items[index.position(id).unwrap()].entry).contains(&"Aryn")
        }),
        "the old name is an alias"
    );
    let undo = "Undo rename Arin";
    shell.click(undo);
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some("[[Aryn]]"),
        "Undo leaves the clipboard alone"
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert!(!new.exists());
    assert_eq!(note_id(shell, "Aryn"), id);
    shell.press("ctrl-shift-z");
    assert!(!path.exists() && new.exists(), "Redo gives the new name");
    assert_eq!(note_id(shell, "Arin"), id);
    shell.press("ctrl-z");
    assert_eq!(std::fs::read(&path).unwrap(), before);
    shell.click(&row(id));
    shell.press("delete");
    assert!(!path.exists(), "Delete acts on the focused row");
    let trash = shell.home().join(".data/Trash/files");
    let aryn = trash.join("Aryn.md");
    assert_eq!(
        std::fs::read(&aryn).as_ref().ok(),
        Some(&before),
        "Trash keeps the deleted note"
    );
    let undo = "Undo delete Aryn";
    shell.expect_unclipped(undo);
    let next = note_id(shell, "Guard 01");
    assert_eq!(shell.selected_world_note(), Some(next));
    shell.press("ctrl-z");
    assert_eq!(
        std::fs::read(&path).ok(),
        Some(before),
        "the deleted note returns"
    );
    assert_eq!(shell.selected_world_note(), Some(id));
    assert!(!aryn.exists(), "Undo took the note out of the Trash");
    // The question about the links stands where the result of the status still shows.
    let odo = "splat_type: npc\nsplat_status: alive";
    let odo = shell.flat_note("NPCs/Odo.md", odo, "Waits.\n");
    std::fs::write(root.join("Guide.md"), "Ask [[Odo]].").unwrap();
    shell.open_note(odo);
    shell.choose_menu("Change Status", "Dead");
    shell.expect_target("Window results", "the status has a result");
    shell.click_through(&["More actions for Odo", "Delete note"]);
    shell.expect_contains("Guide.md links to Odo.");
    shell.expect_no_target("Window results", "the question takes the place of a result");
    shell.expect_unclipped("Delete and keep the names as text");
    shell.click("Dismiss this message");
    shell.click_through(&["Recent actions", "Undo change to Status"]);
    shell.click_through(&["New ▾", "Note…"]);
    shell.type_text("Ash");
    shell.click("Create note");
    shell.reload_index(None);
    let ash = note_id(shell, "Ash");
    let path = root.join("Notes/Ash.md");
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
    let north = note_id(shell, "North");
    assert_eq!(shell.selected_world_note(), Some(north));
    let note = std::fs::read(&path).unwrap();
    shell.reload_index(Some(ash));
    shell.click(&row(ash));
    shell.press("delete");
    let keep = "Delete and keep the names as text";
    shell.expect_unclipped(keep);
    shell.expect_contains("2 files link to Ash.");
    shell.capture("world-delete-linked__1200x800");
    shell.resize(960.0, 640.0);
    for label in ["Open North.md", "Copy file list", keep] {
        shell.expect_unclipped(label);
    }
    shell.capture("world-delete-linked__960x640");
    shell.click(keep);
    assert!(!path.exists());
    let gone = trash.join("Ash.md");
    assert_eq!(std::fs::read(&gone).unwrap(), note);
    let linked = |words: &str| {
        for file in ["North.md", "South.md"] {
            assert_eq!(read_note(root.join(file)), words, "{file}");
        }
    };
    linked("Ash and Ash.");
    shell.expect_contains("2 files keep the name as text.");
    shell.press("ctrl-z");
    assert!(!gone.exists());
    assert_eq!(std::fs::read(&path).unwrap(), note);
    linked("[[Ash]] and [[Ash#Door]].");
    assert_eq!(shell.selected_world_note(), Some(ash));
    // A disk without Trash needs both decisions before any of the three files can change.
    set_test_trash(TestTrash::default());
    let menu = ["More actions for Ash", "Delete note"];
    shell.click_through(&menu);
    shell.expect_unclipped("Delete for good");
    shell.click("Keep the file");
    assert_eq!(std::fs::read(&path).unwrap(), note);
    linked("[[Ash]] and [[Ash#Door]].");
    shell.click_through(&menu);
    shell.click("Delete for good");
    let remove = "Delete for good and keep the names as text";
    shell.expect_unclipped(remove);
    assert_eq!(std::fs::read(&path).unwrap(), note);
    linked("[[Ash]] and [[Ash#Door]].");
    shell.capture("world-delete-permanent-linked__960x640");
    shell.click(remove);
    assert!(!path.exists() && !gone.exists());
    linked("Ash and Ash.");
    shell.press("ctrl-z");
    assert_eq!(std::fs::read(&path).ok(), Some(note));
    linked("[[Ash]] and [[Ash#Door]].");
    assert_eq!(shell.selected_world_note(), Some(ash));
    set_test_trash(TestTrash {
        data: Some(shell.home().join(".data")),
        top: None,
    });
    // Words with the name and no link need the alias, so Enter keeps it.
    let watch = root.join("Watch.md");
    // The Library has an Aboleth too, but words without a link lead only to World notes.
    let plain = "Odd waits.\n\nOdd left.";
    for (name, words, twin, to, kept) in [
        ("Odd", plain, false, "Ode", true),
        ("Aboleth", "The Aboleth waits.", false, "Ode", true),
        ("Odd", "[[Odd]] waits.", false, "Ode", false),
        ("Odd", plain, true, "Ode", false),
        ("Odd", plain, false, "odd", false),
    ] {
        let odd = shell.flat_note(&format!("NPCs/{name}.md"), "splat_type: npc", "Waits.\n");
        let other = twin.then(|| shell.flat_note("Far/Odd.md", "splat_type: npc", "Rides.\n"));
        std::fs::write(&watch, words).unwrap();
        shell.reload_index(None);
        shell.open_note(odd);
        shell.choose_menu(&format!("More actions for {name}"), "Rename…");
        shell.replace_in("New name", to);
        let said = format!("1 note uses “{name}” without a link. An alias keeps it connected.");
        assert_eq!(shell.has_text(|text| text == said), kept, "{words} {to}");
        if kept && name == "Odd" {
            for (width, height) in [(1920., 1080.), (960., 640.)] {
                shell.resize(width, height);
                shell.expect_unclipped("Rename and keep alias");
                shell.capture_step("world-rename-unlinked");
            }
        }
        shell.press("enter");
        let aliases = shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            let item = &index.items[index.position(odd).unwrap()];
            let aliases = crate::world::aliases(&item.entry);
            (aliases.contains(&name), index.mentions_of(odd).len())
        });
        assert_eq!(aliases, (kept, usize::from(!twin)), "{words} {to}");
        std::fs::remove_file(root.join(format!("NPCs/{to}.md"))).unwrap();
        if other.is_some() {
            std::fs::remove_file(root.join("Far/Odd.md")).unwrap();
        }
        std::fs::remove_file(&watch).unwrap();
        shell.reload_index(None);
    }
    // The id of a note that Splat did not write comes from its path. The list follows the new one.
    std::fs::write(root.join("Pier.md"), "# Pier\n").unwrap();
    let una = "splat_type: npc\nsplat_in: '[[Pier]]'";
    shell.flat_note("NPCs/Una.md", una, "Waits.\n");
    shell.reload_index(None);
    let pier = note_id(shell, "Pier");
    shell.open_note(pier);
    shell.right_click(&row(pier));
    shell.click("Show only this place");
    assert!(row_shown(shell, "Una"));
    shell.choose_menu("More actions for Pier", "Rename…");
    shell.replace_in("New name", "Quay");
    shell.click("Rename and keep alias");
    assert_ne!(note_id(shell, "Quay"), pier);
    assert!(
        row_shown(shell, "Una"),
        "the list keeps to the renamed place"
    );
}

#[test]
fn unfinished_answers_return_from_the_rail() {
    let name = "answer-rail";
    let mut shell = world_over(name, Seed::Campaign, default_size());
    let id = shell.flat_note(
        "Ira.md",
        "splat_type: npc",
        "- [ ] When?\n- [ ] Where?\n- [ ] Why?\n",
    );
    shell.reload_index(Some(id));
    shell.click_starting("Tasks and questions ·");
    for (question, words) in [("When?", "Yesterday"), ("Where?", "By the ford")] {
        shell.click(&format!("Answer {question}"));
        shell.insert_text(words);
        shell.press("escape");
    }
    // Opening the answer needs the whole page, even when Lookup covers Notes.
    shell.update_app(crate::gui::pages::sessions::tests::play_new_session);
    shell.click("Encounters");
    shell.press("ctrl-j");
    shell.expect_unclipped("Close Notes");
    shell.press("ctrl-k");
    shell.expect_unclipped("Notes (waiting)");
    shell.open_draft("Unfinished answers · World");
    shell.settle();
    shell.expect_unclipped("Your answer to When?");
    shell.expect_no_target("Close Lookup", "the draft has the page");
    shell.capture("answer-rail__00-uncovered__1200x800");
    shell.expect_no_target("Close Notes", "the draft cancels the return to Notes");
    shell.click("Your answer to When?");
    shell.press("ctrl-a ctrl-c escape");
    assert_eq!(shell.clipboard_text().as_deref(), Some("Yesterday"));
    // The form of a new note waits in the rail too, also when it is still open on its page.
    shell.press("ctrl-n");
    shell.type_text("The ford");
    shell.click("Library");
    shell.open_draft("The ford · World");
    assert!(shell.read_app(|app| app.world_page.new_form().is_some()));
    shell.click("Discard");
    shell.click("Library");
    shell.update(|root, _, _| root.checkpoint());
    let path = shell.campaign().path.join("Ira.md");
    let outside = read_note(&path).replace("- [ ] Where?\n", "");
    let no_question = outside.replace("- [ ] Why?", "- [ ] Watch the ford.");
    std::fs::write(&path, &no_question).unwrap();
    let mut shell = shell.restart(name, harness::Exit::Crash);
    shell.expect_index();
    let stale = shell.update(|root, _, _| {
        let mut rows = root.unsaved_work().into_iter();
        rows.find(|work| work.name == "Unfinished answers").unwrap()
    });
    shell.choose_menu("id:active-campaign", crate::fixtures::QUIET_CAMPAIGN);
    shell.show_page(Page::Library);
    shell.update(|root, window, cx| {
        stale.open(root, window, cx);
        cx.notify();
    });
    assert_eq!(
        shell.page(),
        Page::Library,
        "ignore another campaign’s answer link"
    );
    let mut shell = shell.reopen(name);
    shell.choose_menu("id:active-campaign", crate::fixtures::CAMPAIGN);
    shell.expect_index();
    shell.click("id:rail-saved-drafts-trigger");
    shell.press("enter");
    for (question, words) in [("When?", "Yesterday"), ("Where?", "By the ford")] {
        let save = format!("Save answer to {question}");
        shell.expect_bounds(save.as_str(), "the answer survives switching and restart");
        shell.click(&format!("Your answer to {question}"));
        shell.press("ctrl-a ctrl-c");
        assert_eq!(shell.clipboard_text().as_deref(), Some(words));
    }
    expect_disk(&path, &no_question, "resuming never submits an answer");
    shell.settle();
    shell.expect_contains("Add or reopen a question in Ira");
    shell.expect_no_target("Move answer to Where?", "a task cannot take an answer");
    shell.replace_in("Your answer to Where?", "  By the ford  ");
    shell.press("enter ctrl-s");
    shell.click("Save answer to Where?");
    shell.settle();
    assert!(!shell.has_text(|text| text.contains("Nothing was written.")));
    shell.expect_unclipped("Copy my draft");
    shell.capture("answer-rail__no-question__1200x800");
    shell.click("Copy my draft");
    shell.expect_clipboard("  By the ford  ", "copy all the edited words and spaces");
    expect_disk(&path, &no_question, "save waits for a question");
    // A free question appears. Only the DM can choose it for this draft.
    std::fs::write(&path, &outside).unwrap();
    shell.reload_index(None);
    shell.settle();
    shell.expect_contains("Move this answer to an open question in Ira");
    shell.click("Move answer to Where?");
    // The keyboard must follow Why? when a sync inserts a question before it.
    let outside = outside.replace("- [ ] Why?", "- [ ] How?\n- [ ] Why?");
    std::fs::write(&path, &outside).unwrap();
    shell.reload_index(None);
    shell.settle();
    shell.expect_unclipped(Query::menu("How?"));
    shell.expect_unclipped(Query::menu("Why?"));
    shell.press("enter");
    shell.settle();
    shell.expect_no_target(
        "Save answer to How?",
        "the new question did not take the answer",
    );
    shell.click("Save answer to Why?");
    let answered = outside.replace("- [ ] Why?", "- [x] Why? By the ford");
    expect_disk(&path, &answered, "the answer goes where the DM moved it");
    shell.replace_in("Your answer to When?", "This morning");
    shell.click_starting("Undo answer");
    shell.settle();
    expect_disk(&path, &outside, "Undo restores the question the DM chose");
    shell.update(|root, _, _| root.checkpoint());
    let mut shell = shell.restart(name, harness::Exit::Crash);
    shell.expect_index();
    shell.open_draft("Unfinished answers · World");
    shell.settle();
    for (question, words) in [("When?", "This morning"), ("Why?", "  By the ford  ")] {
        let field = format!("Your answer to {question}");
        shell.expect_unclipped(&field);
        shell.click(&field);
        shell.press("ctrl-a ctrl-c");
        assert_eq!(shell.clipboard_text().as_deref(), Some(words));
    }
    expect_disk(&path, &outside, "recovery submits neither answer");

    // Move the campaign while one answer has no question and the other is attached.
    shell.click("Discard answer to When?");
    shell.click("Resolve: When?");
    shell.reload_index(None);
    shell.settle();
    shell.click("Recent actions");
    shell.click("Undo discard of When?");
    shell.settle();
    let field = "Your answer to When?";
    shell.expect_unclipped(field);
    let closed = outside.replace("- [ ] When?", "- [x] When?");
    expect_disk(&path, &closed, "the returned answer stays unfinished");
    let campaign = shell.campaign();
    let moved = campaign.path.with_file_name("Moved campaign");
    std::fs::rename(&campaign.path, &moved).unwrap();
    shell.click("Campaign");
    shell.expect_campaign_content();
    crate::hermetic::closed::next_folder(moved.clone());
    shell.click("Choose the new folder…");
    shell.settle();
    assert_eq!(shell.campaign().id, campaign.id);
    assert_eq!(shell.campaign().path, moved.canonicalize().unwrap());
    shell.expect_index();
    shell.open_draft("Unfinished answers · World");
    shell.settle();
    assert_eq!(
        probe::find_all(field).len(),
        1,
        "the folder move added a copy"
    );
    shell.expect_unclipped(field);
    shell.click(field);
    shell.press("ctrl-a ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some("This morning"));
    shell.capture("answer-rail__01-moved__1200x800");
    expect_disk(
        &moved.join("Ira.md"),
        &closed,
        "a folder move submits nothing",
    );

    // A sync copy leaves both questions open. The draft waits for one note.
    shell.click("Discard answer to When?");
    shell.click("Library");
    let path = moved.join("Ira.md");
    let copy = moved.join("Ira copy.md");
    std::fs::copy(&path, &copy).unwrap();
    shell.reload_index(None);
    shell.open_draft("Unfinished answers · World");
    shell.settle();
    shell.expect_words("Check the file for Ira. Splat needs one readable copy.");
    shell.expect_no_target("Move answer to Why?", "neither copy can take the answer");
    let field = "Your answer to Why?";
    shell.click(field);
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("  By the ford  ", "keep the draft while both copies exist");
    let words = "  To get home  ";
    shell.insert_text(words);
    shell.press("enter ctrl-s escape");
    shell.expect_focus("Copy my draft");
    shell.capture("answer-rail__02-copies__1200x800");
    shell.press("enter");
    shell.expect_clipboard(words, "copy the edited draft with its spaces");
    shell.click("Save answer to Why?");
    shell.settle();
    assert!(!shell.has_text(|text| text.contains("Nothing was written.")));
    expect_disk(&path, &closed, "Save waits for one readable note");
    expect_disk(&copy, &closed, "Save waits for one readable note");

    // The other file keeps the ID. The question at the old path looks the same.
    let other = closed.replace(&id.to_string(), &Uuid::from_u128(8).to_string());
    std::fs::write(&path, &other).unwrap();
    shell.reload_index(Some(id));
    shell.settle();
    shell.expect_no_target("Copy my draft", "the answer is back under its question");
    shell.clip("other".to_owned());
    shell.click(field);
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard(words, "the whole draft follows the ID");
    expect_disk(&copy, &closed, "returning never saves the answer");
    shell.click("Save answer to Why?");
    let answered = closed.replace("- [ ] Why?", "- [x] Why? To get home");
    expect_disk(&copy, &answered, "save the answer under its own question");
    expect_disk(&path, &other, "leave the question at the old path open");

    // A plain note has no ID inside its file. Its new name makes a new owner.
    let path = moved.join("Docks.md");
    let renamed = moved.join("Pier.md");
    let body = "- [ ] Who rows?\n";
    std::fs::write(&path, body).unwrap();
    shell.reload_index(None);
    shell.replace_in("Filter tasks and questions", "Who rows");
    shell.click("Answer Who rows?");
    shell.insert_text(words);
    std::fs::rename(&path, &renamed).unwrap();
    shell.reload_index(None);
    shell.settle();
    let advice = "If you moved or renamed a plain note, restore its name and folder or copy your draft to the new file.";
    shell.expect_contains(advice);
    shell.expect_no_target(
        "Move answer to Who rows?",
        "the new name is a different owner",
    );
    shell.expect_unclipped("Answer Who rows?");
    shell.capture_step("answer-rail__03-renamed");
    shell.resize(960., 640.);
    shell.expect_contains("Check the file for Docks.");
    shell.expect_contains(advice);
    shell.expect_unclipped("Copy my draft");
    shell.expect_unclipped("Your answer to Who rows?");
    shell.expect_unclipped("Save answer to Who rows?");
    shell.capture_step("answer-rail__03-renamed");
    shell.clip("other".to_owned());
    shell.click("Copy my draft");
    shell.expect_clipboard(words, "copy all the words for the new file");
    shell.click("Save answer to Who rows?");
    expect_disk(&renamed, body, "the new owner never gets the old draft");
    assert!(!path.exists());
    std::fs::rename(&renamed, &path).unwrap();
    shell.reload_index(None);
    shell.settle();
    shell.expect_no_target("Copy my draft", "the original file has its draft again");
    shell.clip("other".to_owned());
    shell.click("Your answer to Who rows?");
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard(words, "the same draft returned");
    expect_disk(&path, body, "the return of the file submits nothing");
}

/// The DM looks at what a long note links to, comes back to its place, and starts again there.
#[test]
fn a_note_keeps_its_place_through_links_a_delete_and_a_restart() {
    let mut shell = world("world-note-place", default_size());
    let quay = shell.flat_note("Locations/Quay.md", "splat_type: location", "Wet stones.\n");
    let ford = shell.flat_note("Locations/Ford.md", "splat_type: location", "A boat.\n");
    let reed = "Rows.\n\nHe goes to [[Quay]].\n";
    let reed = shell.flat_note("NPCs/Reed.md", "splat_type: npc", reed);
    let fern = "splat_type: npc\nsplat_in: '[[The Old Mill]]'";
    let fern = shell.flat_note("NPCs/Fern.md", fern, "Waits.\n\nShe trusts [[Reed]].\n");
    let gold = format!(
        "{}## Vault\n\nThe gold is here.\n",
        "A wall.\n\n".repeat(60)
    );
    shell.flat_note("NPCs/Twin.md", "splat_type: npc", &gold);
    shell.flat_note("Old/Twin.md", "splat_type: npc", &gold);
    let body = format!(
        "Top words.\n\n{}## Cellar\n\n[[Twin#Vault]] is near.\n\n[[Fern]] hid here.\n\n{}",
        "On the road.\n\n".repeat(40),
        "More words.\n\n".repeat(40)
    );
    let long = "splat_type: npc\nsplat_in: '[[Quay]]'";
    shell.flat_note("NPCs/Kell.md", long, "Gone soon.\n");
    let long = shell.flat_note("NPCs/Long.md", long, &body);
    let kell = splat::character::stable_id("NPCs/Kell.md");
    shell.open_note(long);
    let ctrl = shell.update(|_, _, cx| gpui::Modifiers::secondary_key(cx));

    // Ctrl+click opens a link beside, from a value and from the text. The note stays.
    let place = shell.expect_unclipped(Query::link("Quay")).center();
    shell.click_at_with(place, ctrl);
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Quay"));
    shell.expect_world_note(long, "the value's link opens beside");
    shell.update_app(|app| app.lookup.close());
    shell.scroll_into_view(Query::link("Fern"));
    let link = |shell: &mut Shell| shell.text_bounds(|s| s.contains("hid here"));
    let at = link(&mut shell).expect("the link");
    let offset = shell.world_offset(long);
    assert!(offset < px(-500.));
    let press = gpui::point(at.left() + px(5.), at.center().y);
    shell.click_at_with(press, ctrl);
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Fern"));
    shell.expect_world_note(long, "the link in the text opens beside");
    shell.update_app(|app| app.lookup.close());
    shell.settle();
    assert_eq!(shell.world_offset(long), offset);

    // A link to one of two notes shows the choices beside, and the choice keeps the heading.
    let twin = |shell: &mut Shell| {
        let twin = shell.text_bounds(|s| s.contains("is near")).unwrap();
        gpui::point(twin.left() + px(5.), twin.center().y)
    };
    let press = twin(&mut shell);
    shell.click_at_with(press, ctrl);
    shell.expect_world_note(long, "the choices are beside");
    assert!(shell.read_app(|app| app.world_page.reader.link_choices().is_empty()));
    shell.click(Query::link("Campaign · Old/Twin.md"));
    shell.expect_words("The gold is here.");
    shell.update_app(|app| app.lookup.close());
    let press = twin(&mut shell);
    shell.click_at(press);
    // World shows its choices under the note, with the keyboard on the first one.
    let first = shell.read_app(|app| {
        let first = app.world_page.reader.link_choices()[0];
        app.lookup.index().unwrap().items[first].entry.path.clone()
    });
    shell.expect_focus(Query::link(&format!("Campaign · {first}")));
    assert_eq!(shell.world_offset(long), offset);
    shell.capture("world-note-place__02-link-choices__1200x800");
    shell.press("escape");
    assert!(shell.read_app(|app| app.world_page.reader.link_choices().is_empty()));
    shell.expect_target("Focus: Vault", "Escape goes back to the link that asked");
    assert_eq!(shell.world_offset(long), offset);
    let press = twin(&mut shell);
    shell.click_at(press);
    let choice = shell.expect_unclipped(Query::link("Campaign · NPCs/Twin.md"));
    shell.click_at_with(choice.center(), ctrl);
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Twin"));
    shell.expect_words("The gold is here.");
    shell.expect_world_note(long, "the choice opens beside");
    shell.update_app(|app| {
        app.lookup.close();
        app.world_page.reader.many = None;
    });
    shell.settle();
    assert_eq!(shell.world_offset(long), offset);

    // Three links on, and three steps back.
    for (name, to) in [("Fern", fern), ("Reed", reed), ("Quay", quay)] {
        let link = shell.expect_bounds(Query::link(name), "the link");
        shell.click_at(link.origin + gpui::point(px(5.), px(6.)));
        shell.settle();
        shell.expect_world_note(to, name);
    }
    shell.press("alt-left alt-left alt-left");
    shell.settle();
    shell.expect_world_note(long, "three steps back");
    assert_eq!(
        (link(&mut shell), shell.world_offset(long)),
        (Some(at), offset)
    );

    // The note that comes after a deleted one starts at its title.
    shell.show_note(kell);
    shell.click_starting("Kell · ");
    shell.press("delete");
    shell.settle();
    shell.expect_world_note(long, "the next row");
    assert_eq!(shell.world_offset(long), px(0.));

    // Ctrl+Enter on the link of a value is Ctrl+click for the keyboard.
    let on_link = (0..60).any(|_| {
        shell.press("tab");
        let link = shell.expect_bounds(Query::link("Quay"), "the link");
        kit::probe::focused().is_some_and(|(focus, _)| focus == link)
    });
    assert!(on_link, "Tab reaches the link");
    shell.press("ctrl-enter");
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Quay"));
    shell.expect_world_note(long, "Ctrl+Enter opens beside");
    shell.update_app(|app| app.lookup.close());

    // The link to one of two notes, while its paragraph shows its source.
    let campaign = shell.campaign().id;
    shell.update(move |root, window, cx| {
        let note = root.pages.world.jump.editor(campaign, long);
        let at = note.read(cx).words.find("Twin#Vault").unwrap() + 2;
        note.jump_to(at, window, cx);
        note.focus(window, cx);
    });
    shell.settle();
    let caret = shell.update(move |root, _, cx| {
        let note = root.pages.world.jump.editor(campaign, long);
        note.drawn_caret(cx)
    });
    let caret = caret.expect("the text cursor in the source of the link");
    shell.click_at_with(caret.center() + gpui::point(px(1.), px(0.)), ctrl);
    shell.expect_world_note(long, "the choices of the source are beside");
    assert!(shell.read_app(|app| app.world_page.reader.link_choices().is_empty()));
    shell.click(Query::link("Campaign · Old/Twin.md"));
    shell.expect_words("The gold is here.");
    shell.update_app(|app| app.lookup.close());

    // A value that names no note offers to make it.
    shell.show_note(fern);
    shell.click("Choose or make The Old Mill");
    shell.target_starting("Create location “The Old Mill”");
    shell.capture("world-note-place__01-missing-place__1200x800");
    shell.press("enter");
    let made = shell.campaign().path.join("Locations/The Old Mill.md");
    assert!(made.exists(), "Enter makes the place");

    shell.show_note(long);
    shell.update_and_notify(|root| root.app.world_page.set_place_open(ford, false));
    shell.scroll_into_view(Query::link("Fern"));
    shell.settle();
    let left = shell.world_offset(long);
    assert!(left < px(-500.));
    let mut shell = shell.reopen("world-note-place");
    shell.expect_index();
    shell.expect_world_note(long, "a restart opens the last note");
    assert!(shell.read_app(|app| !app.world_page.place_open(ford)));
    assert!(shell.read_app(|app| app.world_page.place_open(quay)));
    assert_eq!(shell.world_offset(long), left);
    shell.expect_words("Cellar");
}

/// After play, a Log line gets the last session, and shows it before the DM saves.
#[test]
fn a_log_line_after_play_belongs_to_the_last_session() {
    let mut shell = world("world-log-after-play", default_size());
    shell.update_app(|app| {
        crate::gui::pages::sessions::tests::play_new_session(app);
        assert!(app.sessions.gv_end_play());
        // The DM skipped the second session, and plans a third.
        let played = &app.sessions.gv_notes()[0];
        let text = read_note(&played.path);
        let happened = text.replace("## What happened\n", "## What happened\n\nThey met.\n");
        assert_ne!(happened, text);
        let day = |number: u32, id: Uuid, date: &str| {
            let text = if number == 1 { &happened } else { &text };
            text.replace(&played.id.to_string(), &id.to_string())
                .replace("session_number: 1", &format!("session_number: {number}"))
                .replace(&played.date, date)
        };
        let [first, second, third] = [
            (1, played.id, "2001-01-01"),
            (2, Uuid::from_u128(2), "2001-01-08"),
            (3, Uuid::from_u128(3), "2099-01-01"),
        ]
        .map(|(number, id, date)| day(number, id, date));
        let path = |number| played.path.with_file_name(format!("Session {number}.md"));
        std::fs::write(path(2), second).unwrap();
        std::fs::write(path(3), third).unwrap();
        std::fs::write(&played.path, first).unwrap();
        app.sessions.refresh();
        assert_eq!(app.sessions.gv_notes().len(), 3);
    });
    let log = "She waits.\n\n## Log\n\n- Met the party.\n- Sold the key.\n- Left.\n";
    let fern = shell.flat_note("NPCs/Fern.md", "splat_type: npc", log);
    shell.show_page(Page::World);
    shell.open_note(fern);
    let button = shell.expect_unclipped("Sections");
    shell.click("Add to Log");
    assert_eq!(shell.expect_unclipped("Sections"), button);
    let count = |shell: &mut Shell, words: &str| {
        let texts = shell.texts();
        texts.iter().filter(|(text, _)| text == words).count()
    };
    let shown = ["Met the party.", "Sold the key.", "Left."].map(|line| count(&mut shell, line));
    assert_eq!(shown, [1, 2, 2], "the field shows the last two lines");
    shell.expect_unclipped("id:world-log-stamp");
    let stamped = |words: &str| words.starts_with("Session 1") && words.ends_with(':');
    assert!(shell.has_text(stamped), "a skipped session gets no line");
    shell.type_text("Asked about the hand.");
    for (width, height) in [(960., 640.), (1200., 800.), (1920., 1080.)] {
        shell.resize(width, height);
        for part in [
            "id:world-log-stamp",
            "Log line for Fern",
            "id:world-log-discard",
            "id:world-log-add",
            "Sections",
            "id:world-title-unsaved",
        ] {
            shell.expect_unclipped(part);
        }
        shell.capture_layout("world-log-after-play");
    }
    shell.press("enter");
    let saved = read_note(shell.campaign().path.join("NPCs/Fern.md"));
    let line = saved.lines().last().unwrap();
    assert!(
        line.starts_with("- [[Session 1") && line.ends_with(": Asked about the hand."),
        "{line}"
    );
    shell.click("Add to Log");
    shell.type_text("Slept.");
    shell.click("id:world-log-stamp");
    shell.click("Log line for Fern");
    shell.press("enter");
    let saved = read_note(shell.campaign().path.join("NPCs/Fern.md"));
    assert!(saved.ends_with("\n- Slept.\n"), "{saved}");

    // A copy of the campaign has a session with the same ID. Its DM did not play it.
    let home = shell.campaign();
    let (copy, notes) = shell.read_app(|app| {
        let mut all = app.campaigns.all().iter();
        let copy = all.find(|campaign| campaign.id != home.id).unwrap().clone();
        let notes = app.sessions.gv_notes().iter().map(|note| note.path.clone());
        (copy, notes.collect::<Vec<_>>())
    });
    for from in notes.into_iter().chain([home.path.join("NPCs/Fern.md")]) {
        let to = copy.path.join(from.strip_prefix(&home.path).unwrap());
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(from, to).unwrap();
    }
    shell.update_app(|app| {
        app.sessions.open(Uuid::from_u128(2));
        app.sessions
            .play_shown(Uuid::from_u128(2), &app.timeline)
            .unwrap();
        assert!(app.sessions.gv_end_play());
    });
    for (campaign, last) in [(home.id, "Session 2"), (copy.id, "Session 1")] {
        shell.update_and_notify(|root| root.app.campaigns.choose(Some(campaign)));
        shell.expect_index();
        shell.show_note(fern);
        shell.click("Add to Log");
        let stamped = |words: &str| words.starts_with(last) && words.ends_with(':');
        assert!(shell.has_text(stamped), "{last}");
        shell.press("escape");
    }

    // The file of the session goes for a moment. An unsaved line keeps its session.
    shell.click("Add to Log");
    shell.type_text("Left at dawn.");
    let notes = shell.update_app(|app| {
        let notes = app.sessions.gv_notes().iter();
        let mut notes: Vec<_> = notes.map(|note| note.path.clone()).collect();
        notes.sort();
        std::fs::remove_file(&notes[0]).unwrap();
        app.sessions.refresh();
        assert_eq!(app.sessions.gv_notes().len(), 2);
        notes
    });
    shell.settle();
    let stamped = |words: &str| words.starts_with("Session 1") && words.ends_with(':');
    assert!(shell.has_text(stamped), "no session has the link");
    // Then a sync puts a session that is only planned at that path.
    shell.update_app(|app| {
        let text = read_note(&notes[1]);
        let [second, planned] = [2, 4].map(|id| Uuid::from_u128(id).to_string());
        let planned = text.replace(&second, &planned);
        std::fs::write(&notes[0], planned.replace("number: 2", "number: 4")).unwrap();
        let happened = text.replace("## What happened\n", "## What happened\n\nThey left.\n");
        std::fs::write(&notes[1], happened).unwrap();
        app.sessions.refresh();
    });
    shell.settle();
    let stamped = |words: &str| words.starts_with("Session 2") && words.ends_with(':');
    assert!(shell.has_text(stamped), "the line has the last session");
    shell.click("id:world-log-add");
    let saved = read_note(copy.path.join("NPCs/Fern.md"));
    let line = saved.lines().last().unwrap();
    assert!(
        line.starts_with("- [[Session 2") && line.ends_with(": Left at dawn."),
        "{line}"
    );
}

/// A person and a place show the picture of their text: at the title, in the list and on the card.
#[test]
fn a_person_and_a_place_show_their_picture() {
    let mut shell = world("world-faces", default_size());
    let root = shell.campaign().path;
    std::fs::create_dir(root.join("Art")).unwrap();
    let paint = |name: &str, color: [u8; 3]| {
        let picture = image::RgbImage::from_pixel(480, 320, image::Rgb(color));
        picture.save(root.join("Art").join(name)).unwrap();
    };
    paint("Isaura.png", [200, 40, 40]);
    paint("Quay.png", [40, 90, 200]);
    let quay = "By the water.\n\n![[Quay.png]]\n";
    let quay = shell.flat_note("Locations/Quay.md", "splat_type: location", quay);
    let npc = "splat_type: npc\nsplat_status: alive\nsplat_in: '[[Quay]]'";
    let isaura = "Keeps [[Quay]] safe.\n\n![[Isaura.png]]\n";
    let isaura = shell.flat_note("NPCs/Lady Isaura.md", npc, isaura);
    let varra = npc.replace("alive", "missing");
    let varra = shell.flat_note("NPCs/Varra.md", &varra, "Gone.\n");
    let long = "held in the old tower until the spring rain comes again";
    shell.flat_note("NPCs/Odo.md", &npc.replace("alive", long), "Waits.\n");
    let abbey = "splat_type: location\nsplat_status: abandoned\nsplat_in: '[[Quay]]'";
    let abbey = shell.flat_note("Locations/Abbey.md", abbey, "Cold.\n");
    let hale = "NPCs/Captain Dorrik Hale of the Lantern.md";
    let hale = shell.flat_note(hale, npc, "On the pier.\n");
    paint("Seal.png", [40, 160, 60]);
    let watch = "Guards the quay.\n\n![[Seal.png]]\n";
    let watch = shell.flat_note("Bridge Watch.md", "splat_type: organization", watch);
    shell.open_note(watch);
    let title = shell.expect_unclipped("Seal.png").top();
    let words = shell.text_bounds(|words| words.starts_with("Guards the quay"));
    assert!(
        title < words.expect("the text").top(),
        "the picture stands at the title"
    );
    shell.capture("world-face-organization");
    for (note, picture, capture) in [
        (isaura, "Isaura.png", "world-face-person"),
        (quay, "Quay.png", "world-face-place"),
    ] {
        shell.show_note(note);
        shell.settle();
        shell.expect_unclipped(picture);
        shell.capture_layout(capture);
    }
    let banner = shell.expect_unclipped("Quay.png").size;
    assert!(banner.width > px(400.) && banner.height == px(160.));

    // A wide list has the face in each row. A narrow one gives its room to the names.
    for (window, faces) in [(px(1920.), true), (px(1200.), false)] {
        shell.resize(f32::from(window), 800.);
        let row = format!("id:world-note-{}", isaura.as_u128() as u64);
        let row = shell.expect_bounds(&row, "the row");
        let shot = shell.capture_pixels(&format!("world-faces-row__{window:?}"));
        let scale = shot.width() as f32 / f32::from(window);
        let red = (0..60).any(|x| {
            let x = (f32::from(row.left()) + x as f32) * scale;
            let y = f32::from(row.center().y) * scale;
            let at = shot.get_pixel(x as u32, y as u32).0;
            at[0] > 180 && at[1] < 70
        });
        assert_eq!(red, faces, "the row starts with the picture at {window:?}");
    }
    let row = format!("id:world-note-{}", isaura.as_u128() as u64);
    let row = shell.expect_bounds(&row, "the row");
    // The words of the list as drawn. The button of a row stands over its end, and covers no status.
    let drawn = shell.drawn_words();
    let listed = |starts: &str| {
        let mut found = drawn.iter();
        let found = found.find(|(words, at)| words.starts_with(starts) && at.right() < row.right());
        found.map(|(words, at)| (words.as_str(), *at))
    };
    assert!(listed("Alive").is_none(), "alive goes without saying");
    for (note, status) in [(varra, "Missing"), (abbey, "Abandoned")] {
        let (words, status) = listed(status).expect("the status in the row");
        let button = format!("id:world-list-menu:{note}-actions");
        let button = shell.expect_bounds(&button, "the button of the row");
        let gap = button.left() - status.right();
        assert!((px(0.)..px(24.)).contains(&gap), "{words}: {gap:?}");
    }
    let whole = listed("Abandoned").unwrap().0;
    assert_eq!(whole, "Abandoned", "a short name leaves the room");
    // A status that has no room beside the name goes under it.
    let (name, at) = listed("Odo").expect("the name");
    let (held, under) = listed("Held").expect("the long status");
    assert!(name == "Odo" && held.ends_with('…'), "{name} {held}");
    assert!(under.top() >= at.center().y && under.left() == at.left());

    shell.show_note(hale);
    shell.update(|root, window, cx| root.pages.world.list.keys.focus(window, cx));
    shell.press("down up");
    shell.settle();
    let list = shell.expect_unclipped("Keyboard row");
    let drawn = shell.drawn_words();
    let mut found = drawn.iter();
    let found = found.find(|(words, at)| words.starts_with("Captain") && at.left() < list.right());
    let long = found.expect("the long name").1;
    // The keyboard is on the long name. It ends before the button.
    let button = format!("id:world-list-menu:{hale}-actions");
    let button = shell.expect_bounds(&button, "the button of the long name");
    assert!(button.contains(&gpui::point(button.center().x, long.center().y)));
    assert!(long.right() <= button.left(), "{long:?} {button:?}");
    shell.capture("world-faces__02-keyboard-row__1200x800");
}

/// A relationship and a picture need no file syntax. Undo takes each back.
#[test]
fn a_relationship_and_a_portrait_are_chosen() {
    let mut shell = world("world-chosen-values", default_size());
    let npc = "splat_type: npc";
    let pell = shell.flat_note("NPCs/Pell.md", npc, "At the gate.\n");
    let varra = shell.flat_note("NPCs/Varra.md", npc, "The captain.\n");
    let file = shell.campaign().path.join("NPCs/Varra.md");
    shell.show_page(Page::World);
    shell.open_note(varra);
    shell.choose_menu("Add field", "Relationship…");
    shell.press("enter");
    shell.type_text("Pell");
    shell.press("enter");
    assert!(shell.has_text(|text| text.starts_with("Type how they are related")));
    shell.press("escape escape");
    shell.click("Relationship");
    shell.type_text("Mentor of");
    shell.press("enter");
    shell.type_text("Pell");
    shell.press("enter");
    let saved = read_note(&file);
    assert!(saved.contains("Mentor of [[Pell]]"), "{saved}");
    shell.reload_index(None);
    shell.expect_words("Mentor of");
    shell.capture("world-chosen-values__01-relationship__1200x800");
    shell.expect_words("Set Relationships for Varra to “Mentor of Pell”.");
    shell.expect_unclipped("Change Relationships");
    shell.choose_menu("Change Relationships", "Remove Mentor of Pell");
    assert!(!read_note(&file).contains("Mentor"));
    shell.expect_words("Cleared Relationships for Varra. It was “Mentor of Pell”.");
    shell.click("Undo change to Relationships");
    assert_eq!(read_note(&file), saved);

    shell.reload_index(None);
    shell.choose_menu("Change Relationships", "Add relationship…");
    shell.type_text("ntor");
    shell.click("Suggestions for Relationship");
    shell.expect_no_target("Find a value", "the role itself filters the choices");
    shell.press("enter");
    shell.expect_focus("Relationship");
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("Mentor of", "a role leaves the note to the DM");
    shell.press("escape");
    assert_eq!(read_note(&file), saved);

    // A file from outside goes beside the note. Undo gives the old value back and keeps the file.
    let from = shell.campaign().path.parent().unwrap().join("Face.png");
    let face = image::RgbImage::from_pixel(64, 64, image::Rgb([40, 160, 80]));
    face.save(&from).unwrap();
    crate::hermetic::next_images(vec![from.clone()]);
    shell.reload_index(None);
    shell.choose_menu("Add field", "Choose portrait…");
    let copy = shell.campaign().path.join("NPCs/Face.png");
    assert!(copy.exists());
    let with = read_note(&file);
    assert!(
        with.contains("splat_image: ") && with.contains("Face.png"),
        "{with}"
    );
    shell.reload_index(None);
    shell.expect_unclipped("NPCs/Face.png");
    shell.click("Undo change to Portrait");
    assert_eq!(read_note(&file), saved);
    assert!(copy.exists());
    shell.reload_index(None);
    shell.click("Search the world");
    shell.type_text("Varra");
    let root = shell.update(|_, _, cx| cx.entity());
    let drop_on_title = |shell: &mut Shell, name: &str, pictures: &[&Path], then_open| {
        let title = shell.unique_text(|words, at| words == name && at.left() > px(400.));
        let title = title.expect("the title").1.center();
        // No move of the pointer comes between the last key and the drop.
        let note = file.with_file_name(format!("{name}.md"));
        let before = read_note(&note);
        shell.hold_files(title, &[pictures[0].to_str().unwrap()]);
        shell.in_window(|window, cx| {
            use gpui::FileDropEvent::{Entered, Pending, Submit};
            let mut send = |event| window.dispatch_event(gpui::PlatformInput::FileDrop(event), cx);
            send(Submit { position: title });
            for picture in &pictures[1..] {
                let paths = gpui::ExternalPaths(vec![picture.to_path_buf()].into());
                send(Entered {
                    position: title,
                    paths,
                });
                send(Pending { position: title });
                send(Submit { position: title });
            }
            assert_eq!(
                read_note(&note),
                before,
                "the drop must return before setting the portrait"
            );
            if let Some(other) = then_open {
                root.update(cx, |root, cx| {
                    root.app.world_page.press_note(other);
                    cx.notify();
                });
            }
        });
    };
    drop_on_title(&mut shell, "Varra", &[&copy], None);
    assert_eq!(read_note(&file), with, "a drop on the title takes it too");
    shell.press("ctrl-z");
    assert_eq!(read_note(&file), saved, "the drop came after the letters");
    let search = shell.read_app(|app| app.world_page.at.search.clone());
    assert_eq!(search, "Varra", "the letters stay");

    // A note that cannot take the picture keeps its words, says why and gets no copy.
    let files = |shell: &mut Shell| {
        let notes = shell.campaign().path.join("NPCs");
        std::fs::read_dir(notes).unwrap().count()
    };
    let before = files(&mut shell);
    drop_on_title(&mut shell, "Varra", &[&copy, &from], None);
    shell.expect_contains("Splat skipped 1 image (“Face.png”) for “NPCs/Varra.md”.");
    shell.expect_contains("The previous import was still in progress.");
    shell.expect_unclipped("Window results");
    assert_eq!(read_note(&file), with, "the first portrait wins");
    assert_eq!(files(&mut shell), before, "no second copy");
    shell.capture("world-portrait-busy__1200x800");
    shell.press("ctrl-z");
    expect_disk(&file, &saved, "Undo of the first portrait");
    // The old portrait must not follow the DM to a new note.
    let other = file.with_file_name("Pell.md");
    let unchanged = read_note(&other);
    drop_on_title(&mut shell, "Varra", &[&from], Some(pell));
    shell.expect_world_note(pell, "the new note stays open");
    shell.expect_contains("The note is no longer open for this import.");
    shell.expect_unclipped("Window results");
    shell.capture("world-portrait-away__1200x800");
    assert_eq!(read_note(&file), saved);
    assert_eq!(read_note(&other), unchanged);
    assert_eq!(files(&mut shell), before);
    drop_on_title(&mut shell, "Pell", &[&from], Some(varra));
    shell.expect_world_note(varra, "back on Varra");
    shell.expect_contains("Splat did not add 1 image (“Face.png”) to “NPCs/Pell.md”");
    shell.click("Recent actions");
    shell.expect_contains("Splat did not add 1 image (“Face.png”) to “NPCs/Varra.md”");
    shell.expect_contains("Splat did not add 1 image (“Face.png”) to “NPCs/Pell.md”");
    shell.capture("world-portrait-warnings__1200x800");
    shell.press("escape");
    expect_disk(&file, &saved, "both interrupted portraits stay out");
    expect_disk(&other, &unchanged, "Pell keeps the original picture");
    assert_eq!(files(&mut shell), before);
    drop_on_title(&mut shell, "Varra", &[&copy], None);
    expect_disk(&file, &with, "a retry replaces only Varra’s warning");
    shell.click("Recent actions");
    shell.expect_contains("Splat did not add 1 image (“Face.png”) to “NPCs/Pell.md”");
    assert!(!shell.has_text(|s| s.contains("NPCs/Varra.md")));
    shell.press("escape ctrl-z");
    expect_disk(&file, &saved, "Undo of the retry");

    let line = with.lines().find(|line| line.starts_with("splat_image: "));
    let line = line.expect("the value of the picture");
    for (theirs, reload, why) in [
        (
            "splat_image: [[Face.png]]",
            true,
            "Correct it in Obsidian first.",
        ),
        ("splat_image: '[[Other.png]]'", false, "changed"),
    ] {
        std::fs::write(&file, &with).unwrap();
        shell.reload_index(None);
        let theirs = with.replace(line, theirs);
        std::fs::write(&file, &theirs).unwrap();
        if reload {
            shell.reload_index(None);
        }
        drop_on_title(&mut shell, "Varra", &[&from], None);
        shell.expect_contains(why);
        assert_eq!(read_note(&file), theirs);
        assert_eq!(files(&mut shell), before, "no copy stays");
        assert!(!shell.read_app(|app| {
            let reader = &app.world_page.reader;
            reader.field_unsaved(crate::world::InlineField::Image)
        }));
    }
}

/// A new place that a person moves to stands beside the old one, and the result names where.
#[test]
fn a_new_place_is_not_made_in_the_place_that_was_left() {
    let mut shell = world("world-new-place", default_size());
    let place = "splat_type: location";
    shell.flat_note("Locations/Harbor.md", place, "Boats.\n");
    let quay = format!("{place}\nsplat_in: '[[Harbor]]'");
    shell.flat_note("Locations/Low Quay.md", &quay, "Wet.\n");
    let npc = "splat_type: npc\nsplat_in: '[[Low Quay]]'";
    let fern = shell.flat_note("NPCs/Fern.md", npc, "Waits.\n");
    let reed = shell.flat_note("NPCs/Reed.md", npc, "Rows.\n");
    shell.show_page(Page::World);
    shell.open_note(fern);
    shell.type_in("Change Place", "Nowhere Hill");
    shell.click_starting("Create location “Nowhere Hill”");
    shell.expect_contains("Made “Nowhere Hill” in Harbor.");
    let made = shell.campaign().path.join("Locations/Nowhere Hill.md");
    let made = read_note(&made);
    assert!(
        made.contains("Harbor") && !made.contains("Low Quay"),
        "{made}"
    );
    shell.reload_index(None);

    // A press on a row while a picker is open closes it and opens the row's note.
    shell.click("Change Place");
    shell.expect_unclipped("Find a location");
    shell.click_starting("Reed · ");
    shell.expect_no_target("Find a location", "the press closes the picker");
    assert_eq!(shell.selected_world_note(), Some(reed));

    shell.choose_menu("New ▾", "Storyline…");
    assert_eq!(
        shell.read_app(|app| proposed_place(app).map(str::to_owned)),
        None
    );
    shell.click("Cancel");
    shell.type_in("Search the world", "Tess");
    shell.choose_menu("New ▾", "NPC…");
    shell.read_app(|app| assert_eq!(form(app), Some(("Tess", "", Some("Low Quay")))));
    shell.type_in("Place for new note", "Harbor");
    shell.press("enter");
    shell.expect_focus("Place for new note");
    shell.read_app(|app| assert_eq!(form(app), Some(("Tess", "", Some("Harbor")))));
    shell.press("escape");
    shell.expect_target("Unsaved note Tess", "Escape after changing Place");
    shell.click("Unsaved note Tess");
    shell.read_app(|app| assert_eq!(form(app), Some(("Tess", "", Some("Harbor")))));
    shell.click("Clear place");
    shell.expect_focus("Place for new note");
    shell.read_app(|app| assert_eq!(form(app), Some(("Tess", "", None))));
    shell.press("escape");
    shell.expect_target("Unsaved note Tess", "Escape after clearing Place");
    shell.click("Unsaved note Tess");
    shell.read_app(|app| assert_eq!(form(app), Some(("Tess", "", None))));
    shell.click("Create NPC");
    shell.settle();
    shell.click("Undo create Tess");
    shell.settle();
    shell.expect_focus("Name");
    shell.read_app(|app| assert_eq!(form(app), Some(("Tess", "", None))));
    shell.press("escape");
    shell.expect_unclipped("Unsaved note Tess");
}

/// The DM crops a portrait in another program and saves it under the same name.
#[test]
fn a_changed_picture_shows_its_new_pixels() {
    let mut shell = world("changed-picture", default_size());
    let root = shell.campaign().path;
    std::fs::create_dir(root.join("Art")).unwrap();
    let paint = |color: [u8; 3]| {
        let picture = image::RgbImage::from_pixel(480, 320, image::Rgb(color));
        picture.save(root.join("Art/Isaura.png")).unwrap();
    };
    let ink = |shell: &mut Shell| {
        let at = shell.expect_unclipped("Isaura.png").center();
        let shot = shell.screenshot();
        let scale = shot.width() as f32 / f32::from(shell.size().width);
        let x = (f32::from(at.x) * scale) as u32;
        let y = (f32::from(at.y) * scale) as u32;
        shot.get_pixel(x, y).0
    };
    paint([200, 40, 40]);
    let npc = "splat_type: npc";
    let words = "Keeps the quay.\n\n![[Isaura.png]]\n";
    let isaura = shell.flat_note("NPCs/Lady Isaura.md", npc, words);
    shell.open_note(isaura);
    shell.settle();
    let before = ink(&mut shell);
    assert!(
        before[0] > 180 && before[2] < 70,
        "the first picture: {before:?}"
    );
    paint([40, 40, 200]);
    // The next read of the campaign finds a new note too.
    shell.flat_note("NPCs/Odo.md", npc, "Waits.\n");
    shell.reload_index(None);
    shell.settle();
    let after = ink(&mut shell);
    assert!(
        after[2] > 180 && after[0] < 70,
        "the title shows the picture that is on disk now: {after:?}"
    );
}
