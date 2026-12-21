//! Screenshots and interaction tests of the Library page.
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use crate::Page;
use crate::fixtures::Seed;
use crate::gui::harness::pointer;
use crate::gui::harness::{Exit, Query, Shell};
use crate::library::model::ListHeading;
use gpui::px;

fn set_mode(path: &std::path::Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

fn library(shell: &mut Shell) {
    shell.click("Library");
    loaded(shell);
}

pub(crate) fn loaded(shell: &mut Shell) {
    assert!(
        shell.read_app(|app| app.library.loaded() && !app.library.loading()),
        "the Library loads"
    );
}

fn scope(shell: &mut Shell, words: &str) {
    shell.click("id:library-scope");
    shell.click(Query::menu(words));
}

fn scope_label_fits(shell: &mut Shell, label: &str) {
    let room = shell.expect_unclipped("What the Library shows value");
    assert_eq!(shell.expect_unclipped(label), room);
    let width = shell.read_window(|window, _| {
        crate::gui::kit::measure::width(window, crate::gui::theme::Type::Body, label)
    });
    assert!(
        room.size.width >= width,
        "{label} needs {width:?} in {room:?}"
    );
}

fn search(shell: &mut Shell, words: &str) {
    if shell.has_target("id:library-search-clear") {
        shell.click("id:library-search-clear");
    }
    shell.click("id:library-search");
    shell.insert_text(words);
    assert_eq!(shell.library_search(), words);
}

fn open_row(shell: &mut Shell, start: &str) {
    let row = crate::gui::kit::probe::unique_name(|name| name.starts_with(start))
        .unwrap_or_else(|| panic!("no row starts with {start:?}"));
    shell.click(&row);
}

fn show_action(shell: &mut Shell, name: &str) {
    if !shell.has_target(name) && shell.has_target("id:library-more") {
        shell.click("id:library-more");
    }
}

fn reader_action(shell: &mut Shell, name: &str) {
    show_action(shell, name);
    shell.click(name);
    if shell.read_window(crate::gui::kit::menu::any_open) {
        shell.press("escape");
    }
}

fn open_name(shell: &mut Shell) -> Option<String> {
    shell.read_app(|app| app.library.open_name().map(str::to_owned))
}

impl Shell {
    #[track_caller]
    fn expect_library_entry(&mut self, name: &str) {
        self.expect_entry_after(name, "open Library entry");
    }

    #[track_caller]
    fn expect_entry_after(&mut self, name: &str, reason: &str) {
        assert_eq!(open_name(self).as_deref(), Some(name), "{reason}");
    }

    fn campaign_file(&mut self) -> std::path::PathBuf {
        let campaign = self.campaign();
        let document =
            crate::content_workspace::CampaignDocument::load(&campaign).expect("the campaign file");
        campaign.path.join(document.path)
    }
}

fn fireball_matches(shell: &mut Shell) {
    shell.expect_bounds("Fireball · Spell · Level 3", "a name hit keeps its facts");
    assert!(
        names_starting("Damage against Multiple Targets · ")
            .iter()
            .any(|row| row.contains("casts Fireball")),
        "a prose hit shows the passage that matched"
    );
}

#[test]
fn library_search_layout() {
    use crate::gui::theme::{READER_MEASURE, SCROLL_BAR_WIDTH, XL};
    #[derive(Debug)]
    struct Results {
        rows: usize,
        width: gpui::Pixels,
        reader: gpui::Bounds<gpui::Pixels>,
        table: Option<gpui::Bounds<gpui::Pixels>>,
        last_paragraph: Option<gpui::Bounds<gpui::Pixels>>,
    }
    let views = crate::gui::harness::layout(
        "library-search",
        Seed::Empty,
        |shell| {
            library(shell);
            let field = shell.expect_unclipped("Search the Library");
            search(shell, "dragon");
            assert_eq!(
                shell.expect_unclipped("Search the Library").size,
                field.size
            );
            let clear = shell.expect_unclipped("id:library-search-clear");
            assert!(field.contains(&clear.center()));
        },
        |shell| {
            let first = shell.target_starting("Dragon Orb · ");
            let results = Results {
                rows: shell.whole_rows("library-row-"),
                width: shell.expect_unclipped(&first).size.width,
                reader: shell.read(|root| root.pages.library.reader_scroll.bounds()),
                table: shell.bounds(crate::gui::kit::markdown::TABLE),
                last_paragraph: shell.text_bounds(|s| s.contains("telepathic call")),
            };
            shell.click("Filter entries");
            shell.capture_step("library-search__filters");
            let caret = |shell: &mut Shell, name: &str| {
                let row = shell.expect_unclipped(name);
                let arrow = shell.expect_unclipped(&format!("Fold caret: {name}"));
                assert!(
                    arrow.left() == row.left() + crate::gui::theme::S,
                    "the filter caret leads {name}: {arrow:?} in {row:?}"
                );
                arrow.left()
            };
            assert_eq!(caret(shell, "Habitat"), caret(shell, "Type"));
            results
        },
    );
    assert!(
        views.minimum.rows > 0
            && views.compact.rows > views.minimum.rows
            && views.narrow.rows > views.minimum.rows
            && views.desktop.rows > views.compact.rows
            && views.tall.rows > views.desktop.rows
            && views.full_4k.rows >= views.tall.rows,
        "a taller Library shows more whole results: {views:?}"
    );
    assert!(
        views.desktop.width > views.narrow.width
            && views.desktop.width > views.compact.width
            && views.tall.width >= views.desktop.width
            && views.full_4k.width > views.tall.width,
        "result rows grow until the column reaches its width limit: {views:?}"
    );
    let third = views
        .full_4k
        .last_paragraph
        .expect("the orb’s call is visible");
    assert!(
        third.left() >= views.full_4k.reader.left() + (READER_MEASURE + XL) * 2. - px(1.),
        "the end of the entry uses a third column at 4K"
    );
    for (room, columns) in [
        (&views.desktop, 2.),
        (&views.tall, 2.),
        (&views.full_4k, 3.),
    ] {
        let table = room
            .table
            .expect("the Dragon Orb's table fits in the second column");
        assert!(
            table.left() >= room.reader.left() + READER_MEASURE + XL - px(1.)
                && table.size.width <= READER_MEASURE + px(1.)
                && table.bottom() <= room.reader.bottom(),
            "the spell costs stay with the second column, in full view: {room:?}"
        );
        assert!(
            room.reader.size.width
                <= READER_MEASURE * columns + XL * (columns - 1.) + SCROLL_BAR_WIDTH + px(1.),
            "the scroll bar stays alongside the last column: {room:?}"
        );
    }
}

#[test]
fn library_spell_layout() {
    use crate::gui::theme::{READER_MEASURE, XL};
    let views = crate::gui::harness::layout(
        "library-spell",
        Seed::Empty,
        |shell| {
            library(shell);
            search(shell, "prestidigitation");
            open_row(shell, "Prestidigitation · ");
        },
        |shell| {
            let room = shell.read(|root| root.pages.library.reader_scroll.bounds());
            let facts = shell
                .visible_words()
                .filter(|words| words == "School: Transmutation")
                .count();
            assert_eq!(facts, 1);
            assert!(
                !shell.has_text(|s| s.contains("Transmutation Cantrip")),
                "the title leaves level and school to the facts"
            );
            let end = shell.text_bounds(|s| s.starts_with("Minor Creation."));
            (room, end)
        },
    );
    assert!(views.minimum.1.is_none(), "the final effect needs a scroll");
    assert!(views.narrow.0.size.height > views.minimum.0.size.height);
    assert!(views.desktop.0.size.width > views.compact.0.size.width);
    for ((room, end), column) in [
        (views.desktop, 1.0),
        (views.tall, 1.0),
        (views.full_4k, 2.0),
    ] {
        let end = end.expect("the final effect is in view");
        assert!(
            end.left() >= room.left() + (READER_MEASURE + XL) * column - px(1.)
                && end.right() <= room.right(),
            "the last effect uses the last column: {end:?} in {room:?}"
        );
    }
}

#[test]
fn library_form_layout() {
    for packages in [false, true] {
        let views = crate::gui::harness::layout(
            if packages {
                "library-package-form"
            } else {
                "library-entry-form"
            },
            Seed::Campaign,
            |shell| {
                library(shell);
                shell.type_in(
                    if packages {
                        "Manage packages…"
                    } else {
                        "New entry"
                    },
                    "Grey hills",
                );
            },
            |shell| {
                let reload = shell.expect_unclipped("Reload from disk");
                let manage = shell.expect_unclipped("Manage packages…");
                assert!(
                    reload.top() >= manage.bottom() || reload.left() >= manage.right(),
                    "Library keeps Reload after Manage packages"
                );
                let name = shell.expect_unclipped(if packages {
                    "id:library-package-name"
                } else {
                    "id:library-new-name"
                });
                let close = shell.expect_bounds(
                    if packages {
                        "Close the package form"
                    } else {
                        "Discard “Grey hills”"
                    },
                    "the way out sits below the fields",
                );
                assert!(close.top() > name.bottom());
                let visible = shell.visible_words().count();
                if packages {
                    let clear = shell
                        .expect_bounds("id:library-package-discard", "the new package has a name");
                    let create = shell.expect_bounds("Create package", "commit the same form");
                    let folder = shell.expect_bounds("Parent folder", "the last field");
                    assert!(
                        clear.right() < create.left()
                            && clear.bottom() > create.top()
                            && folder.bottom() < create.top()
                    );
                    shell.press("enter");
                    loaded(shell);
                    shell.capture_step("library-package-form__first-entry");
                    shell.expect_unclipped("id:library-new-name");
                    shell.expect_words("No entries in Grey hills yet");
                    shell.expect_no_target(
                        "id:library-empty-new",
                        "the open form already creates the first package entry",
                    );
                }
                (name.size.width, visible)
            },
        );
        assert!(
            views.desktop.0 >= views.compact.0 && views.full_4k.0 == views.desktop.0,
            "fields grow to the form measure: {views:?}"
        );
        assert!(
            views.narrow.1 >= views.minimum.1,
            "the taller pane exposes the bottom actions: {views:?}"
        );
    }
}

#[test]
fn library_draft_in_empty_scope() {
    let views = crate::gui::harness::layout(
        "library-draft-empty-scope",
        Seed::Campaign,
        |shell| {
            shell.click_through(&["id:active-campaign", "Hollow Keep"]);
            library(shell);
            scope(shell, "Campaign only");
            shell.capture_step("library-draft-empty-scope__before-edit");
            let title = shell
                .text_bounds(|words| words == "No entries of your own yet")
                .expect("the empty scope names what is missing");
            let link = shell.expect_unclipped("entry you can use");
            let new = shell.expect_unclipped("id:library-empty-scope-new");
            assert_eq!(title.left(), new.left());
            assert_eq!(
                new.top() - link.bottom(),
                crate::gui::theme::S + crate::gui::theme::XS,
                "the empty scope leaves the kit's action gap after its link"
            );
            shell.click("entry you can use");
            assert_eq!(
                shell.read_app(|app| app.library.scope()),
                crate::library::Scope::Uses
            );
            scope(shell, "Ashen Marches");
            shell.click("Ash Exposure · Rule");
            reader_action(shell, "Edit Markdown");
            shell.click("Markdown editor");
            shell.press("ctrl-end");
            shell.type_text(DRAFT_WORDS);
            scope(shell, "Campaign only");
        },
        |shell| {
            assert!(shell.library_dirty());
            assert_eq!(shell.read_app(|app| app.library.total()), 0);
            shell.expect_words("No campaign entries yet.");
            scope_label_fits(shell, "Campaign only");
            assert!(!shell.has_text(|line| line.contains("create one with New entry")));
            let editor = shell.expect_unclipped("Markdown editor");
            shell.expect_unclipped("id:library-save");
            shell.press("ctrl-s");
            assert!(!shell.library_dirty());
            editor.size
        },
    );
    assert!(
        views.narrow.height > views.minimum.height
            && views.desktop.height > views.compact.height
            && views.tall.height > views.desktop.height
            && views.full_4k.height >= views.tall.height
            && views.desktop.width > views.compact.width,
        "the saved scope keeps room for more of the draft: {views:?}"
    );
}

#[test]
fn library_browse() {
    let mut shell = Shell::new("library-browse", Seed::Empty);
    library(&mut shell);
    assert_eq!(shell.page(), Page::Library);
    shell.capture("library-browse__01-first-launch__1200x800");
    let section = shell.expect_bounds("Creatures", "the creature section");
    search(&mut shell, "dragon");
    shell.expect_library_entry("Dragon Orb");
    assert!(
        shell.has_target("Copy to…") && !shell.has_text(|s| s.contains("to copy entries into.")),
        "the copy restriction belongs to the disabled action"
    );
    assert_eq!(
        shell
            .expect_bounds("Creatures", "the section stays put")
            .top(),
        section.top()
    );
    shell.capture("library-browse__02-search-dragon__1200x800");
    let all_dragons = list_heading(&mut shell).1;
    let orb = shell.target_starting("Dragon Orb · ");
    shell.click("Creatures");
    let creatures = list_heading(&mut shell).1;
    assert!(
        shell.library_search() == "dragon"
            && !shell.has_target(&orb)
            && (1..all_dragons).contains(&creatures),
        "choosing a kind narrows the existing query"
    );
    shell.capture("library-browse__02b-dragon-creatures__1200x800");
    shell.click_starting("All kinds ");
    open_row(&mut shell, "Adult Black Dragon · ");
    shell.expect_library_entry("Adult Black Dragon");
    shell.capture("library-browse__03-creature-stat-block__1200x800");
    search(&mut shell, "fireball");
    open_row(&mut shell, "Fireball · ");
    shell.expect_library_entry("Fireball");
    fireball_matches(&mut shell);
    shell.capture("library-browse__04-spell__1200x800");
    search(&mut shell, "dragon");
    assert_ne!(open_name(&mut shell).as_deref(), Some("Fireball"));
    search(&mut shell, "wizard");
    shell.press("alt-left");
    shell.expect_entry_after("Fireball", "Back skips previews selected by the list");
    search(&mut shell, "wizard");
    let matched = shell.read(|root| {
        (0..root.pages.library.list_rows)
            .filter_map(|row| root.app.library.entry_row(row, None))
            .any(|row| row.name == "Acid Arrow" && row.subtitle.contains("Class: Wizard"))
    });
    assert!(matched, "a class hit explains why the spell matched");
    open_row(&mut shell, "Wizard · Class");
    shell.expect_library_entry("Wizard");
    shell.capture("library-browse__05-class-traits-and-features__1200x800");
    shell.click("Source");
    assert!(shell.library_source_open());
    shell.expect_contains("Copy to… makes one you can edit.");
    let words = |shell: &mut Shell| {
        shell.update(|root, _, cx| {
            root.pages
                .library
                .editor
                .as_ref()
                .map(|(_, handle)| (handle.words(cx).to_string(), handle.caret(cx)))
        })
    };
    shell.click("Markdown editor");
    let before = words(&mut shell).expect("the editor");
    shell.type_text("typed");
    assert_eq!(
        words(&mut shell).expect("the editor"),
        before,
        "the built-in source takes no typing"
    );
    assert!(!shell.library_dirty());
    let mut shell = Shell::small("library-browse", Seed::Empty);
    library(&mut shell);
    search(&mut shell, "dragon");
    open_row(&mut shell, "Adult Black Dragon · ");
    shell.capture("library-browse__03-creature-stat-block__960x640");
    let pane = |shell: &mut Shell| {
        shell.read_window(|window, _| crate::gui::kit::pane_step::keyboard_pane(window))
    };
    let focused = |shell: &mut Shell| shell.read_window(gpui::Window::focused);
    shell.click("id:library-search");
    let first = focused(&mut shell);
    shell.press("tab");
    let list = pane(&mut shell);
    let left = focused(&mut shell);
    assert!(
        list.is_some() && left.is_some() && left != first,
        "a second control of the list's pane has the keyboard"
    );
    let mut round = Vec::new();
    for _ in 0..8 {
        shell.press("f6");
        let now = pane(&mut shell);
        if now == list {
            break;
        }
        round.push(now);
    }
    assert!(
        round.contains(&Some("library-reader".to_owned())),
        "F6 reaches the reader: {round:?}"
    );
    assert_eq!(
        pane(&mut shell),
        list,
        "F6 comes round to the list: {round:?}"
    );
    assert!(
        focused(&mut shell) == left,
        "and to the control it left there"
    );
    shell.press("shift-f6");
    assert_eq!(
        pane(&mut shell),
        round.last().cloned().flatten(),
        "Shift+F6 goes back"
    );
    shell.update_app(|app| app.library.set_search(""));
    shell.expect_no_target("id:library-search-clear", "Clear is gone");
    shell.press("f6");
    let now = focused(&mut shell);
    assert!(
        pane(&mut shell) == list && now.is_some() && now != left,
        "back in the list, a control of the list has the keyboard, not the gone Clear"
    );
    shell.click("Settings");
    shell.press("f6");
    let kept = shell.update(|_, window, cx| crate::gui::kit::pane_step::kept(window, cx));
    assert!(
        kept.iter().all(|(_, drawn)| *drawn),
        "F6 keeps no control of a pane gone: {kept:?}"
    );
    shell.click("Library");
    assert_eq!(
        super::list::folder_last(
            "Same entry in two files · Creature · CR 1 · Ashen Marches · ashen-marches-copy/"
        ),
        (
            "Same entry in two files · Creature · CR 1 · Ashen Marches",
            Some(" · ashen-marches-copy/")
        )
    );
    assert_eq!(
        super::list::folder_last("Creature · CR 1 · Ashen Marches"),
        ("Creature · CR 1 · Ashen Marches", None)
    );

    let mut empty = Shell::new("library-empty-scope", Seed::Campaign);
    empty.click_through(&["id:active-campaign", "Hollow Keep"]);
    library(&mut empty);
    scope(&mut empty, "Campaign only");
    assert!(empty.shows_text("No entries of your own yet"));
    empty.expect_primary("New entry…");
    empty.click("id:library-empty-scope-new");
    empty.type_text("Morning watch");
    assert!(
        empty.read_app(|app| app.library.entry_draft()),
        "Name took the keyboard"
    );
    empty.click("id:library-new-cancel");
    empty.click("Manage packages…");
    empty.type_in("Package folder", "Sources/Weather");
    empty.press("escape");
    empty.click("Package draft");
    empty.expect_bounds("Package folder", "the empty scope shows the package draft");
    empty.capture("library-browse__06-empty-scope-package__1200x800");
    empty.click("Clear folder");
    assert!(!empty.read_app(|app| app.library.package_draft()));
    empty.expect_no_target("Clear folder", "the selected path was cleared");
}

#[test]
fn library_conflict_layout() {
    let sizes = crate::gui::harness::layout(
        "library-conflict",
        Seed::Campaign,
        |shell| {
            library(shell);
            scope(shell, "Ashen Marches");
            shell.click_through(&["Ash Exposure · Rule", "Edit Markdown", "Markdown editor"]);
            shell.press("ctrl-end");
            shell.insert_text(SECOND_WORDS);
            assert!(
                shell.shows_text("Draft only"),
                "Library edits stay in the draft until Save"
            );
            shell.expect_unclipped("Save entry");
            shell.capture_step("library-conflict__draft-only");
            let path = package_folder(shell).join("Rules/Ash Exposure.md");
            let saved = std::fs::read_to_string(&path).unwrap();
            std::fs::write(path, format!("{saved}\nEdited elsewhere.\n")).unwrap();
            shell.press("ctrl-s");
        },
        |shell| {
            shell.expect_unclipped("Copy my draft");
            shell.expect_unclipped("Overwrite with my draft");
            shell.expect_unclipped("Use disk version");
            let room = shell.expect_unclipped("Library file comparison").size;
            shell.click_through(&["Copy change · Your draft", "Use disk version"]);
            loaded(shell);
            shell.click("Markdown editor");
            shell.press("ctrl-end ctrl-v");
            let source = shell.library_draft();
            assert!(source.contains("Edited elsewhere.") && source.contains(SECOND_WORDS.trim()));
            assert_eq!(source.matches("splat_id:").count(), 1);
            room
        },
    );
    assert!(sizes.minimum.height < sizes.narrow.height && sizes.desktop.height < sizes.tall.height);
    assert!(
        sizes.minimum.width < sizes.compact.width
            && sizes.narrow.width < sizes.desktop.width
            && sizes.tall.width <= sizes.full_4k.width
    );
}

#[test]
fn library_author() {
    let mut shell = Shell::new("library-author", Seed::Campaign);
    library(&mut shell);
    scope(&mut shell, "Ashen Marches");
    shell.click("Ash Exposure · Rule");
    shell.expect_library_entry("Ash Exposure");
    shell.capture("library-author__01-local-package__1200x800");
    shell.click("Edit Markdown");
    assert!(shell.library_source_open());
    shell.capture("library-author__02-edit-markdown__1200x800");
    shell.click("Markdown editor");
    shell.press("ctrl-end");
    shell.type_text(DRAFT_WORDS);
    assert!(shell.library_dirty(), "typing makes a draft");
    shell.expect_bounds("Discard", "a draft offers Discard");
    let caret = |shell: &mut Shell| {
        shell.update(|root, _, cx| root.pages.library.editor.as_ref().unwrap().1.selected(cx))
    };
    let before_preview = caret(&mut shell);
    shell.click_through(&["Read", "Edit Markdown"]);
    assert_eq!(
        caret(&mut shell),
        before_preview,
        "preview preserves the caret"
    );
    shell.press("ctrl-f");
    shell.expect_bounds("Find", "the editor has its own Find");
    shell.type_text("splat_id");
    let (selected, _) = caret(&mut shell);
    assert_eq!(&shell.library_draft()[selected], "splat_id");
    shell.press("escape ctrl-end");
    shell.capture("library-author__03-dirty__1200x800");
    shell.click("Campaign");
    shell.expect_campaign_content();
    shell.click("id:content-add-package");
    assert_eq!(shell.page(), Page::Campaign);
    assert!(shell.library_dirty());
    shell.click("Library draft");
    shell.expect_unclipped("Markdown editor");
    shell.press("ctrl-s");
    loaded(&mut shell);
    assert!(!shell.library_dirty(), "Ctrl+S saves");
    assert!(
        !shell.shows_text("Draft only"),
        "Save publishes the Library draft"
    );
    let file = package_folder(&mut shell).join("Rules/Ash Exposure.md");
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains(DRAFT_WORDS.trim())
    );
    shell.capture("library-author__05-saved-with-ctrl-s__1200x800");
    let saved = std::fs::read_to_string(&file).unwrap();
    shell.press("ctrl-end");
    shell.type_text(SECOND_WORDS);
    let edited = saved.replacen("# Ash Exposure\n", "# Ash Exposure\nEdited elsewhere.\n", 1);
    assert_ne!(edited, saved);
    std::fs::write(&file, &edited).unwrap();
    shell.click("id:library-save");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), edited);
    shell.expect_bounds(
        "Overwrite with my draft",
        "Save offers an explicit overwrite",
    );
    assert!(
        shell.shows_text("2 lines differ · Under the heading “Ash Exposure”"),
        "the save conflict draws the aligned comparison"
    );
    shell.expect_bounds("No line", "a missing line is named");
    shell.capture("library-author__06-save-conflict__1200x800");
    shell.expect_words("Change 1 of 2");
    shell.click("Previous difference");
    shell.expect_words("Change 2 of 2");
    let target = shell.expect_unclipped("Copy change · Your draft");
    assert!(
        (0..40).any(|_| {
            shell.press("tab");
            crate::gui::kit::probe::focused()
                .is_some_and(|(focus, _)| target.contains(&focus.center()))
        }),
        "the keyboard reaches the change"
    );
    shell.press("enter");
    assert_eq!(
        shell.clipboard_text().as_deref(),
        shell.library_draft().lines().last()
    );
    shell.click("Next difference");
    shell.expect_words("Change 1 of 2");
    shell.click("Copy change · In the file now");
    assert_eq!(shell.clipboard_text().as_deref(), Some("Edited elsewhere."));
    shell.click("Copy my draft");
    assert_eq!(
        shell.expect_unclipped("Copied"),
        shell.expect_unclipped("Copy my draft"),
        "the copy button itself confirms the copy"
    );
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some(shell.library_draft().as_str())
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), edited);
    shell.click("Use disk version");
    loaded(&mut shell);
    assert!(!shell.read_app(|app| app.library.disk_changed()));
    let draft = |shell: &mut Shell| shell.library_draft();
    assert!(draft(&mut shell).contains("Edited elsewhere."));
    shell.click("Undo discard of Ash Exposure");
    assert!(
        draft(&mut shell).contains(SECOND_WORDS.trim()),
        "Undo gives the draft back"
    );
    shell.click("id:library-save");
    loaded(&mut shell);
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains(SECOND_WORDS.trim())
    );
    shell.click("Markdown editor");
    shell.press("ctrl-end");
    shell.type_text(THIRD_WORDS);
    let edited = std::fs::read_to_string(&file).unwrap() + "\nEdited again.\n";
    std::fs::write(&file, edited).unwrap();
    shell.click_through(&["id:library-save", "Overwrite with my draft", "Replace file"]);
    loaded(&mut shell);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.contains(THIRD_WORDS.trim()) && !text.contains("Edited again."),
        "Overwrite writes the draft: {text}"
    );
    shell.click("Markdown editor");
    shell.press("ctrl-end");
    shell.type_text(THIRD_WORDS);
    shell.click("Discard");
    assert!(!shell.library_dirty());
    let undo = shell.expect_unclipped("Undo discard of Ash Exposure");
    let editor = shell.expect_unclipped("Markdown editor");
    assert!(
        undo.bottom() <= editor.top(),
        "discard gives Undo above the editor"
    );
    shell.capture("library-author__07-library-draft-discarded__1200x800");
    shell.click("Markdown editor");
    shell.press("ctrl-end");
    shell.type_text("A");
    assert_eq!(
        editor.top(),
        shell.expect_unclipped("Markdown editor").top(),
        "typing after Discard keeps the editor in place"
    );
    shell.click("Discard");
    shell.expect_unclipped("Reload from disk");
    shell.capture("library-author__08-package-actions__1200x800");
    shell.click("Manage packages…");
    assert!(shell.read_app(|app| app.library.forms().0));
    shell.capture("library-author__09-manage-packages__1200x800");
    shell.replace_in("id:library-package-name", "Dnd2024");
    shell.expect_contains("Choose another package name.");
    shell.expect_unclipped("Parent folder");
    shell.replace_in("Parent folder", "/home/dm/Hill");
    shell.click_through(&["id:library-package-used", "Discard new package"]);
    shell.replace_in("Package folder", "pending-folder");
    shell.press("escape");
    shell.click_through(&["Manage packages…", "Undo discard of New package"]);
    shell.update_app(|app| {
        let form = app.library.package_form_view(&app.campaigns);
        assert_eq!(
            (
                form.name.as_str(),
                form.folder.as_str(),
                form.chosen,
                form.path.as_str()
            ),
            ("Dnd2024", "/home/dm/Hill", Some(false), "pending-folder"),
            "Undo restores only New package"
        );
        app.library.set_package_path("");
    });
    shell.click("Discard new package");
    assert!(
        shell
            .texts()
            .iter()
            .any(|(text, _)| text == crate::library::presentation::PACKAGE_MEANS),
        "Manage packages says what a package is"
    );
    shell.press("escape");
    assert!(
        !shell.read_app(|app| app.library.forms().0),
        "Escape closes the form"
    );
    shell.type_in("id:library-new", "Cinder Hound");
    let form = |shell: &mut Shell| {
        shell.update(|root, _, _| {
            let app = &mut root.app;
            let view = app
                .library
                .new_entry_view(&app.campaigns)
                .expect("the form");
            (view.name, view.folder)
        })
    };
    assert_eq!(
        form(&mut shell).0,
        "Cinder Hound",
        "the name field takes the keyboard when the form opens"
    );
    std::fs::create_dir_all(package_folder(&mut shell).join("Beasts/Ash")).unwrap();
    let field = shell.expect_bounds("id:library-new-folder", "the Folder field");
    let chevron = shell.expect_bounds("Suggestions for Folder", "the Folder's chevron");
    assert!(
        field.contains(&chevron.center()) && chevron.right() <= field.right(),
        "the chevron {chevron:?} is inside the Folder field {field:?}"
    );
    shell.click("Suggestions for Folder");
    let suggestion = shell.expect_unclipped("Beasts/Ash");
    assert!(
        suggestion.left() < field.center().x && suggestion.right() > field.center().x,
        "the suggestions open across the field: {field:?}, {suggestion:?}"
    );
    shell.press("escape");
    shell.replace_in("id:library-new-folder", "ash");
    shell.click("Suggestions for Folder");
    assert!(
        shell.has_target("Beasts/Ash") && !shell.has_target("id:library-new-folder-menu-Creatures"),
        "the field's words choose the folders shown"
    );
    shell.capture("library-author__10b-folder-suggestions__1200x800");
    shell.click("Beasts/Ash");
    assert_eq!(form(&mut shell).1, "Beasts/Ash");
    shell.press("escape");
    assert!(!shell.read_app(|app| app.library.forms().1));
    shell.click("id:library-new");
    assert_eq!(
        form(&mut shell),
        ("Cinder Hound".into(), "Beasts/Ash".into())
    );
    shell.click_through(&["Suggestions for Folder", "Main folder"]);
    assert_eq!(form(&mut shell).1, "");
    shell.choose_menu("Suggestions for Folder", "Creatures");
    shell.capture("library-author__10-new-entry-form__1200x800");
    let preview = shell
        .text_bounds(|s| s.starts_with("Will create "))
        .expect("the destination");
    let cancel = shell.expect_bounds("id:library-new-cancel", "Cancel");
    let create = shell.expect_bounds("Create entry", "Create entry");
    assert!(
        preview.bottom() <= cancel.top()
            && cancel.right() < create.left()
            && cancel.center().y == create.center().y,
        "the destination comes before both actions: {preview:?}, {cancel:?}, {create:?}"
    );
    assert!(
        shell.shows_text("A monster or NPC with a stat block."),
        "the Kind field says what the chosen kind is"
    );
    let campaign_file = shell.campaign_file();
    let before_create = std::fs::read(&campaign_file).unwrap();
    shell.click("Create entry");
    loaded(&mut shell);
    shell.expect_library_entry("Cinder Hound");
    assert!(shell.library_source_open());
    assert!(!shell.read_app(|app| app.library.campaign_draft()));
    shell.read_root_window(|root, window, cx| {
        let handle = &root.pages.library.editor.as_ref().unwrap().1;
        assert!(handle.focused(window, cx));
        assert!(handle.words(cx)[..handle.caret(cx)].ends_with("| Armor Class | "));
    });
    shell.capture("library-author__11-new-entry-created__1200x800");
    show_action(&mut shell, "Make NPC note");
    shell.expect_bounds(
        "Make NPC note",
        "a creature the campaign does not own shows Make NPC note",
    );
    if shell.has_target("id:library-more") {
        shell.press("escape");
    }
    let made = package_folder(&mut shell).join("Creatures/Cinder Hound.md");
    assert!(made.is_file(), "Create entry wrote {}", made.display());
    assert!(
        shell.has_text(|text| text.contains("Created “Cinder Hound”.")),
        "{:?}",
        names_starting("Undo")
    );
    let chosen = std::fs::read(&campaign_file).unwrap();
    assert_ne!(chosen, before_create, "Create entry chose the entry");
    shell.type_in("id:library-new", "Cinder Hound");
    shell.click("Create entry");
    shell.expect_contains("already exists");
    shell.replace_in("Folder", "Elsewhere");
    assert!(!shell.has_text(|text| text.contains("already exists")));
    shell.replace_in("Entry name", "Ember Hound");
    shell.update_app(|app| {
        app.library.set_new_folder("Creatures");
        app.library.toggle_new_used();
    });
    shell.press("ctrl-s");
    loaded(&mut shell);
    let second = made.with_file_name("Ember Hound.md");
    let second_bytes = std::fs::read(&second).expect("the second entry's file");
    assert_eq!(std::fs::read(&campaign_file).unwrap(), chosen);
    let folder = made.parent().unwrap().to_path_buf();
    let mode = |mode| {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    shell.click("2 older results");
    shell.expect_unclipped("Undo discard of New package");
    mode(0o555);
    shell.click("Undo create Cinder Hound");
    loaded(&mut shell);
    mode(0o755);
    assert!(
        made.is_file() && std::fs::read(&campaign_file).unwrap() == chosen,
        "a refused Undo changes no file"
    );
    shell.click("Undo create Cinder Hound");
    loaded(&mut shell);
    assert!(!made.exists(), "Undo removed the new entry's file");
    assert_eq!(
        std::fs::read(&campaign_file).unwrap(),
        before_create,
        "Undo puts the campaign file's bytes back"
    );
    assert_eq!(
        std::fs::read(&second).unwrap(),
        second_bytes,
        "the other entry's file stays"
    );
    assert_eq!(
        open_name(&mut shell),
        Some("Ember Hound".to_owned()),
        "the other entry stays open"
    );
    shell.expect_target("Undo create Ember Hound", "the other entry keeps its Undo");
}

const DRAFT_WORDS: &str = "Rangers of the ash line are exempt. ";
const SECOND_WORDS: &str = "Rangers carry spare cloth. ";
const THIRD_WORDS: &str = "Cloth wears out in a week. ";

#[test]
fn library_author_small() {
    let mut shell = Shell::small("library-author", Seed::Campaign);
    library(&mut shell);
    scope(&mut shell, "Ashen Marches");
    shell.click("Ash Exposure · Rule");
    shell.capture("library-author__01-local-package__960x640");
    shell.click("Edit Markdown");
    shell.capture("library-author__02-edit-markdown__960x640");
    shell.type_in("id:library-new", "Ember cat");
    shell.press("escape");
    let mut shell = shell.reopen("library-author");
    library(&mut shell);
    shell.click("id:library-new");
    shell.update(|root, _, _| {
        let app = &mut root.app;
        let draft = app.library.new_entry_view(&app.campaigns).unwrap();
        assert_eq!(draft.name, "Ember cat");
        app.library.set_new_name("Ember lynx");
        app.library
            .discard_new_entry(&draft.dismiss, &app.campaigns);
        assert_eq!(
            app.library.new_entry_view(&app.campaigns).unwrap().name,
            "Ember lynx"
        );
        app.library.set_new_name("Ember cat");
    });
    shell.press("escape");
    scope(&mut shell, "Ashen Marches");
    shell.click_through(&["Ash Exposure · Rule", "Edit Markdown", "Markdown editor"]);
    shell.press("ctrl-end");
    shell.type_text(DRAFT_WORDS);
    shell.click_through(&["Read", "Entry draft"]);
    shell.expect_bounds("Create entry", "the unfinished entry opens over Read");
    shell.click("Library draft");
    shell.expect_bounds("Markdown editor", "the Library draft opens its own editor");
    assert!(shell.library_draft().contains(DRAFT_WORDS));
    assert!(shell.read_app(|app| app.library.entry_draft()));
    shell.capture("library-author__03-resumed-source__960x640");
    let first = package_folder(&mut shell);
    let (second, _) = same_name_package(&mut shell);
    shell.click_through(&["Entry draft", "id:library-new-place"]);
    shell.capture("library-author__04-same-name-destinations__960x640");
    shell.press("end enter");
    let destination = |shell: &mut Shell| {
        shell.update(|root, _, _| {
            let app = &mut root.app;
            app.library.new_entry_view(&app.campaigns).unwrap().root
        })
    };
    assert_eq!(destination(&mut shell).as_ref(), Some(&second));
    shell.click("id:library-new-place");
    shell.click(&format!(
        "Package · {} · Ashen Marches",
        first.file_name().unwrap().to_string_lossy()
    ));
    assert_eq!(destination(&mut shell), Some(first.clone()));
    shell.expect_words("Save or discard “Ash Exposure” first.");
    shell.click("Return to editor");
    assert!(shell.library_draft().contains(DRAFT_WORDS));
    shell.click_through(&["Entry draft", "Discard “Ember cat”"]);
    assert!(!shell.read_app(|app| app.library.entry_draft()));
    assert!(shell.library_draft().contains(DRAFT_WORDS));
    shell.click("Undo discard of Ember cat");
    assert_eq!(destination(&mut shell), Some(first));
    assert!(shell.read_app(|app| app.library.entry_draft()));
    shell.expect_unclipped("Discard “Ember cat”");
    assert!(shell.library_draft().contains(DRAFT_WORDS));
}

fn same_name_package(shell: &mut Shell) -> (std::path::PathBuf, uuid::Uuid) {
    let second = package_folder(shell).with_file_name("other-ashes");
    let module = crate::library::create_module(&second, "Ashen Marches", "other_ashes").unwrap();
    let id = module.id;
    shell.update_app(move |app| app.campaigns.register_module(module).unwrap());
    loaded(shell);
    (second, id)
}

fn notes_in(folder: &std::path::Path, out: &mut Vec<(std::path::PathBuf, Vec<u8>)>) {
    for item in std::fs::read_dir(folder).expect("the campaign folder reads") {
        let path = item.expect("a folder entry reads").path();
        if path.is_dir() {
            notes_in(&path, out);
        } else {
            out.push((path.clone(), std::fs::read(&path).unwrap()));
        }
    }
}

fn second_campaign(shell: &mut Shell, name: &str, folder: &str) -> crate::persistence::Campaign {
    let active = shell.campaign();
    let campaign = crate::persistence::Campaign::local(
        uuid::Uuid::new_v4(),
        name,
        active.path.with_file_name(folder),
    );
    std::fs::create_dir(&campaign.path).unwrap();
    crate::content_workspace::CampaignDocument::save_metadata(&campaign, None).unwrap();
    shell.update_app(|app| {
        app.campaigns.open_for_test(&campaign);
        app.campaigns.open_for_test(&active);
    });
    campaign
}

pub(crate) fn package_folder(shell: &mut Shell) -> std::path::PathBuf {
    shell.read_app(|app| {
        app.campaigns
            .modules()
            .iter()
            .find(|module| module.name == "Ashen Marches")
            .map(|module| module.path.clone())
            .expect("the package")
    })
}

fn reload(shell: &mut Shell) {
    shell.click("Reload from disk");
    loaded(shell);
}

#[test]
fn library_scope() {
    let mut shell = Shell::new("library-scope", Seed::Campaign);
    library(&mut shell);
    search(&mut shell, "fireball");
    shell.click("Fireball · Spell · Level 3 · SRD");
    shell.expect_library_entry("Fireball");
    shell.expect_no_target(
        "Show file",
        "the built-in Fireball is open, which has no file",
    );
    shell.click("id:library-scope");
    shell.capture("library-scope__01-scope-menu__1200x800");
    shell.click("All sources");
    assert_eq!(
        shell.read_app(|app| app.library.scope()),
        crate::library::Scope::All
    );
    assert_eq!(shell.library_search(), "fireball");
    shell.expect_library_entry("Fireball");
    shell.expect_no_target("Show file", "the built-in Fireball stays open");
    let total = shell.read_app(|app| crate::design::count(app.library.total(), "", ""));
    shell.expect_bounds(
        &format!("All kinds {total}"),
        "Browse keeps the scope total in the row’s accessible name during a search",
    );
    shell.capture("library-scope__02-scope-everything__1200x800");
    open_row(&mut shell, "Fireball · Spell · Level 3 · Campaign");
    shell.expect_bounds("Show file", "the campaign's Fireball is open");
    shell.expect_bounds("id:nav-back", "Back returns to the built-in Fireball");
    shell.expect_no_target("id:library-back", "one Back button");
    shell.expect_no_target(
        "Delete entry",
        "Delete stays inside More even with room beside Copy",
    );
    shell.capture("library-scope__03-campaign-fireball__1200x800");
    shell.click("Timeline");
    shell.screen_reader();
    shell.right_click("id:nav-back");
    let tree = shell.accessibility_tree();
    let labels = tree["nodes"]
        .as_object()
        .unwrap()
        .values()
        .filter_map(|node| node["aria"]["label"].as_str())
        .filter(|label| label.starts_with("Fireball · Library"))
        .collect::<Vec<_>>();
    assert!(
        labels.iter().any(|name| name.contains("Campaign"))
            && labels.iter().any(|name| name.contains("SRD")),
        "history sources: {labels:?}"
    );
    shell.press("enter");
    assert_eq!(shell.page(), Page::Library);
    shell.expect_bounds("Show file", "the first visit is the campaign entry");
    shell.click("id:library-more");
    shell.capture("library-scope__03b-delete-in-more__1200x800");
    shell.press("escape");
    let file = shell
        .read_app(|app| app.library.open_file())
        .expect("the campaign Fireball's file");
    let bytes = std::fs::read(&file).unwrap();
    set_mode(&file, 0o444);
    reader_action(&mut shell, "Delete entry");
    let kept = file.is_file();
    if kept {
        set_mode(&file, 0o644);
    }
    assert!(
        kept && shown(&mut shell, "This file is read only."),
        "Delete entry keeps a read-only file"
    );
    let mut edited = bytes.clone();
    edited.extend_from_slice(b"\nA line a sync added.\n");
    splat_campaign::file_batch::outside::write(&file, &edited).unwrap();
    reader_action(&mut shell, "Delete entry");
    assert_eq!(
        std::fs::read(&file).unwrap(),
        edited,
        "Delete entry keeps words it did not read"
    );
    let crlf = String::from_utf8(bytes.clone())
        .unwrap()
        .replace('\n', "\r\n")
        .into_bytes();
    splat_campaign::file_batch::outside::write(&file, &crlf).unwrap();
    let campaign_root = shell.campaign().path;
    let linking = campaign_root.join("Spell Notes.md");
    let mut linking_text = crate::library::note_text("Spell Notes", "rule", None);
    linking_text.push_str("\nThe mage casts [[Fireball]].\n");
    splat_campaign::file_batch::outside::write(&linking, linking_text).unwrap();
    let broken = campaign_root.join("Torn Page.md");
    splat_campaign::file_batch::outside::write(&broken, "---\nsplat_id: [\n---\n").unwrap();
    reload(&mut shell);
    assert_eq!(
        shell.read_app(|app| app.library.open_file()).as_ref(),
        Some(&file),
        "the reload keeps the campaign's Fireball open"
    );
    let selected = shell.read_app(|app| app.library.selected().unwrap());
    shell.click(&format!("id:library-row-{selected}"));
    shell.press("shift-f10");
    shell.expect_unclipped("Delete entry");
    assert!(shell.shows_text(crate::gui::icons::REMOVE));
    shell.press("escape delete");
    loaded(&mut shell);
    assert!(!file.exists(), "Delete entry removed {}", file.display());
    assert!(
        shell.has_text(|text| text.contains("Deleted “Fireball”.")),
        "{:?}",
        names_starting("Undo")
    );
    assert!(
        shown(&mut shell, "Links to it in Spell Notes now lead nowhere."),
        "Delete names a note that links to the entry"
    );
    assert!(
        shown(&mut shell, "Splat could not read Torn Page.md"),
        "Delete names a note it could not read"
    );
    std::fs::remove_file(&linking).unwrap();
    std::fs::remove_file(&broken).unwrap();
    let list_keys =
        |shell: &mut Shell| shell.update(|root, window, cx| super::list_keys(root, window, cx));
    assert!(
        list_keys(&mut shell),
        "the list holds the keyboard after Delete"
    );
    let folder = file.parent().unwrap().to_path_buf();
    set_mode(&folder, 0o555);
    shell.click("Undo delete Fireball");
    loaded(&mut shell);
    set_mode(&folder, 0o755);
    assert!(
        !file.exists() && shown(&mut shell, "Splat has no permission to save "),
        "a refused Undo says the reason: {:?}",
        shell.texts()
    );
    assert!(
        !shown(&mut shell, "os error") && !shown(&mut shell, "Permission denied"),
        "a refused Undo says no system words: {:?}",
        shell.texts()
    );
    shell.click("Undo delete Fireball");
    loaded(&mut shell);
    assert_eq!(
        std::fs::read(&file).unwrap(),
        crlf,
        "Undo puts the exact bytes back"
    );
    assert_eq!(
        shell.read_app(|app| app.library.open_file()).as_ref(),
        Some(&file),
        "Undo opens the entry again"
    );
    shell.expect_library_entry("Fireball");
    assert!(
        list_keys(&mut shell),
        "the list holds the keyboard after Undo"
    );
    splat_campaign::file_batch::outside::write(&file, &bytes).unwrap();
    open_row(&mut shell, "Fireball · Spell · Level 3 · Campaign");
    scope(&mut shell, "Ashen Marches");
    shell.click("About Ashen Marches");
    assert_eq!(
        open_name(&mut shell),
        Some("Ashen Marches".to_owned()),
        "About opens the package’s manifest"
    );
    shell.expect_bounds(
        "id:library-search-everything",
        "the package's empty search offers Search all sources",
    );
    shell.capture("library-scope__04-package-about-title__1200x800");
    shell.click("id:library-search-everything");
    assert_eq!(
        shell.read_app(|app| app.library.scope()),
        crate::library::Scope::All
    );
    assert_eq!(shell.library_search(), "fireball");
    shell.click("id:library-search-clear");
    scope(&mut shell, "Ashen Marches");
    shell.click("About Ashen Marches");
    shell.click("Creatures");
    assert_eq!(
        shell.read_app(|app| app.library.section()),
        crate::library::model::Section::Creatures
    );
    assert_ne!(open_name(&mut shell), Some("Ashen Marches".to_owned()));
    scope(&mut shell, "All sources");
    search(&mut shell, crate::fixtures::RUN);
    open_row(&mut shell, &format!("{} · ", crate::fixtures::RUN));
    let encounter = shell
        .read_app(|app| app.library.open_file())
        .expect("the encounter's file");
    let conflict = encounter.with_file_name("Sync conflict copy.md");
    std::fs::copy(&encounter, &conflict).unwrap();
    reload(&mut shell);
    assert_eq!(
        shell.read_app(|app| app.library.open_file()).as_ref(),
        Some(&encounter)
    );
    let press_blocked = |shell: &mut Shell, label: &str, why: &str| {
        if shell.has_target(label) {
            assert_eq!(
                shell.accessible("Button", label)["description"],
                why,
                "{label}"
            );
        } else {
            show_action(shell, label);
            shell.accessible("MenuItem", &format!("{label}. {why}"));
            assert!(shell.shows_text(why), "{label} shows the reason in More");
        }
        reader_action(shell, label);
    };
    press_blocked(
        &mut shell,
        "Open in Encounters",
        crate::library::model::OPEN_NEEDS_ONE_FILE,
    );
    assert_eq!(
        shell.page(),
        Page::Library,
        "Open waits for one file with the id"
    );
    std::fs::remove_file(&conflict).unwrap();
    reload(&mut shell);
    shell.click("Open in Encounters");
    assert_eq!(
        shell.page(),
        Page::Encounters,
        "Open in Encounters opens the encounter there"
    );

    let in_lookup = |shell: &mut Shell| {
        shell.read_app(|app| match app.lookup.showing() {
            crate::lookup::panel_view::Showing::Entry(at) => app
                .lookup
                .index()
                .map(|index| index.items[at].entry.name.clone()),
            _ => None,
        })
    };
    library(&mut shell);
    search(&mut shell, "Ash Wraith");
    open_row(&mut shell, "Ash Wraith · ");
    shell.expect_index();
    reader_action(&mut shell, "Open in Lookup");
    assert_eq!(in_lookup(&mut shell).as_deref(), Some("Ash Wraith"));
    shell.expect_no_target(
        "Start a fight with Ash Wraith",
        "reading does not choose a creature",
    );
    shell.click("Close Lookup");
    let wolf = package_folder(&mut shell).join("Creatures/Cinder Wolf.md");
    let wolf_copy = wolf.with_file_name("Cinder Wolf (conflict).md");
    let copy = crate::content_workspace::patch_fields(
        &std::fs::read_to_string(&wolf).unwrap(),
        &[("splat_name", Some("Alpha Wolf".into()))],
    )
    .unwrap();
    std::fs::write(&wolf_copy, copy).unwrap();
    reload(&mut shell);
    search(&mut shell, "Cinder Wolf");
    open_row(&mut shell, "Cinder Wolf · ");
    press_blocked(
        &mut shell,
        "Open in Lookup",
        crate::library::model::OPEN_NEEDS_ONE_FILE,
    );
    shell.expect_index();
    assert!(
        in_lookup(&mut shell).as_deref() != Some("Cinder Wolf"),
        "Compare waits for one file with the id"
    );
    std::fs::remove_file(&wolf_copy).unwrap();
    reload(&mut shell);
    search(&mut shell, "Cinder Wolf");
    open_row(&mut shell, "Cinder Wolf · ");
    reader_action(&mut shell, "Open in Lookup");
    shell.expect_index();
    assert_eq!(in_lookup(&mut shell).as_deref(), Some("Cinder Wolf"));
    search(&mut shell, "Ember Cultist");
    open_row(&mut shell, "Ember Cultist · ");
    shell.expect_library_entry("Ember Cultist");
    assert_eq!(
        in_lookup(&mut shell).as_deref(),
        Some("Cinder Wolf"),
        "the two creatures read side by side"
    );
    shell.capture("library-scope__05-compare-in-lookup__1200x800");

    let mut cold = Shell::new("library-first-visit", Seed::Campaign);
    assert!(!cold.read_app(|app| app.library.loaded()));
    cold.press("ctrl-k");
    cold.expect_index();
    cold.type_text("Cinder Wolf");
    assert_eq!(cold.lookup_entry_name().as_deref(), Some("Cinder Wolf"));
    cold.click("Open in Library");
    assert_eq!(cold.page(), Page::Library);
    loaded(&mut cold);
    assert_eq!(
        cold.read_app(|app| app.library.open_file()),
        Some(package_folder(&mut cold).join("Creatures/Cinder Wolf.md")),
        "the first press opens the requested package file"
    );
    assert!(!cold.library_source_open());
    cold.capture("library-scope__06-first-visit-from-lookup__1200x800");

    assert!(!cold.lookup_open(), "An explicit transfer closes Lookup");
    scope(&mut cold, "Ashen Marches");
    let open_from_form = |shell: &mut Shell, name: &str| {
        shell.press("ctrl-k ctrl-a");
        shell.type_text(name);
        assert_eq!(shell.lookup_entry_name().as_deref(), Some(name));
        shell.click("Open in Library");
        assert!(!shell.lookup_open());
        shell.expect_library_entry(name);
        assert!(reader_shows(shell, name));
    };
    cold.type_in("id:library-new", "Smoke Drake");
    open_from_form(&mut cold, "Ember Cultist");
    cold.click_through(&["Manage packages…"]);
    cold.type_text("Smoke Coast");
    open_from_form(&mut cold, "Cinder Wolf");
    cold.click("id:library-new");
    cold.update(|root, _, _| {
        let app = &mut root.app;
        let entry = app.library.new_entry_view(&app.campaigns).unwrap();
        assert_eq!(entry.name, "Smoke Drake");
    });
    cold.press("alt-left");
    assert!(reader_shows(&mut cold, "Ember Cultist"));
    cold.click_through(&["Manage packages…"]);
    cold.update(|root, _, _| {
        let app = &mut root.app;
        let package = app.library.package_form_view(&app.campaigns);
        assert_eq!(package.name, "Smoke Coast");
    });
    cold.press("alt-right");
    assert!(reader_shows(&mut cold, "Cinder Wolf"));

    cold.click("id:library-new");
    search(&mut cold, "Ember Cultist");
    assert!(cold.has_target("Create entry"));
    open_row(&mut cold, "Ember Cultist · ");
    assert!(reader_shows(&mut cold, "Ember Cultist"));
    cold.click_through(&["Manage packages…", "About Ashen Marches"]);
    assert!(reader_shows(&mut cold, "Ashen Marches"));

    let folder = cold.campaign().path.join("Creatures");
    std::fs::create_dir_all(&folder).unwrap();
    let guard = crate::library::note_text("River Guard", "creature", None);
    for (name, hp) in [("River Guard", 20), ("River Guard copy", 42)] {
        let text = guard.replace("| Hit Points |  |", &format!("| Hit Points | {hp} |"));
        std::fs::write(folder.join(format!("{name}.md")), text).unwrap();
    }
    reload(&mut cold);
    cold.update_app(|app| app.lookup.refresh());
    cold.expect_index();
    scope(&mut cold, "All sources");
    search(&mut cold, "Ash Exposure");
    open_row(&mut cold, "Ash Exposure · ");
    reader_action(&mut cold, "Edit Markdown");
    cold.click("Markdown editor");
    cold.press("ctrl-end");
    cold.type_text(DRAFT_WORDS);
    search(&mut cold, "River Guard");
    for name in ["River Guard", "River Guard copy"] {
        let path = format!("Creatures/{name}.md");
        let target = cold.read(|root| {
            (0..root.pages.library.list_rows)
                .filter_map(|at| root.app.library.entry_row(at, None))
                .find(|row| row.entry.as_ref().is_some_and(|file| file.path == path))
                .map(|row| format!("id:library-row-{}", row.id))
                .expect("the requested copy")
        });
        cold.click(&target);
        let opened = cold.read_app(|app| match app.lookup.showing() {
            crate::lookup::panel_view::Showing::Entry(at) => app
                .lookup
                .index()
                .map(|index| index.items[at].entry.path.clone()),
            _ => None,
        });
        assert_eq!(opened, Some(path));
        assert!(cold.library_draft().contains(DRAFT_WORDS));
    }
}

#[test]
fn library_file_fault() {
    let mut shell = Shell::new("library-file-fault", Seed::Campaign);
    let path = package_folder(&mut shell).join("Creatures/Cinder Wolf.md");
    let text = std::fs::read(&path).unwrap();
    let mut not_text = text.clone();
    let at = text.windows(4).position(|w| w == b"Bite").unwrap();
    not_text[at] = 0xff;
    std::fs::write(&path, &not_text).unwrap();
    library(&mut shell);
    scope(&mut shell, "Ashen Marches");
    search(&mut shell, "Cinder Wolf");
    let row =
        crate::gui::kit::probe::unique_name(|name| name.starts_with("Creatures/Cinder Wolf.md · "))
            .expect("the unreadable file's row, named by its path");
    shell.click(&row);
    shell.expect_bounds("Try again", "the fault offers Try again");
    shell.click("Edit Markdown");
    assert!(
        !shell.library_source_open(),
        "a file that cannot be read has no Markdown to edit"
    );
    shell.capture("library-file-fault__01-package-file-not-text__1200x800");
    search(&mut shell, "Ash Exposure");
    open_row(&mut shell, "Ash Exposure · ");
    shell.click("Edit Markdown");
    shell.press("ctrl-end");
    shell.type_text(DRAFT_WORDS);
    let kept = shell.library_draft();
    shell.click("id:library-about");
    shell.expect_contains("to read the package details.");
    search(&mut shell, "Cinder Wolf");
    shell.click(&row);
    shell.expect_contains("Lookup cannot read this file.");
    assert_eq!(
        shell.library_draft(),
        kept,
        "neither press replaced the draft"
    );
    shell.click("Discard");
    shell.click(&row);
    let other = shell.campaign().path.join("Creatures/Cinder Wolf.md");
    std::fs::create_dir_all(other.parent().unwrap()).unwrap();
    std::fs::write(
        &other,
        crate::library::note_text("Camp watch", "rule", None),
    )
    .unwrap();
    reload(&mut shell);
    search(&mut shell, "Ash Exposure");
    open_row(&mut shell, "Ash Exposure · ");
    shell.click("2 files need fixing");
    let issue = crate::gui::kit::probe::unique_name(|name| {
        name.starts_with("Ashen Marches · Creatures/Cinder Wolf.md: ")
    })
    .expect("the issue names the owner of the unreadable file");
    let target = shell.expect_unclipped(&issue);
    assert!(
        (0..5).any(|_| {
            shell.press("tab");
            crate::gui::kit::probe::focused()
                .is_some_and(|(focus, _)| target.contains(&focus.center()))
        }),
        "Tab reaches the wolf alongside the dependent encounter"
    );
    shell.press("enter");
    assert_eq!(
        shell.read_app(|app| app.library.open_file()),
        Some(path.clone())
    );
    shell.expect_bounds("Try again", "the menu opens the unreadable file");
    std::fs::write(&path, &text).unwrap();
    shell.click("Try again");
    loaded(&mut shell);
    shell.expect_no_target("Try again", "the entry reads again");
    shell.expect_library_entry("Cinder Wolf");

    let folder = package_folder(&mut shell);
    for n in 0..11 {
        let suffix = if (5..10).contains(&n) {
            " with a long path that wraps onto another line in the file problems menu"
        } else {
            ""
        };
        std::fs::write(
            folder.join(format!("Creatures/Fault {n:02}{suffix}.md")),
            [0xff],
        )
        .unwrap();
    }
    reload(&mut shell);
    search(&mut shell, "Ash Exposure");
    shell.click("11 files need fixing");
    let page = || names_starting("Creatures/Fault ");
    let first = page();
    assert_eq!(first.len(), 5, "only the first page builds links");
    let next = shell.expect_unclipped("Next").center();
    shell.capture("library-file-fault__02-first-page__1200x800");
    shell.press("down enter");
    let second = page();
    assert_eq!(second.len(), 5);
    assert_eq!(shell.expect_unclipped("Next").center(), next);
    shell.press("up space");
    assert_eq!(page(), first);
    shell.press("down enter enter");
    let last = page();
    assert_eq!(last.len(), 1);
    assert_eq!(shell.expect_unclipped("Next").center(), next);
    assert_eq!(
        first
            .iter()
            .chain(&second)
            .chain(&last)
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        11,
        "all eleven faults appeared exactly once"
    );
    shell.press("down");
    shell.expect_unclipped(&last[0]);
    shell.capture("library-file-fault__03-last-page__1200x800");
    shell.press("enter");
    let (file, _) = last[0].split_once(':').unwrap();
    assert_eq!(
        shell.read_app(|app| app.library.open_file()),
        Some(folder.join(file))
    );
}

#[test]
fn package_manifest_broken() {
    let mut shell = Shell::new("package-manifest-broken", Seed::Campaign);
    let manifest = package_folder(&mut shell).join("Package.md");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(
        &manifest,
        text.replace("splat_kind: package", "splat_kind: [package"),
    )
    .unwrap();
    library(&mut shell);
    scope(&mut shell, "Ashen Marches");
    search(&mut shell, "Cinder Wolf");
    open_row(&mut shell, "Cinder Wolf · ");
    assert!(shell.has_target("1 file needs fixing"));
    shell.expect_library_entry("Cinder Wolf");
    shell.capture("package-manifest-broken__01-manifest-invalid-library-keeps-entries__1200x800");
    let drawn = || super::header::ISSUE_ROWS_DRAWN.get();
    let before = drawn();
    shell.settle();
    assert_eq!(drawn(), before, "a closed issues menu makes no row");
    shell.click("1 file needs fixing");
    assert!(drawn() > before, "the open menu makes its rows");
    shell.capture("package-manifest-broken__01b-issues-menu__1200x800");
    shell.press("escape");
    scope(&mut shell, "All sources");
    shell.click("1 file needs fixing");
    let issue = crate::gui::kit::probe::unique_name(|name| {
        name.contains("Package.md: Line ") && name.contains("opens a list")
    })
    .expect("the menu names the file and the correction");
    shell.click(&issue);
    assert_eq!(
        shell.read_app(|app| app.library.open_file()),
        Some(manifest.clone())
    );
    assert!(shell.library_search().is_empty());
    std::fs::write(&manifest, text).unwrap();
    reload(&mut shell);
    shell.expect_no_target("1 file needs fixing", "the fault ends with the reload");
}

#[test]
fn library_to_encounter_copy() {
    let mut shell = Shell::new("library-to-encounter", Seed::Campaign);
    shell.show_page(Page::Encounters);
    shell.type_in("New encounter", "Deep Ford");
    assert_eq!(
        shell.read_app(|app| app.encounters.draft_name()),
        Some("Deep Ford".to_owned())
    );
    shell.capture("library-to-encounter__01-draft-open__1200x800");
    library(&mut shell);
    search(&mut shell, "aboleth");
    open_row(&mut shell, "Aboleth · ");
    shell.expect_library_entry("Aboleth");
    shell.capture("library-to-encounter__02-library-entry__1200x800");
    shell.click("Copy to…");
    assert!(
        shell.read_app(|app| app.copy_dialog.is_some()),
        "Copy to… opens the dialog"
    );
    wait_for_copy_plan(&mut shell);
    let field = shell.expect_unclipped("Copy name");
    shell.expect_words("Copy “Aboleth” to…");
    shell.type_text("Deep Aboleth");
    assert_eq!(field, shell.expect_unclipped("Copy name"));
    assert_eq!(
        shell.read_app(|app| app
            .copy_dialog
            .as_ref()
            .map(|dialog| dialog.name().to_owned())),
        Some("Deep Aboleth".to_owned()),
        "the name field holds the keyboard, its words selected"
    );
    let keeps_name = |shell: &mut Shell| {
        shell
            .texts()
            .iter()
            .any(|(text, _)| text.starts_with("Another entry has the name “Aboleth”."))
    };
    assert!(
        !keeps_name(&mut shell),
        "a copy with its own name keeps links"
    );
    shell.press("ctrl-a");
    shell.type_text("Aboleth");
    assert!(keeps_name(&mut shell), "a copy that keeps its name says so");
    assert!(
        shell.has_text(|words| words.contains("prefer the copy over the original")
            && words.contains("ID links keep their target."))
    );
    assert_eq!(field, shell.expect_unclipped("Copy name"));
    shell.click("Copy");
    assert!(
        shell.read_app(|app| app
            .copy_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.completed().is_some())),
        "Copy writes the reviewed copy"
    );
    loaded(&mut shell);
    shell.expect_bounds("Add to Deep Ford", "the copy can go to the open draft");
    shell.expect_words("Copied");
    shell.capture("library-to-encounter__03-copied__1200x800");
    let copied = shell
        .read_app(|app| {
            app.copy_dialog
                .as_ref()
                .and_then(|dialog| dialog.completed()?.1.map(std::path::Path::to_path_buf))
        })
        .expect("the copy's file");
    let copy_text = std::fs::read_to_string(&copied).unwrap();
    let block = copy_text
        .find("> [!quote]- Printed stat block (not read; edit the table above)")
        .expect("the copy says which text Splat reads");
    assert!(
        copy_text
            .find("## Stat block")
            .is_some_and(|table| table < block)
            && copy_text[block..].contains("> AC 17"),
        "the note sits at the printed block, below the table it names"
    );
    let before = shell.read_app(|app| app.encounters.roster_names().map_or(0, |names| names.len()));
    let moved = copied.with_extension("hold");
    std::fs::rename(&copied, &moved).unwrap();
    for missing in [true, false] {
        if !missing {
            std::fs::write(&copied, format!("{copy_text}\nOutside words.")).unwrap();
        }
        shell.click("Add to Deep Ford");
        assert!(shell.read_app(|app| app.copy_dialog.is_some()
            && app.encounters.roster_names().map_or(0, |names| names.len()) == before));
        assert!(shell.has_text(
            |text| text.contains("Could not add “Aboleth”") && text.contains("Aboleth.md")
        ));
    }
    std::fs::remove_file(&copied).unwrap();
    std::fs::rename(&moved, &copied).unwrap();
    shell.click("Add to Deep Ford");
    assert!(shell.read_app(|app| app.copy_dialog.is_none()));
    assert_eq!(shell.page(), Page::Library);
    shell.expect_words("Added “Aboleth” from The Emberfall Marches to “Deep Ford”.");
    shell.expect_unclipped("Open draft");
    shell.capture("library-to-encounter__03a-added-in-library__1200x800");
    shell.click("Undo copy Aboleth to The Emberfall Marches");
    assert!(
        copied.is_file()
            && shell.has_text(|text| text.contains("The open roster uses this creature")),
        "Undo copy keeps the draft’s reference until Undo add"
    );
    shell.click("Undo add Aboleth");
    assert_eq!(
        shell.read_app(|app| app.encounters.roster_names().unwrap().len()),
        before,
        "Library undoes the roster change directly"
    );
    let creature = splat::content::Entry::parse("Aboleth.md", &copy_text).unwrap();
    shell.update_and_notify(|root| {
        root.app
            .library
            .open_link_to(creature.id, "Aboleth.md", None);
    });
    reader_action(&mut shell, "Add to Deep Ford");
    shell.click("Open draft");
    assert_eq!(shell.page(), Page::Encounters);
    assert_eq!(
        shell.read_app(|app| app.encounters.roster_names().map_or(0, |names| names.len())),
        before + 1,
        "the copy joins the draft"
    );
    shell.capture("library-to-encounter__04-copy-in-open-draft-results__1200x800");
    shell.click("Undo add Aboleth");
    assert_eq!(
        shell.read_app(|app| app.encounters.roster_names().unwrap().len()),
        before,
        "Undo add takes only the row back"
    );
    library(&mut shell);
    assert!(copied.is_file());
    shell.expect_no_target("Open draft", "leaving Library ends the addition notice");
    shell.click("Undo copy Aboleth to The Emberfall Marches");
    loaded(&mut shell);
    assert!(!copied.exists(), "Undo removed {}", copied.display());

    search(&mut shell, "aboleth");
    open_row(&mut shell, "Aboleth · ");
    reader_action(&mut shell, "Copy to…");
    wait_for_copy_plan(&mut shell);
    shell.click("Copy");
    loaded(&mut shell);
    shell.click_through(&[
        "Add to Deep Ford",
        "Open draft",
        "Save encounter",
        "id:encounter-back",
    ]);
    assert!(shell.read_app(|app| app.encounters.draft_name().is_none()));
    library(&mut shell);
    shell.click("Undo copy Aboleth to The Emberfall Marches");
    assert!(
        copied.is_file()
            && shell.has_text(|text| text.contains("The saved roster") && text.contains("Deep Ford.md")),
        "Undo copy must keep the creature used by the saved encounter"
    );
}

#[test]
fn remove_package_in_use() {
    let mut shell = Shell::new("remove-package-in-use", Seed::Campaign);
    let remove = "Unregister Ashen Marches";
    library(&mut shell);
    shell.click("Manage packages…");
    let reads = || crate::library::model::UNREGISTER_READS.get();
    let before = reads();
    let walks = splat::content::work::folders_walked();
    shell.click(remove);
    assert_eq!(
        splat::content::work::folders_walked() - walks,
        4,
        "one package and three campaigns"
    );
    assert!(
        shell.has_text(|line| line.contains("Campaign.md")),
        "name the referring manifest"
    );
    assert!(shell.read_app(|app| app.library.unregister_open()));
    shell.frame_cost(5);
    assert_eq!(reads() - before, 1, "the dialog read the packages once");
    shell.capture("remove-package-in-use__01-package-in-use-warning__1200x800");
    let cancelled = shell.read_app(|app| app.library.unregister_view().unwrap().question);
    shell.press("escape");
    assert!(!shell.read_app(|app| app.library.unregister_open()));
    shell.click(remove);
    shell.update_app(|app| {
        app.library
            .confirm_unregister(cancelled, &mut app.campaigns);
        assert!(
            app.library.unregister_open(),
            "the current unregister decision stays open"
        );
        assert_eq!(app.campaigns.modules().len(), 1);
    });
    shell.click("id:library-unregister-confirm");
    loaded(&mut shell);
    assert!(shell.read_app(|app| app.campaigns.modules().is_empty()));
    assert!(
        shell.has_text(|text| text.starts_with("Unregistered “Ashen Marches”. Its files stay in ")),
        "the package result names what was unregistered and where its files stay"
    );
    shell.capture("remove-package-in-use__02-package-unregistered-with-undo__1200x800");
    shell.click("Undo unregister Ashen Marches");
    loaded(&mut shell);
    assert_eq!(
        shell.read_app(|app| app.campaigns.modules().len()),
        1,
        "Undo registers it again"
    );

    let active = shell.campaign();
    let other = second_campaign(&mut shell, &active.name, "another");
    let module = shell.read_app(|app| app.campaigns.modules()[0].clone());
    crate::content_workspace::use_in_campaign(&other, module.id, &module.name, None).unwrap();
    let shrine = active.path.join("Encounters/Shrine of Cinders.md");
    let text = std::fs::read_to_string(&shrine).unwrap();
    std::fs::write(shrine, text.replace("Shrine of Cinders", "Bridge Ambush")).unwrap();
    same_name_package(&mut shell);
    shell.click("Unregister ashen-marches · Ashen Marches");
    let review = shell.read_app(|app| app.library.unregister_view().unwrap());
    assert!(
        review.title.contains("ashen-marches · Ashen Marches"),
        "name the chosen package folder"
    );
    for name in [
        "emberfall · The Emberfall Marches",
        "another · The Emberfall Marches",
        "Encounters/Bridge Ambush.md",
        "Encounters/Shrine of Cinders.md",
    ] {
        assert!(
            review.reason.contains(name),
            "missing reference {name} in {}",
            review.reason
        );
    }
    shell.capture("remove-package-in-use__03-equal-names__1200x800");
    shell.click("id:library-unregister-confirm");
    loaded(&mut shell);
    shell.expect_target(
        "Undo unregister ashen-marches · Ashen Marches",
        "Undo names the removed folder",
    );
}

#[test]
fn library_keys() {
    let mut shell = Shell::new("library-keys", Seed::Campaign);
    library(&mut shell);
    scope(&mut shell, "Ashen Marches");
    let name = |shell: &mut Shell, row: usize| {
        shell
            .read_app(move |app| app.library.entry_row(row, None).map(|row| row.name))
            .expect("the row")
    };
    let (first, second) = (name(&mut shell, 0), name(&mut shell, 1));
    shell.press("down down enter");
    shell.expect_entry_after(&second, "Enter opens the row Down reached");
    shell.capture("library-keys__01-down-and-enter__1200x800");
    assert!(!shell.has_text(|s| s.contains("before comparing it")));
    shell.press("up enter");
    shell.expect_entry_after(&first, "Up goes back a row");
    shell.press("alt-left");
    shell.expect_entry_after(&second, "Alt+Left goes Back");
    shell.press("alt-right");
    shell.expect_entry_after(&first, "Alt+Right goes Forward");
    shell.press("alt-left");
    shell.expect_library_entry(&second);
    let third = name(&mut shell, 2);
    shell.update_and_notify(|root| {
        let row = root.app.library.entry_row(2, None).expect("a third row");
        root.app.library.press_entry(row.note);
    });
    shell.expect_entry_after(&third, "the third entry opens");
    shell.press("alt-right");
    shell.expect_entry_after(&third, "another entry ends what Forward had");
    shell.press("alt-left");
    shell.expect_entry_after(&second, "Back returns to the entry it left");
    reload(&mut shell);
    shell.press("alt-right");
    shell.expect_entry_after(&third, "a reload is no visit");
    for at in [1, 2] {
        shell.update_and_notify(move |root| {
            let row = root
                .app
                .library
                .entry_row(at, None)
                .expect("a listed entry");
            root.app.library.press_entry(row.note);
        });
    }
    search(&mut shell, &third);
    shell.expect_library_entry(&third);
    shell.click("Timeline");
    shell.right_click("id:nav-back");
    shell.press("down down enter");
    assert_eq!(shell.page(), crate::Page::Library);
    shell.expect_library_entry(&third);
    assert_eq!(
        shell.library_search(),
        "",
        "the older Library visit restores its own search"
    );
    shell.type_in("id:library-search", "a");
    let start = shell.read(|root| {
        (0..root.pages.library.list_rows).find(|&row| {
            root.app
                .library
                .entry_row(row, None)
                .is_some_and(|e| e.selected)
        })
    });
    let next = start.map_or(1, |row| row + 1);
    shell.press("down down enter");
    assert_eq!(
        open_name(&mut shell),
        Some(name(&mut shell, next)),
        "Down twice in the field and Enter open the row after the open entry's"
    );
    shell.type_text("s");
    assert_eq!(shell.library_search(), "as", "the field kept the keyboard");
    shell.press("backspace");
    let at = shell
        .read_app(|app| app.library.selected())
        .expect("an open entry");
    shell.click(&format!("id:library-row-{at}"));
    shell.press("end enter");
    let rows = shell.read(|root| root.pages.library.list_rows);
    assert!(rows > 2, "the search lists rows: {rows}");
    let last = name(&mut shell, rows - 1);
    shell.expect_entry_after(&last, "End reaches the last row");
    shell.press("home enter");
    assert_eq!(
        open_name(&mut shell),
        Some(name(&mut shell, 0)),
        "Home reaches the first row"
    );
    let link = shell.read(|root| {
        let library = &root.app.library;
        let id = library
            .list_rows()
            .and_then(|rows| rows.id(0))
            .expect("the first row");
        let (_, entry) = library.listed_note(&id).expect("its note");
        let file = entry.expect("an entry");
        let index = super::link_index(root).expect("the link index");
        index.link_to(index.at_entry_file(&file).expect("the entry in the index"))
    });
    shell.press("ctrl-c");
    let clipboard = shell.clipboard_text();
    assert_eq!(clipboard, Some(link), "Ctrl+C copied the row's link");
    let copied = shell.read_app(|app| app.library.selected().expect("the first row"));
    shell.expect_copied_on(&format!("id:library-row-{copied}"));
    shell.press("shift-f10");
    shell.expect_bounds("Copy link", "the row's menu lists its commands");
    shell.press("escape");
    shell.click("id:library-search");
    shell.press("escape");
    assert_eq!(shell.library_search(), "", "Escape clears the search");
    assert!(
        !shell.shows_text("Copied"),
        "the new list has no copy receipt"
    );
    scope(&mut shell, "All sources");
    shell.click("id:library-search");
    shell.press("down home");
    shell.press("pagedown pagedown enter");
    let top = |shell: &mut Shell| {
        shell.read(|root| {
            let scroll = root.pages.library.keys.scroll().0.borrow();
            -f32::from(scroll.base_handle.offset().y)
        })
    };
    let left = open_name(&mut shell);
    let place = top(&mut shell);
    assert!(place > 0.0, "Page Down scrolled the list: {place}");
    shell.press("up enter alt-left");
    assert_eq!(open_name(&mut shell), left, "Back opens the entry left");
    shell.press("alt-right");
    scope(&mut shell, "Ashen Marches");
    assert_ne!(
        top(&mut shell),
        place,
        "the package's list has another place"
    );
    shell.press("alt-left");
    assert_eq!(open_name(&mut shell), left, "Back opens the entry left");
    assert_eq!(
        top(&mut shell),
        place,
        "Back into another scope keeps the list where the DM left it"
    );
    let wheel = |shell: &mut Shell, by: f32| {
        let at = shell
            .read(|root| root.app.library.selected())
            .expect("an open entry");
        let row = shell
            .bounds(&format!("id:library-row-{at}"))
            .expect("the open entry's row");
        shell.scroll(
            row.center(),
            gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(by))),
            gpui::Modifiers::default(),
        );
        shell.settle();
    };
    wheel(&mut shell, -12.0);
    let kept = top(&mut shell);
    assert_ne!(kept, place, "the wheel moved the list");
    shell.update(|root, _, cx| {
        let open = (0..root.pages.library.list_rows).find(|&row| {
            root.app
                .library
                .entry_row(row, None)
                .is_some_and(|e| e.selected)
        });
        let row = open.expect("the open row") - 1;
        let row = root
            .app
            .library
            .entry_row(row, None)
            .expect("the row above");
        root.app.library.press_entry(row.note);
        cx.notify();
    });
    assert_ne!(open_name(&mut shell), left, "another entry opens");
    wheel(&mut shell, -12.0);
    assert_ne!(top(&mut shell), kept, "the wheel moved the list again");
    shell.press("alt-left");
    assert_eq!(open_name(&mut shell), left, "Back opens the entry left");
    assert_eq!(
        top(&mut shell),
        kept,
        "Back in one scope keeps the list where the DM left it"
    );
    scope(&mut shell, "Ashen Marches");
    shell.update_and_notify(|root| {
        let row = root.app.library.entry_row(2, None).expect("a third row");
        root.app.library.press_entry(row.note);
    });
    shell.expect_library_entry(&third);
    shell.click_through(&["Edit Markdown", "Markdown editor"]);
    shell.press("ctrl-end");
    shell.type_text(DRAFT_WORDS);
    shell.click("Timeline");
    shell.press("alt-left");
    assert_eq!(shell.page(), crate::Page::Library);
    shell.expect_library_entry(&third);
    assert!(
        shell.read(|root| root.app.library.dirty()),
        "the draft stays"
    );
    let (row, other) = shell.read(|root| {
        let library = &root.app.library;
        let at = library.unsaved_entry().expect("the entry with the draft");
        let other = (0..root.pages.library.list_rows)
            .filter_map(|row| library.entry_row(row, None))
            .find(|entry| entry.id != at)
            .expect("another row");
        (
            format!("id:library-row-{at}"),
            format!("id:library-row-{}", other.id),
        )
    });
    let row = shell.bounds(&row).expect("the draft's row");
    let other = shell.bounds(&other).expect("another row");
    let marks = crate::gui::kit::probe::find_all("Unsaved");
    assert!(
        marks.iter().any(|mark| row.contains(&mark.center())),
        "the draft's row has the mark: {marks:?}"
    );
    assert!(
        !marks.iter().any(|mark| other.contains(&mark.center())),
        "another row has none"
    );
    shell.expect_no_target(
        "id:library-reader-unsaved",
        "the toolbar has no second mark",
    );
    assert!(
        shell.has_text(|text| text == "Unsaved"),
        "the save row names the state"
    );
    assert_eq!(marks.len(), 1, "only the draft row: {marks:?}");
    let draft = shell.library_draft();
    shell.click("Markdown editor");
    shell.press("ctrl-n ctrl-e");
    assert_eq!(shell.read_app(|app| app.library.forms()), (false, false));
    assert!(!shell.library_source_open(), "Ctrl+E shows Read");
    shell.press("ctrl-e");
    assert!(shell.library_source_open(), "Ctrl+E returns to Markdown");
    assert_eq!(
        shell.library_draft(),
        draft,
        "both commands preserve the draft"
    );
    shell.press("alt-right");
    assert_eq!(
        shell.page(),
        crate::Page::Timeline,
        "Back to the open entry was a step, not a refusal"
    );
}

#[test]
fn library_find() {
    let mut shell = Shell::sized("library-find", Seed::Empty, 960.0, 1080.0);
    library(&mut shell);
    search(&mut shell, "fireball");
    fireball_matches(&mut shell);
    shell.press("enter ctrl-f");
    shell.expect_unclipped("Find");
    assert_eq!(shell.library_search(), "fireball");
    shell.press("escape");
    shell.click("Filter entries");
    shell.capture("library-find__00-filter__960x1080");
    shell.press("escape");
    open_row(&mut shell, "Fireball · ");
    shell.expect_library_entry("Fireball");
    let edge = shell
        .expect_bounds("id:library-search", "the list column")
        .right();
    let prose = shell
        .texts()
        .into_iter()
        .filter(|(words, at)| at.left() >= edge && words.len() > 60)
        .map(|(_, at)| at)
        .next()
        .expect("the spell's prose");
    shell.click_at(gpui::point(prose.left() + px(4.0), prose.top() + px(4.0)));
    let before = shell.read(|root| root.pages.library.reader_scroll.bounds());
    shell.press("ctrl-f");
    shell.expect_bounds("Find", "Ctrl+F after a press in the entry opens its bar");
    assert_eq!(
        shell.read(|root| root.pages.library.reader_scroll.bounds()),
        before,
        "Find takes the toolbar row without moving the text"
    );
    shell.type_text("THE");
    let count = |shell: &mut Shell| {
        let bounds = shell.bounds("Find count")?;
        shell
            .unique_text(|_, at| bounds.contains(&at.center()))
            .map(|(words, _)| words)
    };
    let first = count(&mut shell).expect("the count");
    assert!(
        first.starts_with("1 of "),
        "the first match is current: {first}"
    );
    let marks = crate::gui::kit::markdown::FOUND.with(|marks| marks.take());
    assert!(
        marks.iter().any(|(_, current)| *current),
        "the entry's prose marks the current match: {marks:?}"
    );
    shell.press("enter");
    let second = count(&mut shell).expect("the count");
    assert!(
        second.starts_with("2 of "),
        "Enter goes to the next match: {second}"
    );
    shell.capture("library-find__01-entry__960x1080");
    shell.press("escape");
    shell.expect_no_target("Find", "Escape closes the bar");
    assert_eq!(
        shell.read(|root| root.pages.library.reader_scroll.bounds()),
        before
    );
    open_row(&mut shell, "Fireball · ");
    shell.press("ctrl-f");
    shell.expect_no_target("Find", "the entry's bar stays closed");
    shell.type_text("ash");
    assert_eq!(
        shell.library_search(),
        "ash",
        "Ctrl+F selected the search words"
    );
}

fn open_found(shell: &mut Shell, name: &str) {
    shell.replace_in("id:library-search", name);
    open_row(shell, &format!("{name} · "));
    shell.expect_library_entry(name);
}

#[test]
fn stat_formats() {
    let mut shell = Shell::small("stat-formats", Seed::Formats);
    library(&mut shell);
    open_found(&mut shell, "Slate Wolf");
    shell.capture("stat-formats__01-schema-2-creature-library__960x640");
    let mut shell = Shell::new("stat-formats", Seed::Formats);
    library(&mut shell);
    open_found(&mut shell, "Slate Wolf");
    let dexterity = splat::content::dice_text::RollLink::d20(
        splat::content::dice_text::D20::Check,
        2,
        "Dexterity",
    );
    let modifier = format!("{} +2", crate::rolls::link_label(&dexterity));
    shell.expect_bounds(&modifier, "the ability table's modifier rolls");
    let bite = shell.expect_bounds("Bite", "Bite is an action tile");
    assert!(
        bite.size.width > px(crate::rolls::plain::TILE_WIDTH * 1.5),
        "a lone tile takes its line: {bite:?}"
    );
    assert!(shell.has_target("File and source"));
    shell.capture("stat-formats__01-schema-2-creature-library__1200x800");
    shell.click(&modifier);
    assert!(
        shell
            .read(|root| {
                let reading = root.app.library.reading().unwrap();
                let (owner, path) = reading.file();
                let source = crate::rolls::RollSource::file(
                    "Slate Wolf",
                    owner.into(),
                    crate::lookup::NoteFile::new(reading.id(), path),
                );
                crate::rolls::plain::preview_words(&root.ctx, &source, &[&dexterity])
            })
            .is_some(),
        "the check was rolled for Slate Wolf"
    );
    shell.expect_unclipped("id:rail-preview");
    shell.expect_unclipped("Roll result");
    assert!(shell.has_text(|words| words.ends_with(" Dexterity check")));
    shell.press("ctrl-f");
    shell.type_text("DEX");
    assert!(
        shell
            .expect_unclipped("Current fact")
            .intersects(&shell.expect_unclipped(&modifier))
    );
    shell.press("ctrl-a");
    shell.type_text("Bite");
    assert!(
        shell
            .expect_unclipped("Current fact")
            .intersects(&shell.expect_unclipped("Bite"))
    );
    shell.press("escape");
    shell.click("Bite");
    shell.expect_no_target("id:rail-preview", "the next roll has its own tile result");
    open_found(&mut shell, "Flagged Wolf");
    shell.capture("stat-formats__02-flagged-hp-cell__1200x800");
    let fixes = names_starting("Fix line ");
    shell.click(fixes.first().expect("repair the flagged HP cell"));
    shell.read_root_window(|root, window, cx| {
        let editor = &root.pages.library.editor.as_ref().unwrap().1;
        assert!(editor.focused(window, cx));
        assert!(editor.words(cx)[editor.caret(cx)..].starts_with("| Hit Points |"));
    });
    shell.click("Read");
    open_found(&mut shell, "Flagged Spark");
    shell.capture("stat-formats__03-flagged-spell-cell__1200x800");
    open_found(&mut shell, "Bound Charm");
    shell.capture("stat-formats__04-item-facts__1200x800");
}

fn scroll_over(shell: &mut Shell, name: &str, dy: gpui::Pixels) {
    let at = shell
        .bounds(name)
        .unwrap_or_else(|| panic!("No target named {name:?}"))
        .center();
    shell.scroll(
        at,
        gpui::ScrollDelta::Pixels(gpui::point(px(0.0), dy)),
        gpui::Modifiers::default(),
    );
}

fn list_heading(shell: &mut Shell) -> (Option<&'static str>, usize) {
    shell.update(|root, _, _| {
        let app = &mut root.app;
        let list = app
            .library
            .list_view(&app.campaigns, None, false, 1200.0)
            .expect("the Library is loaded");
        let title = list.heading.map(|heading| match heading {
            ListHeading::Count(title) => title,
            ListHeading::Searching => panic!("the search did not settle"),
        });
        (title, list.rows)
    })
}

#[test]
fn creature_filter() {
    let mut shell = Shell::new("creature-filter", Seed::Empty);
    library(&mut shell);
    shell.click("Creatures");
    assert_eq!(list_heading(&mut shell), (None, 336));
    shell.click_through(&["Filter creatures", "Habitat"]);
    shell.screen_reader();
    assert_eq!(shell.accessible("Button", "Habitat")["expanded"], true);
    scroll_over(&mut shell, "Filter Habitat: Any", px(-400.0));
    shell.click("Filter Habitat: Underdark");
    scroll_over(&mut shell, "Filter Habitat: Underdark", px(400.0));
    shell.click("Habitat (1)");
    assert_eq!(shell.accessible("Button", "Habitat (1)")["expanded"], false);
    assert!(!shell.has_target("Filter Habitat: Underdark"));
    shell.click_through(&["Type", "Filter Type: Aberration"]);
    shell.capture("creature-filter__00-menu-open__1200x800");
    shell.click("Filter creatures");
    shell.expect_no_target("Filter Habitat: Underdark", "the menu closed");
    assert!(shell.has_target("Remove filter Habitat: Underdark"));
    assert!(shell.has_target("Remove filter Type: Aberration"));
    shell.expect_bounds("Clear filters", "two values chosen");
    assert_eq!(list_heading(&mut shell), (Some("Matches"), 9));
    shell.capture("creature-filter__01-underdark-aberrations__1200x800");

    shell.click("Aboleth · Creature · CR 10");
    let before = shell.read_app(|app| app.library.filter());
    shell.press("ctrl-k");
    shell.expect_index();
    shell.type_text("Wolf");
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Wolf"));
    shell.click("Open in Library");
    assert!(!shell.lookup_open());
    shell.expect_library_entry("Wolf");
    assert_eq!(shell.read_app(|app| app.library.filter()), before);
    assert_eq!(list_heading(&mut shell), (Some("Matches"), 9));
    assert!(shell.has_target("Remove filter Type: Aberration"));
    shell.expect_words("“Wolf” is outside these results.");
    shell.capture("creature-filter__01b-open-wolf__1200x800");
    reload(&mut shell);
    shell.expect_entry_after("Wolf", "a reload keeps the linked exception");
    shell.press("alt-left");
    shell.expect_library_entry("Aboleth");
    assert_eq!(shell.read_app(|app| app.library.filter()), before);
    shell.press("alt-right");
    shell.expect_library_entry("Wolf");
    assert_eq!(shell.read_app(|app| app.library.filter()), before);
    shell.press("alt-left");
    assert_eq!(list_heading(&mut shell), (Some("Matches"), 9));

    search(&mut shell, "Aboleth");
    shell.press("ctrl-k ctrl-a");
    shell.type_text("Fireball");
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Fireball"));
    shell.click("Open in Library");
    shell.expect_library_entry("Fireball");
    assert_eq!(shell.library_search(), "Aboleth");
    assert_eq!(
        shell.read_app(|app| app.library.section()),
        crate::library::model::Section::Creatures
    );
    assert_eq!(shell.read_app(|app| app.library.filter()), before);
    shell.expect_words("“Fireball” is outside these results.");
    shell.click("id:library-search-clear");

    shell.click("Remove filter Type: Aberration");
    assert!(!shell.has_target("Remove filter Type: Aberration"));
    shell.expect_no_target("Clear filters", "one value chosen");
    let underdark = list_heading(&mut shell).1;
    assert!(
        underdark > 9,
        "more Underdark creatures than aberrations: {underdark}"
    );
    shell.click("Remove filter Habitat: Underdark");
    assert_eq!(list_heading(&mut shell), (None, 336));

    shell.click("Filter creatures");
    shell.expect_bounds("Filter Type: Aberration", "Type is still open");
    shell.click("Challenge");
    assert!(shell.has_target("Lowest CR 17"));
    shell.press("escape");
    assert!(
        !shell.has_target("Lowest CR 17") && shell.has_target("Filter Type: Aberration"),
        "the first Escape closes Challenge only"
    );
    shell.press("escape");
    assert!(
        !shell.has_target("Filter Type: Aberration") && shell.has_target("Habitat"),
        "the second Escape closes Type, and the menu stays"
    );
    shell.press("escape");
    shell.expect_no_target("Habitat", "the third closes the menu");

    shell.click_through(&["Filter creatures", "Challenge", "Lowest CR 17"]);
    assert!(shell.has_target("Remove filter CR 17 or more"));
    shell.click("Lowest CR 17");
    assert!(!shell.has_target("Remove filter CR 17 or more"));
    shell.click_through(&["Lowest CR 17", "Highest CR 20"]);
    assert!(shell.has_target("Remove filter CR 17 to 20"));
    shell.click_through(&[
        "Challenge (1)",
        "Type",
        "Filter Type: Dragon",
        "Filter creatures",
    ]);
    assert!(shell.has_target("Remove filter Type: Dragon"));

    shell.click("Spells");
    assert_eq!(
        list_heading(&mut shell).0,
        None,
        "the creatures' filter does not filter spells"
    );
    assert!(!shell.has_target("Remove filter Type: Dragon"));
    shell.click("Filter spells");
    assert!(
        !shell.has_target("Habitat") && !shell.has_target("Rarity"),
        "the spells' menu has only spell facts: {:?}",
        crate::gui::kit::probe::names()
    );
    shell.click_through(&[
        "Level",
        "Filter Level: 3",
        "Level (1)",
        "Class",
        "Filter Class: Ranger",
    ]);
    shell.capture("creature-filter__03-spells__1200x800");
    shell.expect_words("Counts include all entries in the selected sources.");
    shell.click_through(&["Filter spells", "Remove filter Class: Ranger", "Items"]);
    shell.click_through(&[
        "Filter items",
        "Rarity",
        "Filter Rarity: Legendary",
        "Filter items",
    ]);
    shell.click("Creatures");
    assert!(shell.has_target("Remove filter Type: Dragon"));
    assert!(!shell.has_target("Remove filter Level: 3"));
    shell.click("Clear filters");
    assert!(shell.read_app(|app| app.library.filter().is_empty()));
    assert_eq!(list_heading(&mut shell), (None, 336));

    shell.type_in("id:library-search", "immune:fire cr:17+");
    assert!(shell.has_target("Filter entries"));
    assert!(!shell.has_target("Remove filter Rarity: Legendary"));
    assert_eq!(list_heading(&mut shell), (Some("Search results"), 8));
    shell.capture("creature-filter__02-search-terms__1200x800");
    shell.press("escape");
    assert_eq!(list_heading(&mut shell), (None, 336), "Escape gets out");

    shell.click("Items");
    assert!(shell.has_target("Remove filter Rarity: Legendary"));
    shell.click("Spells");
    assert!(shell.has_target("Remove filter Level: 3"));
    assert!(!shell.has_target("Remove filter Class: Ranger"));
    shell.type_in("id:library-search", "wizard");
    assert!(shell.has_target("Remove filter Level: 3"));
    assert!(!shell.has_target("Remove filter Rarity: Legendary"));
    shell.update_app(|app| {
        let mut filter = app.library.filter();
        filter.toggle(
            splat_content::content::creature_filter::Facet::Rarity,
            "Legendary",
        );
        app.library.set_filter(filter);
    });
    assert!(shell.has_text(|text| text
        == "These filters are for spells and items, and no entry is both. Remove a filter."));
    shell.expect_no_target(
        "Search all sources",
        "a wider scope cannot satisfy two kinds",
    );
    shell.expect_unclipped("Keep only spell filters");
    shell.click("Keep only spell filters");
    assert!(
        list_heading(&mut shell).1 > 0 && shell.library_search() == "wizard",
        "choosing one kind keeps the search and finds spells"
    );

    let mut campaign = Shell::new("creature-filter", Seed::Campaign);
    library(&mut campaign);
    scope(&mut campaign, "Available here");
    campaign.click("Creatures");
    campaign.click("Filter creatures");
    campaign.click("Habitat");
    assert!(campaign.bounds("Filter Habitat: Any").is_some());
    campaign.click("Filter creatures");
    scope(&mut campaign, "Ashen Marches");
    if campaign.bounds("Filter creatures").is_none() {
        campaign.click("Creatures");
    }
    campaign.click("Filter creatures");
    assert!(
        campaign.bounds("Habitat").is_none() && campaign.bounds("Type").is_some(),
        "the package's creatures have no habitat: {:?}",
        crate::gui::kit::probe::names()
    );
    campaign.press("escape");
    assert!(
        campaign.bounds("Type").is_none(),
        "one Escape closes the menu"
    );
    scope(&mut campaign, "Available here");
    if campaign.bounds("Filter creatures").is_none() {
        campaign.click("Creatures");
    }
    campaign.click("Filter creatures");
    assert!(
        campaign.bounds("Filter Habitat: Any").is_some(),
        "Habitat is still open where the creatures have it"
    );
    campaign.click("Filter creatures");

    search(&mut campaign, "fireball");
    campaign.update_app(|app| {
        let mut filter = app.library.filter();
        filter.toggle(
            splat_content::content::creature_filter::Facet::SpellLevel,
            "3",
        );
        app.library.set_filter(filter);
    });
    assert!(campaign.has_text(|words| words.contains("These filters are for spells.")));
    campaign.expect_no_target(
        "Search all sources",
        "changing the source cannot change the section",
    );
    campaign.click("Search all kinds");
    assert_eq!(campaign.library_search(), "fireball");
    assert!(campaign.has_target("Remove filter Level: 3"));
    assert!(list_heading(&mut campaign).1 > 0);
    campaign.click("id:library-search-clear");

    let spells = campaign.campaign().path.join("Spells");
    std::fs::create_dir_all(&spells).unwrap();
    let long = "Ancient Order Of The Keepers Of The Seven Hidden Gates";
    for n in 0..40 {
        let class = if n == 0 {
            long.to_owned()
        } else {
            format!("Order {n:02}")
        };
        let text = format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: spell\nsplat_name: Ward {n:02}\n---\n\
             # Ward {n:02}\n\n## Spell\n\n| Field | Value |\n| --- | --- |\n| Level | 1 |\n\
             | School | Abjuration |\n| Classes | {class} |\n| Casting Time | Action |\n\
             | Range | Self |\n| Components | V |\n| Duration | Instantaneous |\n\
             | Ritual | No |\n| Concentration | No |\n",
            crate::hermetic::new_uuid()
        );
        std::fs::write(spells.join(format!("Ward {n:02}.md")), text).unwrap();
    }
    reload(&mut campaign);
    scope(&mut campaign, "All sources");
    campaign.click("Spells");
    campaign.click("Filter spells");
    campaign.click("Class");
    let built = crate::gui::kit::probe::names()
        .into_iter()
        .filter(|name| name.starts_with("Filter Class: "))
        .count();
    assert!(
        (10..40).contains(&built),
        "48 classes, and only the rows in view are built: {built}"
    );
    campaign.capture("creature-filter__04-long-classes__1200x800");
    let name = format!("Filter Class: {long}");
    let choice = campaign.expect_unclipped(&name);
    let count = campaign.expect_bounds(&format!("Count for {long}"), "the class count");
    assert!(
        count.right() <= choice.right() - crate::gui::theme::XS,
        "the class count {count:?} must stay inside its row {choice:?}"
    );
    campaign.screen_reader();
    assert_eq!(
        campaign.accessible("CheckBox", &name)["description"],
        format!("{long} (1)"),
        "the hint keeps the full class name and count"
    );
    let sorted = || crate::library::index::CHOICES_SORTED.get();
    let before = sorted();
    campaign.update(|_, _, cx| cx.notify());
    assert_eq!(
        sorted(),
        before,
        "an unchanged frame shares the menu's choices"
    );
    campaign.click("Filter spells");
    scope(&mut campaign, "Ashen Marches");
    campaign.click("Creatures");
    campaign.update_app(|app| {
        let mut filter = app.library.filter();
        filter.challenge = (Some(17.), None);
        app.library.set_filter(filter);
    });
    let before = campaign.read_app(|app| app.library.filter());
    campaign.click("Search all sources");
    assert_eq!(before, campaign.read_app(|app| app.library.filter()));
    assert!(campaign.has_target("Remove filter CR 17 or more"));
    assert!(list_heading(&mut campaign).1 > 0);
    campaign.update_app(|app| {
        app.library
            .choose_section(crate::library::model::Section::All, None);
        let mut filter = app.library.filter();
        filter.toggle(
            splat_content::content::creature_filter::Facet::SpellLevel,
            "3",
        );
        app.library.set_filter(filter);
    });
    let before = campaign.read_app(|app| app.library.filter());
    assert!(!before.is_empty());
    campaign.type_in("id:library-new", "Glass Hound");
    campaign.click("Create entry");
    loaded(&mut campaign);
    campaign.expect_library_entry("Glass Hound");
    assert!(campaign.library_source_open());
    assert_eq!(before, campaign.read_app(|app| app.library.filter()));
    campaign.press("alt-left");
    assert_eq!(before, campaign.read_app(|app| app.library.filter()));
}

#[test]
fn reader_tables_in_library() {
    const TABLE: &str = "| Level | Proficiency Bonus | Features | Cantrips | Prepared Spells | 1st | 2nd | 3rd | 4th | 5th | 6th | 7th | 8th | 9th |\n\
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |\n\
| 5 | +3 | Memorize Spell | 4 | 9 | 4 | 3 | 2 | 0 | 0 | 0 | 0 | 0 | Ninth-slot |\n\n\
The table leaves this note readable.\n\n\
Read the row for your class level. A slot is spent when you cast a spell of that level or higher, and every slot comes back when you finish a Long Rest, so plan the hardest fights of the day around the slots you still have.\n\n\
| Rest | Slots regained |\n| --- | --- |\n| Long | All |\n";
    for (w, h, scrolls) in [
        (1200.0, 800.0, true),
        (960.0, 640.0, true),
        (960.0, 1080.0, true),
        (1920.0, 1080.0, false),
        (1920.0, 2160.0, false),
        (3840.0, 2160.0, false),
    ] {
        let mut shell = Shell::sized("reader-tables", Seed::Campaign, w, h);
        let name = format!("reader-tables__01-wide-table-in-library__{w}x{h}");
        library(&mut shell);
        shell.type_in("id:library-new", "Spell Progression");
        shell.click_through(&["Kind of entry", "Rule"]);
        let list_left = shell.expect_unclipped("Search the Library").left();
        shell.capture(&format!("reader-tables__00-new-entry__{w}x{h}"));
        shell.click("Create entry");
        loaded(&mut shell);
        shell.expect_library_entry("Spell Progression");
        shell.expect_target(
            "Spell Progression · Rule · Campaign",
            &format!("{name}: the new entry's row is in view"),
        );
        shell.click("Markdown editor");
        shell.press("ctrl-end");
        shell.insert_text(TABLE);
        shell.click("id:library-save");
        loaded(&mut shell);
        shell.click("Read");
        assert!(!shell.library_dirty(), "{name}: saved");
        assert_eq!(
            shell.expect_unclipped("Search the Library").left(),
            list_left,
            "{name}: a wide table leaves the list in place"
        );
        let file = shell.read_app(|app| {
            app.campaigns
                .active_campaign()
                .expect("the campaign")
                .path
                .join("Rules/Spell Progression.md")
        });
        let text = std::fs::read_to_string(&file).expect("the rule in the campaign");
        assert!(
            text.contains("Describe when and how this rule applies.")
                && text.contains("Ninth-slot"),
            "{name}: the template's words, then the table: {text}"
        );
        shell.expect_bounds(
            "Edit in Obsidian",
            &format!("{name}: the campaign's own entry is open"),
        );
        assert_eq!(
            shell.has_target("More columns: scroll sideways or use Shift+wheel."),
            scrolls,
            "{name}: a table scrolls sideways only where it does not fit"
        );
        if !scrolls {
            let tables = crate::gui::kit::probe::find_all(crate::gui::kit::markdown::TABLE);
            let measure = crate::gui::theme::READER_MEASURE;
            assert_eq!(tables.len(), 2, "{name}: wide and short tables in view");
            assert!(
                tables[0].size.width > measure && tables[1].size.width <= measure,
                "{name}: only the progression table goes beyond the text: {tables:?}"
            );
        }
        shell.capture(&name);
    }
}

fn duplicate_entry() -> crate::design::outcome::Sentence {
    crate::design::outcome::Fault::cause(&crate::world::DuplicateIdentity(
        crate::world::IdentityNoun::Entry,
    ))
}

fn shown(shell: &mut Shell, words: &str) -> bool {
    shell.has_text(|text| text.contains(words))
}

fn reader_shows(shell: &mut Shell, words: &str) -> bool {
    let reader = shell.expect_bounds("Read", "the reader's Read tab").left() - px(4.0);
    shell
        .texts()
        .iter()
        .any(|(text, seen)| text.contains(words) && seen.left() >= reader)
}

fn inked(
    picture: &image::RgbaImage,
    bounds: gpui::Bounds<gpui::Pixels>,
    width: gpui::Pixels,
) -> bool {
    let scale = picture.width() as f32 / f32::from(width);
    let at = |value: gpui::Pixels| (f32::from(value) * scale) as u32;
    let mut counts: std::collections::HashMap<[u8; 4], usize> = std::collections::HashMap::new();
    let (left, top) = (at(bounds.left()), at(bounds.top()));
    let (right, bottom) = (
        at(bounds.right()).min(picture.width()),
        at(bounds.bottom()).min(picture.height()),
    );
    for y in top..bottom {
        for x in left..right {
            *counts.entry(picture.get_pixel(x, y).0).or_default() += 1;
        }
    }
    let Some((background, _)) = counts.iter().max_by_key(|(_, count)| **count) else {
        return false;
    };
    counts.keys().any(|pixel| {
        pixel
            .iter()
            .zip(background)
            .take(3)
            .map(|(a, b)| a.abs_diff(*b) as u32)
            .sum::<u32>()
            > 90
    })
}

fn names_starting(start: &str) -> Vec<String> {
    crate::gui::kit::probe::names()
        .into_iter()
        .filter(|name| name.starts_with(start))
        .collect()
}

#[test]
fn package_about() {
    let mut shell = Shell::new("package-about", Seed::Campaign);
    library(&mut shell);
    scope(&mut shell, "Ashen Marches");
    shell.click("About Ashen Marches");
    shell.expect_library_entry("Ashen Marches");
    shell.capture("package-about__01-package-about__1200x800");
    let reads = crate::library::CHOICE_READS.get();
    shell.frame_cost(3);
    assert_eq!(
        crate::library::CHOICE_READS.get(),
        reads,
        "redrawing About reads no entry choices"
    );
    let other = package_folder(&mut shell).with_file_name("other");
    let module = crate::library::create_module(&other, "Other rules", "other_rules").unwrap();
    shell.update_app(move |app| app.campaigns.register_module(module).unwrap());
    loaded(&mut shell);
    shell.expect_target(
        "Use whole package now",
        "the first package is only partly chosen",
    );
    scope(&mut shell, "Other rules");
    assert!(
        open_name(&mut shell).is_none() && !shell.has_target("Use whole package now"),
        "leaving the package closes About and its choice"
    );
    scope(&mut shell, "Ashen Marches");
    shell.click("About Ashen Marches");
    let campaign_file = shell.campaign().path.join("Campaign.md");
    let partial = std::fs::read(&campaign_file).unwrap();
    shell.expect_contains("includes future additions.");
    shell.click("Use whole package now");
    loaded(&mut shell);
    shell.expect_target(
        "Undo package choice",
        "Use whole package now offers its Undo",
    );
    shell.expect_contains("Whole package, including future additions");
    shell.expect_no_target(
        "Use whole package now",
        "the whole package is already chosen",
    );
    shell.capture("package-about__02-package-every-entry-used__1200x800");
    shell.update_app(move |app| {
        let id = app.campaigns.modules()[0].id;
        app.library.open_new_entry();
        app.library
            .set_new_place(crate::library::OwnerKey::Package(id));
        let view = app.library.new_entry_view(&app.campaigns).unwrap();
        assert!(
            view.use_box.is_none(),
            "the campaign includes future entries"
        );
        let whole = std::fs::read(&campaign_file).unwrap();
        assert_ne!(partial, whole);
        app.library.set_new_name("Ash Drake");
        std::fs::write(&campaign_file, &partial).unwrap();
        app.library.create_entry(&app.campaigns);
        assert!(
            !app.campaigns.modules()[0]
                .path
                .join("Creatures/Ash Drake.md")
                .exists()
        );
        assert_eq!(std::fs::read(&campaign_file).unwrap(), partial);
        assert_eq!(
            app.library.new_entry_view(&app.campaigns).unwrap().name,
            "Ash Drake"
        );
        std::fs::write(&campaign_file, whole).unwrap();
        app.library.close_new_entry();
    });
    shell.click("Undo package choice");
    loaded(&mut shell);
    assert!(!shell.has_target("Undo package choice"));
    let folder = package_folder(&mut shell);
    shell.click("Edit Markdown");
    let original = shell.library_draft();
    let renamed = crate::content_workspace::patch_fields(
        &original,
        &[("splat_name", Some("Emberfall Watch".into()))],
    )
    .unwrap();
    let edited = format!("{renamed}\nA package for the watch at Emberfall.\n");
    shell.update_app(move |app| app.library.edit_draft(&edited));
    scope(&mut shell, "Other rules");
    assert!(
        shell.library_dirty()
            && shell.has_text(|words| words.contains("Ashen Marches · Package draft"))
    );
    shell.expect_no_target(
        "Use whole package now",
        "the package draft belongs to the previous scope",
    );
    scope(&mut shell, "Ashen Marches");
    let about = shell.bounds("id:library-about").expect("the About row");
    let marks = crate::gui::kit::probe::find_all("Unsaved");
    assert!(
        marks.iter().any(|mark| about.contains(&mark.center())),
        "the About row has the mark: {marks:?}"
    );
    shell.expect_no_target(
        "id:library-reader-unsaved",
        "the toolbar has no second mark",
    );
    assert!(shell.has_text(|text| text == "Unsaved"));
    shell.click("id:library-save");
    loaded(&mut shell);
    assert!(
        crate::gui::kit::probe::find_all("Unsaved").is_empty(),
        "Save clears the mark"
    );
    shell.click("Read");
    let path = folder.join("Package.md");
    let manifest = std::fs::read_to_string(&path).unwrap();
    assert!(
        manifest.contains("splat_name: Emberfall Watch")
            && manifest.contains("A package for the watch at Emberfall."),
        "the About is saved"
    );
    assert!(!shell.library_dirty());
    shell.expect_bounds(
        "Use Emberfall Watch",
        "the first heading still says the old name, and its fix is offered",
    );
    shell.capture("package-about__04-package-about-edited__1200x800");
    shell.click("Campaign");
    shell.expect_campaign_content();
    assert!(
        shell.read_app(|app| app
            .campaign_content
            .package_rows(&app.campaigns)
            .iter()
            .any(|row| row.name == "Emberfall Watch")),
        "the campaign lists the renamed package"
    );
    let list_edge = shell
        .expect_bounds(
            "Resize campaign packages column",
            "the package list's splitter",
        )
        .left();
    assert!(
        shell
            .texts()
            .iter()
            .any(|(text, seen)| text == "Emberfall Watch" && seen.right() <= list_edge),
        "the package list lays out the package's new name"
    );
    shell.capture("package-about__05-renamed-package-in-campaign__1200x800");
    let broken = manifest.replace("splat_kind: package", "splat_kind: [");
    std::fs::write(&path, &broken).unwrap();
    shell.click("Reload from disk");
    shell.expect_campaign_content();
    shell.click("Replace with a basic Package.md");
    shell.expect_campaign_content();
    shell.expect_target("Undo write Package.md", "missing action");
    assert_ne!(std::fs::read_to_string(&path).unwrap(), broken);
    assert_eq!(
        crate::library::local_module(&folder).unwrap().name,
        "Emberfall Watch",
        "the folder still has exactly one manifest"
    );
    assert!(
        shell.has_text(|text| text.starts_with("Emberfall Watch: Package.md was written again.")),
        "the campaign lays out the write's result"
    );
    shell.capture("package-about__06-manifest-replaced-in-campaign__1200x800");
    shell.click("Undo write Package.md");
    shell.expect_campaign_content();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
    shell.click("Open in Library");
    loaded(&mut shell);
    shell.click("Replace with a basic Package.md");
    loaded(&mut shell);
    shell.expect_target("Undo write Package.md", "missing action");
    assert_ne!(std::fs::read_to_string(&path).unwrap(), broken);
    assert!(
        reader_shows(&mut shell, "Package.md was written again."),
        "the Library lays out the write's result"
    );
    shell.capture("package-about__07-manifest-replaced-in-library__1200x800");
    if !shell.library_source_open() {
        shell.click("Edit Markdown");
    }
    let written = shell.library_draft();
    let invalid = written.replacen("splat_kind: package", "splat_kind: [", 1);
    shell.update_app(move |app| app.library.edit_draft(&invalid));
    assert!(shell.library_dirty());
    assert!(shell.has_target("Undo write Package.md"));
    let editor = shell.expect_unclipped("Markdown editor");
    let seen = |shell: &mut Shell, words: &str| shell.text_bounds(|text| text == words);
    let written = seen(
        &mut shell,
        "Package.md was written again. It now has the package’s name and ID in the current format. Undo puts your old text back.",
    );
    let refusal = seen(&mut shell, "Line 4 opens a list with [ that never closes.");
    assert!(
        written
            .zip(refusal)
            .is_some_and(|(written, refusal)| refusal.bottom() <= editor.top()
                && editor.bottom() <= written.top()),
        "the refusal and the write's result surround the editor: {written:?} {refusal:?} {editor:?}"
    );
    shell.capture("package-about__08-manifest-draft-error-and-undo__1200x800");
    shell.click("Discard");
    assert!(!shell.library_dirty());
    let undos = names_starting("Undo");
    assert!(
        undos.iter().any(|name| name == "Undo write Package.md")
            && undos.iter().any(|name| name.starts_with("Undo discard")),
        "{undos:?}"
    );
    shell.capture("package-about__09-manifest-footer-two-undo-results__1200x800");
}

#[test]
fn package_rename() {
    let mut shell = Shell::new("package-rename", Seed::Campaign);
    let package = package_folder(&mut shell);
    let (entries, _) = splat::content::read_directory(&package).unwrap();
    let target = entries.iter().find(|e| e.name == "Ashfall").unwrap();
    let path = package.join("Rules/Ash Exposure.md");
    let original = std::fs::read_to_string(&path).unwrap() + "\nSee [[Cinder Wolf]].\n";
    let reading = serde_yaml_ng::to_value(serde_json::json!({
        "title": "Ash Exposure",
        "summary": "The watch knows this spell.",
        "related": { target.id.to_string(): "Read the watch spell" }
    }))
    .unwrap();
    std::fs::write(
        &path,
        crate::content_workspace::patch_fields(&original, &[("splat_reading", Some(reading))])
            .unwrap(),
    )
    .unwrap();
    library(&mut shell);
    scope(&mut shell, "Ashen Marches");
    open_row(&mut shell, "Ash Exposure · ");
    shell.expect_target("Read the watch spell", "the reading's link shows");
    shell.capture("package-rename__01-before-linked-entry-rename__1200x800");
    let old_path = package.join(&target.path);
    let renamed = crate::content_workspace::patch_fields(
        &std::fs::read_to_string(&old_path).unwrap(),
        &[("splat_name", Some("Watch Ashfall".into()))],
    )
    .unwrap();
    std::fs::write(package.join("Spells/Watch Ashfall.md"), renamed).unwrap();
    std::fs::remove_file(old_path).unwrap();
    reload(&mut shell);
    shell.click("Read the watch spell");
    shell.expect_library_entry("Watch Ashfall");
    shell.expect_target("Use Watch Ashfall", "the heading's fix shows");
    shell.capture("package-rename__02-linked-entry-renamed-on-disk__1200x800");
    shell.click("Use Watch Ashfall");
    loaded(&mut shell);
    shell.expect_target("Undo heading change", "missing action");
    assert!(
        std::fs::read_to_string(package.join("Spells/Watch Ashfall.md"))
            .unwrap()
            .contains("# Watch Ashfall"),
        "the heading says the new name"
    );
    shell.capture("package-rename__03-renamed-entry-heading-fixed__1200x800");
    shell.click("Undo heading change");
    loaded(&mut shell);
    assert!(
        std::fs::read_to_string(package.join("Spells/Watch Ashfall.md"))
            .unwrap()
            .contains("# Ashfall")
    );
    shell.click("Use Watch Ashfall");
    loaded(&mut shell);
    shell.click_starting("All kinds ");
    search(&mut shell, "Cinder Wolf");
    open_row(&mut shell, "Cinder Wolf · ");
    shell.click("Edit Markdown");
    let draft = shell.library_draft();
    let typed = format!("{draft}\nHit Points 24 (4d8 + 4)\n");
    let edit = |shell: &mut Shell, words: &str| {
        let words = words.to_owned();
        shell.update_app(move |app| app.library.edit_draft(&words));
    };
    edit(&mut shell, &typed);
    assert!(
        reader_shows(
            &mut shell,
            "Hit Points line says 24; stat block says 22. The fight uses 22."
        ),
        "the stat warning: {:?}",
        names_starting("Use")
    );
    shell.click("Use 24");
    let fixed = shell.library_draft();
    assert_ne!(fixed, typed, "Use 24 changed the draft");
    assert!(
        fixed.contains("Hit Points 24 (4d8 + 4)"),
        "the typed line is kept"
    );
    assert!(
        reader_shows(&mut shell, "The stat block now says Hit Points 24.")
            && shell.has_target("Undo stat change"),
        "the result and its Undo: {:?}",
        names_starting("Undo")
    );
    shell.capture("package-rename__04-stat-fix-undo-message__1200x800");
    shell.click("Undo stat change");
    assert_eq!(shell.library_draft(), typed);
    let renamed =
        crate::content_workspace::patch_fields(&draft, &[("splat_name", Some("Ash Wolf".into()))])
            .unwrap()
            .replace("# Cinder Wolf", "# Ash Wolf");
    edit(&mut shell, &renamed);
    shell.click("id:library-save");
    loaded(&mut shell);
    shell.expect_target("Update 1 link", "missing action");
    let ash_exposure = std::fs::read_to_string(&path).unwrap();
    search(&mut shell, "Ash Exposure");
    open_row(&mut shell, "Ash Exposure · ");
    assert!(
        reader_shows(&mut shell, "The watch knows this spell.")
            && !shell.has_target("Update 1 link")
            && !reader_shows(&mut shell, "Change links from"),
        "another entry's reader does not show the rename's offer"
    );
    search(&mut shell, "Ash Wolf");
    open_row(&mut shell, "Ash Wolf · ");
    let offer = "Change links from “Cinder Wolf” to “Ash Wolf”.";
    assert!(
        reader_shows(&mut shell, offer) && shell.has_target("Update 1 link"),
        "the offer names both names, and its action the count"
    );
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        ash_exposure,
        "the offer writes nothing"
    );
    shell.capture("package-rename__05-renamed-creature-offers-link-update__1200x800");
    shell.click("Update 1 link");
    loaded(&mut shell);
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("[[Ash Wolf]]")
    );
    assert!(
        reader_shows(&mut shell, "Links now say “Ash Wolf”.")
            && shell.has_target("Undo link update")
            && !shell.has_target("Update 1 link")
            && !reader_shows(&mut shell, offer),
        "the result and its Undo replace the offer: {:?}",
        names_starting("U")
    );
    shell.capture("package-rename__06-renamed-creature-links-updated__1200x800");
    let (entries, _) = splat::content::read_directory(&package).unwrap();
    let file_of = |name: &str| {
        package.join(
            &entries
                .iter()
                .find(|entry| entry.name == name)
                .unwrap_or_else(|| panic!("the fixture's {name}"))
                .path,
        )
    };
    let wraith = file_of("Ash Wraith");
    let lantern_path = file_of("Veilglass Lantern");
    let wraith_before = std::fs::read_to_string(&wraith).unwrap();
    let lantern_before = std::fs::read_to_string(&lantern_path).unwrap();
    std::fs::write(
        &wraith,
        format!("{wraith_before}\nSee [[Veilglass Lantern]].\n"),
    )
    .unwrap();
    reload(&mut shell);
    search(&mut shell, "Veilglass Lantern");
    open_row(&mut shell, "Veilglass Lantern · ");
    assert!(
        !reader_shows(&mut shell, "Links now say") && !shell.has_target("Undo link update"),
        "A's result is not in B's reader"
    );
    shell.click("Edit Markdown");
    const LAMP: &str = "Veilglass Lamp";
    let lantern = shell.library_draft();
    let lamp =
        crate::content_workspace::patch_fields(&lantern, &[("splat_name", Some(LAMP.into()))])
            .unwrap()
            .replace("# Veilglass Lantern", &format!("# {LAMP}"));
    edit(&mut shell, &lamp);
    shell.click("id:library-save");
    loaded(&mut shell);
    assert!(
        reader_shows(
            &mut shell,
            &format!("Change links from “Veilglass Lantern” to “{LAMP}”.")
        ) && !reader_shows(&mut shell, "Links now say “Ash Wolf”"),
        "B's offer shows alone"
    );
    shell.click("Update 1 link");
    loaded(&mut shell);
    assert!(
        reader_shows(&mut shell, &format!("Links now say “{LAMP}”."))
            && !reader_shows(&mut shell, "Links now say “Ash Wolf”"),
        "B's result shows alone"
    );
    assert!(
        std::fs::read_to_string(&wraith)
            .unwrap()
            .contains(&format!("[[{LAMP}]]"))
    );
    search(&mut shell, "Ash Wolf");
    open_row(&mut shell, "Ash Wolf · ");
    assert!(
        reader_shows(&mut shell, "Links now say “Ash Wolf”.")
            && !reader_shows(&mut shell, "Veilglass"),
        "A's result is back in A's reader"
    );
    shell.click("Undo link update");
    loaded(&mut shell);
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("[[Cinder Wolf]]"),
        "Undo of A's update gives A its old link"
    );
    assert!(
        std::fs::read_to_string(&wraith)
            .unwrap()
            .contains(&format!("[[{LAMP}]]")),
        "and B keeps its update"
    );
    assert!(
        !reader_shows(&mut shell, "Links now say") && !shell.has_target("Undo link update"),
        "A's result and its Undo went"
    );
    assert!(
        reader_shows(&mut shell, offer) && shell.has_target("Update 1 link"),
        "A's offer comes back"
    );
    std::fs::write(&wraith, &wraith_before).unwrap();
    std::fs::write(&lantern_path, &lantern_before).unwrap();
    reload(&mut shell);
    let moved = package.with_file_name("watch-package");
    std::fs::rename(&package, &moved).unwrap();
    shell.click_through(&["Campaign", "id:campaign-tabs-Packages"]);
    shell.expect_campaign_content();
    shell.click("id:content-reload");
    shell.expect_campaign_content();
    let warning = "Ashen Marches moved from modules/ashen-marches/ to modules/watch-package/.";
    assert!(
        shown(&mut shell, warning)
            && shell.has_target("Use this folder")
            && shell.has_target("Find the folder…"),
        "the moved-folder warning and its ways on: {:?}",
        shell
            .visible_words()
            .filter(|text| text.contains("Ashen"))
            .collect::<Vec<_>>()
    );
    assert!(!shown(&mut shell, "Splat cannot find Ashen Marches"));
    shell.capture("package-rename__08-package-folder-moved-on-disk__1200x800");
    let check_users = |shell: &mut Shell| {
        shell.expect_no_target(
            "Open The Emberfall Marches",
            "Campaign.md is a selection record",
        );
        for name in ["Bridge Ambush", "Shrine of Cinders"] {
            shell.click(&format!("Open {name}"));
            shell.expect_index();
            assert_eq!(
                shell.lookup_entry_name().as_deref(),
                Some(name),
                "the warning opens its note"
            );
            shell.press("escape");
        }
    };
    check_users(&mut shell);
    shell.click("Remove from this campaign");
    shell.expect_campaign_content();
    check_users(&mut shell);
    shell.click("Undo remove Ashen Marches");
    shell.expect_campaign_content();
    let wrong = package.with_file_name("wrong-package");
    std::fs::create_dir(&wrong).unwrap();
    std::fs::write(
        wrong.join("Package.md"),
        crate::library::note_text("Wrong package", "package", Some("wrong")),
    )
    .unwrap();
    crate::hermetic::closed::next_folder(wrong);
    shell.click("Find the folder…");
    shell.expect_campaign_content();
    assert!(
        shown(
            &mut shell,
            "The folder wrong-package/ holds a different package. Choose the folder that holds Ashen Marches."
        ),
        "the refusal says why"
    );
    shell.capture("package-rename__09-package-wrong-folder-picked__1200x800");
    crate::hermetic::closed::next_folder(moved.clone());
    shell.click("Find the folder…");
    shell.expect_campaign_content();
    let undo = "Undo recover Ashen Marches in modules/watch-package/";
    assert!(
        shown(
            &mut shell,
            "Recovered “Ashen Marches” in modules/watch-package/."
        ) && shell.has_target(undo),
        "{:?}",
        names_starting("Undo")
    );
    assert_eq!(package_folder(&mut shell), moved);
    shell.capture("package-rename__10-package-correct-folder-picked__1200x800");
    shell.click(undo);
    shell.expect_campaign_content();
    shell.click("Use this folder");
    shell.expect_campaign_content();
    assert!(shell.has_target(undo));
    let package = moved;
    library(&mut shell);
    reload(&mut shell);
    search(&mut shell, "Ash Exposure");
    open_row(&mut shell, "Ash Exposure · ");
    shell.click("Read the watch spell");
    loaded(&mut shell);
    shell.expect_entry_after(
        "Watch Ashfall",
        "the link follows into the recovered folder",
    );
    shell.click_starting("All kinds ");
    search(&mut shell, "Ash Exposure");
    open_row(&mut shell, "Ash Exposure · ");
    shell.click("Edit Markdown");
    shell.update_app(|app| {
        let draft = format!("{}My moved draft.\n", app.library.draft_text());
        app.library.edit_draft(&draft);
    });
    let old = package.join("Rules/Ash Exposure.md");
    let moved = package.join("Moved/Ash Exposure.md");
    std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
    std::fs::rename(&old, &moved).unwrap();
    let outside = format!(
        "{}\nOutside change at the new path.\n",
        std::fs::read_to_string(&moved).unwrap()
    );
    std::fs::write(&moved, &outside).unwrap();
    shell.focus_window_again();
    loaded(&mut shell);
    let save_moved = "Save my draft to Moved/Ash Exposure.md";
    assert!(
        shell.has_target(save_moved) && shell.has_target("Use disk version"),
        "the two ways on: {:?}",
        names_starting("Save")
    );
    assert!(
        reader_shows(
            &mut shell,
            "This entry moved on disk. Saving your draft replaces the text in Moved/Ash Exposure.md."
        ),
        "the moved-file warning names the text that Save will replace"
    );
    shell.capture("package-rename__12-draft-file-moved-on-disk__1200x800");
    let before_save = std::fs::read_to_string(&moved).unwrap();
    assert_eq!(
        before_save, outside,
        "the move warning preserves the outside edit until Save"
    );
    shell.click_through(&[save_moved, "Replace file"]);
    loaded(&mut shell);
    assert!(!old.exists());
    let saved = std::fs::read_to_string(&moved).unwrap();
    assert!(saved.contains("My moved draft.") && saved != before_save);
    let id = crate::content_workspace::note_id(&saved).unwrap();
    let (entries, errors) = splat::content::read_directory(&package).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(entries.iter().filter(|entry| entry.id == id).count(), 1);
    assert!(!shell.library_dirty(), "saved");
    assert!(
        shell.read_app(|app| app
            .library
            .open_path()
            .is_some_and(|path| path == "Moved/Ash Exposure.md")),
        "the open entry is the moved file"
    );
    assert!(!shell.has_target("Undo save"));
    shell.capture("package-rename__13-draft-saved-at-moved-path__1200x800");
}

#[test]
fn package_delete_entry() {
    let mut shell = Shell::new("package-delete-entry", Seed::Campaign);
    let package = package_folder(&mut shell);
    let rules = package.join("Rules/Ash Exposure.md");
    let text = std::fs::read_to_string(&rules).unwrap();
    std::fs::write(&rules, format!("{text}\n\n[[Cinder Wolf]]\n")).unwrap();
    library(&mut shell);
    search(&mut shell, "Ash Exposure");
    open_row(&mut shell, "Ash Exposure · ");
    shell.expect_library_entry("Ash Exposure");
    shell.capture("package-delete-entry__01-package-entry-before-delete__1200x800");
    std::fs::remove_file(package.join("Creatures/Cinder Wolf.md")).unwrap();
    shell.focus_window_again();
    open_paused_encounter(&mut shell);
    let (rows, difficulty) = shell.update(|root, _, _| {
        let ctx = root.ctx.clone();
        let roster = root
            .app
            .encounters
            .roster_view(&ctx, &root.app.party, true)
            .expect("the roster");
        let rows: Vec<_> = roster
            .rows
            .iter()
            .filter(|row| row.name.contains("Cinder Wolf"))
            .map(|row| (row.missing.is_some(), row.edit_word))
            .collect();
        let difficulty: Vec<_> = roster.difficulty.into_iter().map(|(w, _)| w).collect();
        (rows, difficulty.join(" "))
    });
    assert_eq!(
        rows,
        vec![(true, "Replace…"); 2],
        "both Cinder Wolf rows say the creature is missing and offer Replace…"
    );
    assert_eq!(
        difficulty, "XP 200 · 2 creatures have unknown XP",
        "difficulty keeps the known XP and counts both missing wolves"
    );
    shell.settle();
    let menus: Vec<_> = crate::gui::kit::probe::names()
        .into_iter()
        .filter(|name| name.starts_with("id:roster-menu:") && name.ends_with("-button"))
        .filter_map(|name| shell.bounds(&name))
        .collect();
    assert!(
        menus.len() > 2 && menus.iter().all(|menu| menu.left() == menus[0].left()),
        "one column of ⋯: {menus:?}"
    );
    shell.capture("package-delete-entry__02-deleted-package-entry-in-encounter__1200x800");
    let footer = |shell: &mut Shell| {
        shell.update_app(|app| {
            let path = app.campaigns.active_campaign().unwrap().path;
            app.encounters
                .editor_footer(&crate::design::outcome::PaneFrame::new(), &path)
                .into_iter()
                .map(|line| line.words)
                .collect::<Vec<_>>()
        })
    };
    let runs = shell.read_app(|app| app.encounters.run().map(|run| run.id));
    shell.click("Start another fight");
    assert_eq!(
        shell.read_app(|app| app.encounters.run().map(|run| run.id)),
        runs,
        "no fight started"
    );
    let words = footer(&mut shell);
    let next_act = "No fight started from Bridge Ambush. The creature of the 2 Cinder Wolf rows was deleted. Choose replacements first.";
    assert!(
        shell.texts().iter().any(|(text, _)| text == next_act),
        "the editor lays out the refusal"
    );
    assert_eq!(
        words
            .iter()
            .filter(|words| words.contains("Choose replacement"))
            .collect::<Vec<_>>(),
        vec![next_act],
        "{words:?}"
    );
    shell.expect_unclipped("Replace missing creature");
    shell.capture("package-delete-entry__03-deleted-package-blocks-new-fight__1200x800");
    library(&mut shell);
    search(&mut shell, "Ash Exposure");
    open_row(&mut shell, "Ash Exposure · ");
    assert!(
        shell.read_app(|app| app.lookup.index().expect("the index").wiki_link(
            "Cinder Wolf",
            false,
            None
        ) == crate::lookup::WikiLink::Link {
            destination: "splat-missing:Cinder Wolf".into(),
            words: "Cinder Wolf".into(),
        }),
        "the deleted creature's link does not work"
    );
    assert!(
        shell
            .texts()
            .iter()
            .any(|(text, _)| *text == format!("{} Cinder Wolf", crate::design::icons::WARN)),
        "the reader lays out the missing-link mark and the deleted creature's words in view: {:?}",
        shell
            .visible_words()
            .filter(|text| text.contains("Wolf"))
            .collect::<Vec<_>>()
    );
    shell.capture("package-delete-entry__04-deleted-package-entry-reader-link__1200x800");
    shell.click("id:nav-Encounters");
    shell.click_through(&["id:roster-edit:actor_wolf_1", "Replacement creature"]);
    shell.type_text("Guard");
    shell.expect_bounds("Use Guard", "the picker offers Guard");
    shell.capture("package-delete-entry__05-deleted-package-entry-choose-replacement__1200x800");
    shell.click("Use Guard");
    assert!(
        shell.read_app(|app| app.encounters.draft_dirty()),
        "the draft changed"
    );
    let words = footer(&mut shell);
    assert!(
        words
            .iter()
            .any(|words| words.contains("rows replaced with Guard")),
        "{words:?}"
    );
    assert!(
        shell.has_text(|text| text.contains("rows replaced with Guard")),
        "the editor lays out the replacement's result"
    );
    assert!(!names_starting("Undo replace").is_empty());
    shell.capture("package-delete-entry__06-deleted-package-entry-replaced__1200x800");
    let undo = names_starting("Undo replace").remove(0);
    shell.click(&undo);
    assert!(
        !shell.read_app(|app| app.encounters.draft_dirty()),
        "Undo before Save is clean"
    );
    shell.click_through(&["id:roster-edit:actor_wolf_1", "Replacement creature"]);
    shell.type_text("Guard");
    shell.click_through(&["Use Guard", "Save and start another fight"]);
    assert!(
        shell.read_app(|app| app.encounters.run().map(|run| run.id)) != runs,
        "the new fight opened"
    );
    shell.expect_target("Start round 1", "missing action");
    shell.capture("package-delete-entry__08-replacement-starts-another-fight__1200x800");
    shell.click("Close fight");
    let append = |shell: &mut Shell, words: &'static str| {
        shell.update_app(move |app| {
            let draft = format!("{}{words}", app.library.draft_text());
            app.library.edit_draft(&draft);
        });
    };
    library(&mut shell);
    search(&mut shell, "Ash Exposure");
    open_row(&mut shell, "Ash Exposure · ");
    shell.click("Edit Markdown");
    append(&mut shell, "The draft survives a deleted file.\n");
    std::fs::write(&rules, [0xff]).unwrap();
    shell.focus_window_again();
    loaded(&mut shell);
    shell.expect_unclipped("Try again");
    shell.click("Copy my draft");
    assert_eq!(shell.clipboard_text(), Some(shell.library_draft()));
    assert_eq!(std::fs::read(&rules).unwrap(), [0xff]);
    std::fs::remove_file(&rules).unwrap();
    shell.focus_window_again();
    loaded(&mut shell);
    assert!(
        shell.has_target("Save my draft again") && shell.has_target("Close entry and lose draft"),
        "{:?}",
        names_starting("Save")
    );
    shell.capture("package-delete-entry__09-draft-file-deleted-on-disk__1200x800");
    shell.update(|_, _, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("Old clipboard".into()));
    });
    shell.click("Copy my draft");
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some(shell.library_draft().as_str())
    );
    assert!(!rules.exists());
    shell.click("Save my draft again");
    loaded(&mut shell);
    assert!(
        std::fs::read_to_string(&rules)
            .unwrap()
            .contains("The draft survives a deleted file.")
    );
    assert!(!shell.library_dirty());
    shell.capture("package-delete-entry__10-deleted-draft-file-saved__1200x800");
    shell.click_through(&["Read", "Edit Markdown"]);
    append(&mut shell, "A draft to let go.\n");
    let saved = std::fs::read_to_string(&rules).unwrap();
    let id = crate::content_workspace::note_id(&saved)
        .unwrap()
        .to_string();
    let second: String = saved
        .replace("Ash Exposure", "Ash Exposure Aftermath")
        .replace(&id, "4b1f7c2e-8d3a-4e6b-9f05-2c7d1a8e3b94")
        .lines()
        .filter(|line| !line.starts_with("splat_key:"))
        .map(|line| format!("{line}\n"))
        .collect();
    std::fs::write(
        shell.campaign().path.join("Ash Exposure Aftermath.md"),
        second,
    )
    .unwrap();
    std::fs::remove_file(&rules).unwrap();
    shell.focus_window_again();
    loaded(&mut shell);
    shell.click("Close entry and lose draft");
    loaded(&mut shell);
    shell.expect_entry_after(
        "Ash Exposure Aftermath",
        "the list opens the other match by itself",
    );
    assert_eq!(
        names_starting("Ash Exposure · "),
        Vec::<String>::new(),
        "the removed entry leaves the list"
    );
    let undo = names_starting("Undo close");
    shell.capture("package-delete-entry__11-deleted-draft-let-go__1200x800");
    shell.click(&undo[0]);
    loaded(&mut shell);
    assert!(shell.has_target("Close entry and lose draft"));
    assert!(
        shell.read_app(|app| app.library.draft_text().contains("A draft to let go.")),
        "Undo gives the draft back"
    );
    shell.capture("package-delete-entry__12-deleted-draft-restored__1200x800");
}

fn duplicate_wolf(package: &std::path::Path) -> String {
    let before = std::fs::read_to_string(package.join("Creatures/Cinder Wolf.md")).unwrap();
    let copy = before
        .replace("splat_name: Cinder Wolf", "splat_name: Cinder Wolf copy")
        .replace("max_hp: {value: 22}", "max_hp: {value: 44}")
        .replace("HP 22 (", "HP 44 (")
        .replace("| Hit Points | 22 (", "| Hit Points | 44 (");
    std::fs::write(package.join("Creatures/Cinder Wolf copy.md"), copy).unwrap();
    before
}

#[test]
fn duplicate_repair_layout() {
    let views = crate::gui::harness::layout(
        "library-duplicate-repair",
        Seed::Campaign,
        |shell| {
            duplicate_wolf(&package_folder(shell));
            library(shell);
            search(shell, "Cinder Wolf");
            open_row(shell, "Cinder Wolf · ");
            shell.click("Edit Markdown");
        },
        |shell| {
            let editor = shell.expect_unclipped("Markdown editor");
            let save = shell.expect_unclipped("id:library-save");
            let right = shell.size().width - crate::gui::theme::M;
            assert!(
                (right - save.right()).abs() <= px(2.) && (right - editor.right()).abs() <= px(2.),
                "Save and the source reach the right gutter at {right:?}: {save:?}, {editor:?}"
            );
            let first = shell.expect_unclipped("Make Cinder Wolf copy.md a separate entry");
            let second = shell.expect_unclipped("Make Cinder Wolf.md a separate entry");
            let help = shell
                .text_bounds(|s| s == "Bridge Ambush keeps Cinder Wolf.md.")
                .unwrap();
            assert!(
                editor.bottom() <= first.top()
                    && first.bottom() <= help.top()
                    && help.bottom() <= second.top()
            );
            editor.size
        },
    );
    let wider = views.desktop.width > views.narrow.width
        && views.desktop.width > views.compact.width
        && views.full_4k.width > views.tall.width;
    let taller = views.narrow.height > views.minimum.height
        && views.desktop.height > views.compact.height
        && views.tall.height > views.desktop.height
        && views.full_4k.height >= views.tall.height;
    assert!(
        wider && taller,
        "editor grows with width ({wider}) and height ({taller}): {views:?}"
    );
}

#[test]
fn package_duplicate_id() {
    let mut shell = Shell::new("package-duplicate-id", Seed::Campaign);
    let package = package_folder(&mut shell);
    let before = duplicate_wolf(&package);
    library(&mut shell);
    search(&mut shell, "Cinder Wolf");
    let rows = names_starting("Cinder Wolf");
    assert!(
        rows.iter()
            .filter(|row| row.contains("Same entry in two files"))
            .count()
            >= 2,
        "both rows name the duplicate: {rows:?}"
    );
    shell.capture("package-duplicate-id__01-duplicate-package-library-list__1200x800");
    shell.update_app(|app| app.check_files());
    shell.expect_index();
    loaded(&mut shell);
    search(&mut shell, "Cinder Wolf");
    for start in ["Cinder Wolf · ", "Cinder Wolf copy · "] {
        open_row(&mut shell, start);
        shell.update(|_, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(String::new()));
        });
        shell.press("ctrl-c");
        let link = shell.clipboard_text().unwrap_or_default();
        let link_seen = link.clone();
        let (row, resolved) = shell.update(move |root, _, _| {
            let keys = root
                .pages
                .library
                .entry_keys
                .clone()
                .expect("the list's keys");
            let at = keys.active(root).expect("the pressed row");
            let library = &root.app.library;
            let id = library
                .list_rows()
                .and_then(|rows| rows.id(at))
                .expect("its id");
            let (_, entry) = library.listed_note(&id).expect("its note");
            let row = entry.map(|file| file.path);
            let index = super::link_index(root).expect("the link index");
            let target = link
                .trim_start_matches("[[")
                .trim_end_matches("]]")
                .split('|')
                .next()
                .unwrap_or_default()
                .to_owned();
            let resolved = match index.resolve_link(&target, None) {
                crate::world::Go::Item(at, _) => Some(index.items[at].entry.path.clone()),
                _ => None,
            };
            (row, resolved)
        });
        assert!(
            resolved.is_none() || resolved == row,
            "the link copied from {start:?} names its own file: {link_seen:?}"
        );
    }
    open_row(&mut shell, "Cinder Wolf · ");
    shell.click("Edit Markdown");
    assert!(shell.library_source_open());
    shell.capture("package-duplicate-id__02-duplicate-original-editor__1200x800");
    let before_fold = shell.expect_unclipped("Markdown editor");
    shell.click("Repair duplicate entry");
    shell.expect_no_target(
        "Make Cinder Wolf.md a separate entry",
        "hide the repair choices",
    );
    assert!(shell.expect_unclipped("Markdown editor").size.height > before_fold.size.height);
    shell.click("Repair duplicate entry");
    let original = package.join("Creatures/Cinder Wolf.md");
    let copy = package.join("Creatures/Cinder Wolf copy.md");
    let copy_text = std::fs::read_to_string(&copy).unwrap();
    let original_id = crate::content_workspace::note_id(&before);
    shell.update_app(|app| {
        let draft = format!("{}Saved only to the original.\n", app.library.draft_text());
        app.library.edit_draft(&draft);
    });
    shell.click("id:library-save");
    loaded(&mut shell);
    assert!(
        std::fs::read_to_string(&original)
            .unwrap()
            .contains("Saved only to the original.")
    );
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), copy_text);
    open_paused_encounter(&mut shell);
    let marked = |shell: &mut Shell| {
        shell
            .texts()
            .into_iter()
            .filter(|(text, _)| text.contains(crate::library::SAME_ENTRY))
            .map(|(text, _)| text)
            .collect::<Vec<_>>()
    };
    let rows = marked(&mut shell);
    assert_eq!(
        rows,
        vec![crate::library::SAME_ENTRY; 2],
        "both Cinder Wolf rows lay out the short cause in view"
    );
    assert!(
        !shell.has_text(|text| text.contains("These two files claim to be the same entry")),
        "no row repeats the file names"
    );
    shell.capture("package-duplicate-id__03-duplicate-package-in-roster__1200x800");
    shell.click("id:roster-repair:actor_wolf_1");
    loaded(&mut shell);
    if shell.library_source_open() {
        shell.click("Read");
    }
    shell.expect_library_entry("Cinder Wolf copy");
    let separate_copy = "Make Cinder Wolf copy.md a separate entry";
    let separate_original = "Make Cinder Wolf.md a separate entry";
    assert!(
        reader_shows(&mut shell, duplicate_entry().as_str())
            && shell.bounds(separate_copy).is_some()
            && shell.bounds(separate_original).is_some(),
        "the copy's reader lays out the duplicate warning and both choices: {:?}",
        names_starting("Make")
    );
    shell.capture("package-duplicate-id__04-duplicate-copy-reader__1200x800");
    shell.click(separate_copy);
    loaded(&mut shell);
    shell.expect_target("Undo separate entry", "missing action");
    assert!(
        reader_shows(&mut shell, "Cinder Wolf copy.md is now a separate entry."),
        "the result is laid out in view"
    );
    let note_id = |path: &std::path::Path| {
        crate::content_workspace::note_id(&std::fs::read_to_string(path).unwrap())
    };
    assert_eq!(note_id(&original), original_id);
    assert_ne!(note_id(&copy), original_id);
    shell.capture("package-duplicate-id__05-duplicate-copy-new-identity__1200x800");
    let more = shell.expect_bounds("id:library-more", "the actions that do not fit");
    let read = shell.expect_bounds("Read", "the mode");
    assert!((more.center().y - read.center().y).abs() < gpui::px(2.));
    shell.click("id:library-more");
    assert!(shell.has_target("Choose for this campaign"));
    shell.press("escape");
    shell.click("Undo separate entry");
    loaded(&mut shell);
    assert_eq!(note_id(&copy), original_id);
    shell.click(separate_copy);
    loaded(&mut shell);
    assert_ne!(note_id(&copy), original_id);
    let campaign_file = shell.campaign_file();
    let before_choice = std::fs::read(&campaign_file).unwrap();
    reader_action(&mut shell, "Choose for this campaign");
    loaded(&mut shell);
    show_action(&mut shell, "Choose for this campaign");
    shell.expect_no_target("Choose for this campaign", "the copy is chosen");
    if shell.has_target("id:library-more") {
        shell.press("escape");
    }
    shell.click("Undo package choice");
    loaded(&mut shell);
    assert_eq!(
        std::fs::read(&campaign_file).unwrap(),
        before_choice,
        "Undo puts the campaign file's bytes back"
    );
    reader_action(&mut shell, "Choose for this campaign");
    loaded(&mut shell);
    let mut synced = std::fs::read(&campaign_file).unwrap();
    synced.extend_from_slice(b"\nA line a sync added.\n");
    splat_campaign::file_batch::outside::write(&campaign_file, &synced).unwrap();
    if shell.has_target("Undo package choice") {
        shell.click("Undo package choice");
        loaded(&mut shell);
    }
    assert_eq!(
        std::fs::read(&campaign_file).unwrap(),
        synced,
        "Undo keeps a sync's edit of the campaign file"
    );
    show_action(&mut shell, "Choose for this campaign");
    assert!(
        !shell.has_target("Choose for this campaign") && !shell.has_target("Undo package choice"),
        "the copy stays chosen, and the Undo ends: {:?}",
        names_starting("Undo")
    );
    if shell.has_target("id:library-more") {
        shell.press("escape");
    }
    open_paused_encounter(&mut shell);
    assert!(
        marked(&mut shell).is_empty(),
        "the roster has no duplicate left"
    );
    let hp = shell.update(|root, _, _| {
        let ctx = root.ctx.clone();
        root.app
            .encounters
            .roster_view(&ctx, &root.app.party, true)
            .expect("the roster")
            .rows
            .iter()
            .filter(|row| row.name.contains("Cinder Wolf"))
            .map(|row| {
                row.parts
                    .iter()
                    .map(|(words, _, _)| words.as_str())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
    });
    assert!(
        hp.len() == 2 && hp.iter().all(|row| row.contains("HP\u{a0}22")),
        "both rows keep the original's HP: {hp:?}"
    );
    assert!(
        shell
            .texts()
            .iter()
            .filter(|(text, _)| text.contains("HP\u{a0}22"))
            .count()
            >= 2,
        "the rows lay out HP 22 in view"
    );
    shell.capture("package-duplicate-id__07-repaired-encounter-keeps-original-wolves__1200x800");
    shell.type_in("Find a creature or party member", "Cinder Wolf");
    assert!(shell.poll_until(100, |shell| shell.has_target("Add Cinder Wolf copy")));
    assert!(
        shell.bounds("Add Cinder Wolf").is_some(),
        "the two creatures are separate results: {:?}",
        names_starting("Add")
    );
    let add = shell.expect_bounds("Add Cinder Wolf copy", "the copy's Add");
    let hp: Vec<_> = shell
        .texts()
        .into_iter()
        .filter(|(text, _)| text.starts_with("HP 44"))
        .map(|(_, seen)| seen)
        .collect();
    assert!(
        hp.iter()
            .any(|seen| (seen.center().y - add.center().y).abs() < px(24.0)),
        "the copy's result lays out HP 44 on its row: {hp:?} beside {add:?}"
    );
    shell.capture("package-duplicate-id__08-repaired-creatures-are-separate-results__1200x800");
}

fn open_paused_encounter(shell: &mut Shell) {
    shell.click("id:nav-Encounters");
    assert!(
        shell.read_app(|app| !app.lookup.busy()
            && app.encounters.loaded()
            && !app.encounters.busy()),
        "the campaign and its encounters are read"
    );
    if shell.encounter_editor_open() {
        shell.click("id:encounter-back");
    }
    {
        let edit = crate::gui::kit::probe::unique_name(|name| {
            name.starts_with("id:edit:") && name.contains("Encounter Runs")
        })
        .expect("the paused run's Edit");
        shell.click(&edit);
    }
    assert!(shell.encounter_editor_open());
}

#[test]
fn package_file_changed() {
    let mut shell = Shell::new("package-file-changed", Seed::Campaign);
    library(&mut shell);
    search(&mut shell, "Cinder Wolf");
    open_row(&mut shell, "Cinder Wolf · ");
    shell.expect_library_entry("Cinder Wolf");
    shell.capture("package-file-changed__01-package-before-disk-edit__1200x800");
    shell.click("Bite");
    let original = shell.attack_preview("Bite").expect("the package rolled");
    for (campaign, entries) in [
        (crate::fixtures::QUIET_CAMPAIGN, "All sources"),
        (crate::fixtures::CAMPAIGN, "Available here"),
    ] {
        shell.click_through(&["id:active-campaign", campaign]);
        library(&mut shell);
        scope(&mut shell, entries);
        search(&mut shell, "Cinder Wolf");
        open_row(&mut shell, "Cinder Wolf · ");
        shell.expect_bounds("Bite", "the package is registered in both campaigns");
        if campaign == crate::fixtures::QUIET_CAMPAIGN {
            assert_eq!(
                shell.attack_preview("Bite"),
                None,
                "this campaign has no roll"
            );
            shell.click("Bite");
            assert_ne!(shell.attack_preview("Bite").unwrap(), original);
        }
    }
    shell.expect_unclipped(&original);
    let path = package_folder(&mut shell).join("Creatures/Cinder Wolf.md");
    let before = std::fs::read_to_string(&path).unwrap();
    let changed = before
        .replace("max_hp: {value: 22}", "max_hp: {value: 28}")
        .replace(
            "hit_points_text: '22 (4d8 + 4)'",
            "hit_points_text: '28 (4d8 + 10)'",
        )
        .replace("HP 22 (4d8 + 4)", "HP 28 (4d8 + 10)")
        .replace("Bite.", "Cinder Bite.");
    std::fs::write(&path, &changed).unwrap();
    let pup = shell.campaign().path.join("Cinder Wolf Pup.md");
    let pup_text = crate::content_workspace::patch_fields(
        &before.replace("\n# Cinder Wolf\n", "\n# Cinder Wolf Pup\n"),
        &[
            ("splat_name", Some("Cinder Wolf Pup".into())),
            (
                "splat_id",
                Some("5d2c8e61-0a4f-4b7e-9c13-7e2f4a9b6d01".into()),
            ),
            ("splat_key", None),
        ],
    )
    .unwrap();
    std::fs::write(&pup, pup_text).unwrap();
    shell.focus_window_again();
    loaded(&mut shell);
    assert!(
        reader_shows(&mut shell, "Cinder Bite"),
        "the reader lays out the renamed action"
    );
    shell.expect_no_target(&original, "the old roll does not fit the changed action");
    let rows = || names_starting("Cinder Wolf");
    assert!(
        rows()
            .iter()
            .any(|row| row == "Cinder Wolf Pup · Creature · CR 1 · Campaign"),
        "fixture: the new file is an entry of its own, with no fault: {:?}",
        rows()
    );
    assert_eq!(
        (open_name(&mut shell).as_deref(), shell.library_search()),
        (Some("Cinder Wolf"), "Cinder Wolf".to_owned()),
        "the open note and the search stay"
    );
    shell.capture("package-file-changed__02-package-edit-round-trip__1200x800");
    std::fs::remove_file(&pup).unwrap();
    shell.focus_window_again();
    loaded(&mut shell);
    assert!(
        !rows()
            .iter()
            .any(|row| row.starts_with("Cinder Wolf Pup · ")),
        "the list follows a file that left: {:?}",
        rows()
    );
    shell.expect_library_entry("Cinder Wolf");
    shell.press("ctrl-k");
    shell.expect_index();
    shell.type_text("Cinder Wolf");
    let lookup_left = shell.bounds("Search everything").map(|field| field.left());
    let in_lookup = shell
        .texts()
        .into_iter()
        .filter(|(text, seen)| {
            text.contains("Cinder Bite") && lookup_left.is_some_and(|left| seen.left() >= left)
        })
        .count();
    assert!(
        in_lookup > 0,
        "Lookup lays out the renamed action: {lookup_left:?} {:?}",
        names_starting("Search")
    );
    shell.capture("package-file-changed__03-changed-package-in-lookup__1200x800");
    shell.press("escape");
    shell.click("Edit Markdown");
    shell.update_app(|app| {
        let draft = format!("{}The draft stays safe.\n", app.library.draft_text());
        app.library.edit_draft(&draft);
    });
    std::fs::write(&path, changed.replace("Cinder Bite.", "Ash Bite.")).unwrap();
    shell.focus_window_again();
    loaded(&mut shell);
    assert!(
        reader_shows(
            &mut shell,
            "Cinder Wolf changed on disk. Your draft is safe until you choose."
        ) && shell.has_target("Overwrite with my draft")
            && shell.has_target("Use disk version"),
        "{:?}",
        names_starting("Overwrite")
    );
    shell.capture("package-file-changed__04-package-draft-changed-on-disk__1200x800");
    shell.click("Use disk version");
    loaded(&mut shell);
    if shell.library_source_open() {
        shell.click("Read");
    }
    assert!(!shell.library_dirty());
    assert!(
        reader_shows(&mut shell, "Ash Bite") && shell.has_target("Undo discard of Cinder Wolf"),
        "the disk's version and the draft's Undo: {:?}",
        names_starting("Undo")
    );
    shell.capture("package-file-changed__05-package-disk-version-kept__1200x800");
    scope(&mut shell, "Ashen Marches");
    let valid = std::fs::read_to_string(&path).unwrap();
    let broken = valid.replace("splat_kind: creature", "splat_kind: [");
    std::fs::write(&path, &broken).unwrap();
    shell.focus_window_again();
    loaded(&mut shell);
    if open_name(&mut shell).is_none() {
        open_row(&mut shell, "Creatures/Cinder Wolf.md · ");
    }
    assert!(
        reader_shows(&mut shell, "Cannot be read")
            && reader_shows(&mut shell, "Line 4 opens a list")
            && shell.has_target("Fix in editor"),
        "the unreadable entry, its error and its repair: {:?}",
        names_starting("Fix")
    );
    shell.capture("package-file-changed__06-package-yaml-broken-on-disk__1200x800");
    shell.click("Fix in editor");
    assert!(shell.library_source_open());
    assert!(names_starting("Undo discard").is_empty());
    let fault = broken.find("splat_kind: [").unwrap();
    let editor = shell.expect_bounds("Markdown editor", "the editor");
    let save = shell.expect_bounds("id:library-save", "the Save button");
    let problem = shell
        .text_bounds(|line| line.contains("Line 4 opens a list"))
        .expect("the YAML correction");
    assert!(
        save.top() <= problem.center().y
            && problem.center().y <= save.bottom()
            && problem.bottom() <= editor.top(),
        "the correction shares the save line"
    );
    let place = shell.update(move |root, _, cx| {
        let (_, handle) = root.pages.library.editor.as_ref().expect("the editor");
        handle.bounds_at(fault, cx)
    });
    assert!(
        place.is_some_and(|place| editor.contains(&place.center())),
        "the faulty line is in view: {place:?} in {editor:?}"
    );
    shell.capture("package-file-changed__07-package-yaml-repair-editor__1200x800");
    shell.type_text("repair ");
    let unsent = broken.replacen("splat_kind: [", "repair splat_kind: [", 1);
    assert_eq!(
        shell.library_draft(),
        unsent,
        "typing lands at the start of the error line"
    );
    shell.click("Discard");
    assert_eq!(shell.library_draft(), broken);
    let undo = "Undo discard of Creatures/Cinder Wolf.md";
    assert!(
        reader_shows(&mut shell, "Line 4 opens a list") && shell.has_target(undo),
        "the error and the Undo: {:?}",
        names_starting("Undo")
    );
    let correction = shell.expect_unclipped("Library correction");
    let needed = shell.read_window(|window, _| {
        crate::gui::kit::measure::width(
            window,
            crate::gui::theme::Type::Small,
            "Line 4 opens a list with [ that never closes.",
        )
    });
    assert!(
        correction.size.width >= needed,
        "{correction:?} needs {needed:?}"
    );
    shell.expect_words("Discarded");
    assert_eq!(
        editor.top(),
        shell.expect_unclipped("Markdown editor").top()
    );
    shell.expect_unclipped(undo);
    shell.capture("package-file-changed__08-repair-draft-discarded__1200x800");
    shell.click(undo);
    assert_eq!(shell.library_draft(), unsent);
    let edit = |shell: &mut Shell, words: &str| {
        let words = words.to_owned();
        shell.update_app(move |app| app.library.edit_draft(&words));
    };
    edit(&mut shell, &valid);
    assert!(
        !reader_shows(&mut shell, "Line 4 opens a list")
            && reader_shows(&mut shell, "Ashen Marches · Cannot be read"),
        "no line fault; the owner line still says the file cannot be read"
    );
    assert!(shell.library_dirty(), "Unsaved");
    assert_eq!(
        shell
            .expect_bounds("Markdown editor", "the fixed draft")
            .top(),
        editor.top(),
        "fixing the error keeps the editor still"
    );
    let save = shell.expect_bounds("id:library-save", "the save row's Save");
    let row: Vec<String> = shell
        .texts()
        .into_iter()
        .filter(|(_, seen)| (seen.center().y - save.center().y).abs() < px(16.0))
        .map(|(text, _)| text)
        .collect();
    assert!(
        row.iter().any(|text| text == "Unsaved") && !row.iter().any(|text| text == "Invalid"),
        "the save row says Unsaved: {row:?}"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
    assert!(
        reader_shows(&mut shell, "on disk · Correction ready"),
        "the draft is distinct from the unreadable file"
    );
    shell.capture("package-file-changed__16-repair-draft-parses__1200x800");
    set_mode(&path, 0o444);
    shell.click("id:library-save");
    set_mode(&path, 0o644);
    assert!(
        !reader_shows(&mut shell, "Correction ready"),
        "a failed save ends the ready notice"
    );
    assert_eq!(
        shell.library_draft(),
        valid,
        "a failed save retains the correction"
    );
    shell.click("id:library-save");
    loaded(&mut shell);
    shell.click("Read");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), valid);
    assert!(
        reader_shows(&mut shell, "Ash Bite")
            && reader_shows(&mut shell, "Ashen Marches · Chosen for this campaign"),
        "the repaired entry is read"
    );
    shell.capture("package-file-changed__09-package-yaml-repaired__1200x800");
    std::fs::write(&path, &broken).unwrap();
    shell.focus_window_again();
    open_paused_encounter(&mut shell);
    assert!(
        shown(&mut shell, "Cinder Wolf.md cannot be read (line 4)"),
        "the roster names the unreadable file"
    );
    assert!(!shell.has_target("Replacement creature"));
    shell.capture("package-file-changed__10-invalid-package-in-encounter__1200x800");
    let runs = shell.read_app(|app| app.encounters.run().map(|run| run.id));
    shell.click("Start another fight");
    assert_eq!(
        shell.read_app(|app| app.encounters.run().map(|run| run.id)),
        runs,
        "no fight started"
    );
    let fix_words = "No fight started from Bridge Ambush. Splat cannot read the file of Cinder Wolf. Fix Cinder Wolf in Library first.";
    assert!(
        shown(&mut shell, fix_words) && !shown(&mut shell, "Open in Library to fix it"),
        "{:?}",
        shell
            .visible_words()
            .filter(|text| text.contains("fight"))
            .collect::<Vec<_>>()
    );
    shell.capture("package-file-changed__11-invalid-package-blocks-new-fight__1200x800");
    shell.click("id:roster-repair:actor_wolf_1");
    loaded(&mut shell);
    assert!(shell.library_source_open());
    assert!(reader_shows(&mut shell, "Line 4 opens a list"));
    shell.capture("package-file-changed__12-invalid-package-opened-for-repair__1200x800");
    let wolf_panel = |shell: &mut Shell| {
        open_paused_encounter(shell);
        shell.click("Resume fight");
        let row = names_starting("Cinder Wolf")
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("the run's wolf: {:?}", names_starting("C")));
        shell.click(&row);
    };
    wolf_panel(&mut shell);
    assert!(
        shown(&mut shell, "Bite") && shown(&mut shell, "Cinder Wolf.md cannot be read now."),
        "{:?}",
        shell
            .visible_words()
            .filter(|text| text.contains("Cinder"))
            .collect::<Vec<_>>()
    );
    shell.capture("package-file-changed__13-invalid-package-in-paused-run__1200x800");
    shell.click("Pause fight");
    library(&mut shell);
    search(&mut shell, "Cinder Wolf");
    open_row(&mut shell, "Creatures/Cinder Wolf.md · ");
    shell.click("Edit Markdown");
    edit(&mut shell, &valid);
    shell.click("id:library-save");
    loaded(&mut shell);
    shell.click("Read");
    assert!(reader_shows(
        &mut shell,
        "Ashen Marches · Chosen for this campaign"
    ));
    open_paused_encounter(&mut shell);
    assert!(!shown(&mut shell, "cannot be read"));
    assert!(!shown(
        &mut shell,
        "Not found. Its package entry was deleted."
    ));
    assert_eq!(
        shell
            .texts()
            .iter()
            .filter(|(text, _)| text == "HP\u{a0}22")
            .count(),
        2,
        "both wolf rows lay out their creature's HP"
    );
    shell.capture("package-file-changed__14-repaired-package-in-encounter__1200x800");
    wolf_panel(&mut shell);
    assert!(
        shown(&mut shell, "Bite") && shell.has_target("Read the new version"),
        "{:?}",
        names_starting("Read")
    );
    shell.capture("package-file-changed__15-repaired-package-in-paused-run__1200x800");
}

#[test]
fn library_navigation() {
    let mut shell = Shell::new("library-navigation", Seed::Campaign);
    let path = package_folder(&mut shell).join("Rules/Ash Exposure.md");
    let text = std::fs::read_to_string(&path).unwrap();
    let target_path = "Notes/Captain Varra.md";
    let target_text = std::fs::read_to_string(shell.campaign().path.join(target_path)).unwrap();
    let target = splat::content::Entry::parse(target_path, &target_text).unwrap();
    let reading = serde_yaml_ng::to_value(serde_json::json!({
        "title": "Ash Exposure",
        "summary": "Captain Varra knows the road through the ash fields.",
        "related": {target.id.to_string(): "Read Captain Varra"}
    }))
    .unwrap();
    let text =
        crate::content_workspace::patch_fields(&text, &[("splat_reading", Some(reading))]).unwrap();
    let text = format!("{text}\n\n[[Ashfall|Wiki watch spell]]\n\n[[Missing place]]\n");
    std::fs::write(&path, text).unwrap();
    library(&mut shell);
    scope(&mut shell, "Ashen Marches");
    open_row(&mut shell, "Ash Exposure · ");
    shell.expect_target("Read Captain Varra", "the reading links the campaign note");
    shell.capture("library-navigation__01-homebrew-reference__1200x800");
    let spell = package_folder(&mut shell).join("Spells/Ashfall.md");
    let filler = "The watch keeps the road clear of ash.\n\n".repeat(40);
    let spell_text = format!(
        "{}\n\n[[#Embers|Down to the embers]]\n\n{filler}### Embers\n\nThe embers glow.\n\n\
         {filler}## Recovery\n\nThe ash settles.\n",
        std::fs::read_to_string(&spell).unwrap()
    );
    std::fs::write(&spell, &spell_text).unwrap();
    let spell_id = splat::content::Entry::parse("Spells/Ashfall.md", &spell_text)
        .unwrap()
        .id;
    let copy = crate::content_workspace::patch_fields(
        &spell_text,
        &[("splat_name", Some("Alpha Ashfall".into()))],
    )
    .unwrap();
    let copy_path = shell.campaign().path.join("Spells/Ashfall.md");
    std::fs::create_dir_all(copy_path.parent().unwrap()).unwrap();
    std::fs::write(&copy_path, copy).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(
        &path,
        format!(
            "{text}\n[[{spell_id}|Watch by id]]\n\n[[{spell_id}#Recovery|Watch to recovery]]\n\n\
             [[{spell_id}#Embers|Watch to embers]]\n\n\
             {filler}## Recovery\n\nThe watch rests.\n"
        ),
    )
    .unwrap();
    reload(&mut shell);
    shell.expect_library_entry("Ash Exposure");
    let link = shell.expect_bounds(Query::link("Watch by id"), "the wiki link by id");
    shell.click_at(link.center());
    shell.expect_entry_after("Ash Exposure", "an id two files claim opens neither");
    crate::gui::pages::reader::tests::rest_pointer(&mut shell, link.center());
    shell.wait(crate::gui::kit::link_card::WAIT + std::time::Duration::from_millis(50));
    assert!(
        matches!(
            crate::gui::pages::reader::tests::card_state(&mut shell),
            crate::gui::kit::link_card::State::Shown { card, .. }
                if *card == crate::lookup::card::Card::Many
        ),
        "the card of a link to two files says it matches more than one"
    );
    crate::gui::pages::reader::tests::rest_pointer(
        &mut shell,
        gpui::point(gpui::px(1.0), gpui::px(1.0)),
    );
    let (offset, room) = shell.read(|root| {
        let scroll = &root.pages.library.reader_scroll;
        (scroll.offset().y, scroll.max_offset().y)
    });
    assert!(room > gpui::px(0.0), "the rule scrolls");
    let link = shell.expect_bounds(
        Query::link("Watch to recovery"),
        "the wiki link to a heading",
    );
    shell.click_at(link.center());
    shell.expect_library_entry("Ash Exposure");
    assert_eq!(
        shell.read(|root| root.pages.library.reader_scroll.offset().y),
        offset,
        "a link that opens nothing does not scroll the rule to its heading"
    );
    open_row(&mut shell, "Ashfall · ");
    shell.expect_library_entry("Ashfall");
    let own = shell.expect_bounds(
        Query::link("Down to the embers"),
        "the link to the spell's own heading",
    );
    shell.click_at(own.center());
    let down = shell.read(|root| root.pages.library.reader_scroll.offset().y);
    assert_eq!(
        (open_name(&mut shell).as_deref(), down < gpui::px(-200.0)),
        (Some("Ashfall"), true),
        "a link to its own heading jumps in a file whose id and path a copy has: {down:?}"
    );
    open_row(&mut shell, "Ash Exposure · ");
    let top = |shell: &mut Shell| {
        shell.update(|root, _, _| {
            root.pages
                .library
                .reader_scroll
                .set_offset(Default::default())
        });
    };
    let position =
        |shell: &mut Shell| shell.read(|root| root.pages.library.reader_scroll.offset().y);
    assert_eq!(position(&mut shell), offset, "the rule keeps its own place");
    shell.press("alt-left");
    shell.expect_library_entry("Ashfall");
    assert_eq!(position(&mut shell), down);
    shell.press("alt-right");
    shell.expect_library_entry("Ash Exposure");
    assert_eq!(position(&mut shell), offset);
    shell.press("alt-left");
    open_row(&mut shell, "Cinder Wolf · ");
    assert_eq!(position(&mut shell), px(0.0));
    shell.press("alt-left");
    shell.expect_library_entry("Ashfall");
    assert_eq!(position(&mut shell), down);
    open_row(&mut shell, "Ash Exposure · ");
    top(&mut shell);
    shell.expect_library_entry("Ash Exposure");
    std::fs::remove_file(&copy_path).unwrap();
    reload(&mut shell);
    let heading_shown = |shell: &mut Shell, heading: &str| {
        let column = shell.read(|root| root.pages.library.reader_scroll.bounds());
        shell
            .text_bounds(|text| text == heading)
            .is_some_and(|bounds| {
                bounds.top() >= column.top() - gpui::px(1.0) && bounds.bottom() <= column.bottom()
            })
    };
    for (link, heading) in [
        ("Watch to embers", "Embers"),
        ("Watch to recovery", "Recovery"),
    ] {
        let target = shell.expect_bounds(Query::link(link), "the wiki link to a heading");
        shell.click_at(target.center());
        shell.expect_library_entry("Ashfall");
        assert!(
            shell.read(|root| root.pages.library.reader_scroll.offset().y) < gpui::px(-200.0)
                && heading_shown(&mut shell, heading),
            "a link that opens its entry jumps to the heading {heading}"
        );
        shell.press("alt-left");
        assert_eq!(position(&mut shell), gpui::px(0.), "Back restores the rule");
        top(&mut shell);
        shell.expect_library_entry("Ash Exposure");
    }
    let text = std::fs::read_to_string(&path).unwrap().replacen(
        "[[Missing place]]",
        "[[Missing place]]\n\nStart with [[1: Choose Abilities]].",
        1,
    );
    std::fs::write(&path, text).unwrap();
    reload(&mut shell);
    shell.expect_library_entry("Ash Exposure");
    let old_name = shell.expect_bounds(
        Query::link("1: Choose Abilities"),
        "the link by the step's old name",
    );
    shell.click_at(old_name.center());
    shell.expect_entry_after(
        "Creating a Background, Step 1: Choose Abilities",
        "a link by the old name opens the renamed entry",
    );
    shell.press("alt-left");
    shell.expect_library_entry("Ash Exposure");
    let mut text = std::fs::read_to_string(&path).unwrap();
    for n in 0..180 {
        text.push_str(&format!(
            "\n\n## Room {n}\n\nSee [the ford {n}](https://example.com/ford).\n"
        ));
    }
    std::fs::write(&path, text).unwrap();
    reload(&mut shell);
    shell.expect_library_entry("Ash Exposure");
    shell.update(|_, _, cx| cx.notify());
    let sections = crate::gui::kit::markdown::rows_built(&mut shell);
    assert!(
        sections.rows > 360 && sections.documents < 10 && sections.built < 60,
        "the sections are one document that builds the rows near the view (issue 1003): \
         {sections:?}"
    );
    let mut document = crate::content_workspace::CampaignDocument::load(&shell.campaign()).unwrap();
    for folder in ["north", "south"] {
        let module =
            crate::library::create_module(&shell.home().join(folder), "Book", folder).unwrap();
        let guide = crate::library::note_text("Guide", "rule", None);
        std::fs::write(
            module.path.join("Guide.md"),
            format!("{guide}\n{filler}## Travel\n\n{folder}\n"),
        )
        .unwrap();
        document
            .selections
            .push(crate::content_workspace::PackageSelection::all(
                Some(module.name.clone()),
                module.id,
            ));
        shell.update_app(|app| app.campaigns.register_module(module).unwrap());
    }
    document.save().unwrap();
    let rule = crate::library::note_text("Routes", "rule", None);
    std::fs::write(package_folder(&mut shell).join("Routes.md"), format!("{rule}\n[[Guide#Travel|Choose route]]\n\n[[Timeline#^t-storm|Storm at the ford]]\n\n[[Timeline#^missing|Lost event]]\n")).unwrap();
    shell.update_app(|app| {
        let mut event =
            crate::timeline::Event::new("t-storm".into(), crate::timeline::Kind::Event, None);
        event.title = "Storm at the ford".into();
        app.timeline.events_mut().push(event);
        app.timeline.touch();
        app.timeline.save();
    });
    reload(&mut shell);
    shell.reload_index(None);
    open_row(&mut shell, "Routes · ");
    let ask = |shell: &mut Shell| shell.click(Query::link("Choose route"));
    ask(&mut shell);
    let north = "north/Guide.md · Guide · Package · Book";
    let south = "south/Guide.md · Guide · Package · Book";
    assert!(shell.has_target(north), "the north file is distinct");
    shell.press("escape");
    assert!(!shell.has_target(north), "Escape closes the choices");
    ask(&mut shell);
    shell.click_through(&["Edit Markdown", "Read"]);
    assert!(!shell.has_target(north), "editing closes the choices");
    ask(&mut shell);
    open_row(&mut shell, "Ash Exposure · ");
    assert!(
        !shell.has_target(north),
        "changing the source closes the choices"
    );
    open_row(&mut shell, "Routes · ");
    ask(&mut shell);
    shell.click(south);
    assert!(
        heading_shown(&mut shell, "Travel"),
        "the chosen file lands at its heading"
    );
    shell.press("alt-left");
    shell.expect_entry_after("Routes", "Back restores the link source");
    shell.click(Query::link("Storm at the ford"));
    assert_eq!(
        shell
            .read_app(|app| app.timeline_page.selected.clone())
            .as_deref(),
        Some("t-storm"),
        "the event link selects its event"
    );
    shell.press("alt-left");
    shell.click("Edit Markdown");
    let draft = format!("{}\nKeep this route.", shell.library_draft());
    shell.update_app(|app| app.library.edit_draft(&draft));
    shell.click("Read");
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    for _ in 0..80 {
        shell.press("tab");
        if shell.has_target(&format!(
            "{}Storm at the ford",
            crate::gui::kit::markdown::FOCUSED
        )) {
            break;
        }
    }
    shell.press("enter");
    assert!(
        shell.read_app(|app| app.page == Page::Timeline),
        "Enter opens the event beside a draft"
    );
    shell.press("alt-left");
    assert_eq!(shell.library_draft(), draft, "Back keeps the open draft");
    shell.click(Query::link("Lost event"));
    assert!(
        shell.read_app(|app| app.page == Page::Library),
        "a missing event leaves the note open"
    );
    a_missing_heading_ends_and_a_disk_edit_cannot_revive_it();
    a_second_copy_with_the_heading_does_not_jump();
    a_request_for_an_unpainted_entry_ends_with_a_form();
}

#[test]
fn share_to_package() {
    let mut shell = Shell::new("share-to-package", Seed::Campaign);
    let varra_id = share_orders(&mut shell, false);
    shell.expect_target("Copy 2 entries", "the dependency is copied with it");
    shell.expect_contains("name links ask you to choose.");
    shell.capture("share-to-package__01-private-dependency-shared-together__1200x800");
    shell.replace_in("Folder", "Watch/Captains");
    wait_for_copy_plan(&mut shell);
    assert_eq!(
        shell.read_app(|app| app.copy_dialog.as_ref().map(|d| d.folder().to_owned())),
        Some("Watch/Captains".to_owned())
    );
    shell.click("Review files and fields");
    let copied_id = shell.read_app(|app| {
        let plan = app.copy_dialog.as_ref().unwrap().plan().unwrap();
        crate::content_workspace::note_id(&plan.shared[0].text)
            .unwrap()
            .to_string()
    });
    assert!(
        shell.has_text(|words| words.contains("splat_requires") && words.contains(&copied_id)),
        "the preview includes the redirected field"
    );
    scroll_over(&mut shell, "Review files and fields", px(-1600.));
    assert!(
        shell.has_text(|words| words.contains("Private route across the ford.")),
        "the linked file can be inspected before sharing"
    );
    shell.capture("share-to-package__02-share-to-new-folder__1200x800");
    shell.click("Copy 2 entries");
    wait_for_copy(&mut shell);
    loaded(&mut shell);
    let package = package_folder(&mut shell);
    let (entries, errors) = splat::content::read_directory(&package).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    let orders = entries.iter().find(|e| e.name == "Watch Orders").unwrap();
    let captain = entries.iter().find(|e| e.name == "Captain Varra").unwrap();
    assert!(
        orders.path.starts_with("Watch/Captains/"),
        "{}",
        orders.path
    );
    assert_eq!(
        splat::content::required_references(orders)
            .or_stop()
            .unwrap(),
        vec![splat::content::Reference::Id(captain.id)]
    );
    assert_ne!(captain.id, varra_id);
    let done = shell
        .read_app(|app| {
            app.copy_dialog
                .as_ref()
                .and_then(|d| d.completed().map(|(message, _, _)| message.to_owned()))
        })
        .expect("the dialog's result");
    assert!(
        shell.texts().iter().any(|(text, _)| *text == done),
        "the dialog lays out its result: {done}"
    );
    shell.capture("share-to-package__03-shared-copy-created__1200x800");
    shell.click("Close");
    loaded(&mut shell);
    scope(&mut shell, "Ashen Marches");
    search(&mut shell, "Watch Orders");
    open_row(&mut shell, "Watch Orders · ");
    shell.expect_library_entry("Watch Orders");
    assert!(
        shell.read_app(|app| app
            .library
            .open_path()
            .is_some_and(|path| path.starts_with("Watch/Captains/"))),
        "the package's copy is open"
    );
    assert!(
        reader_shows(&mut shell, "Captains/Watch Orders.md"),
        "the file line lays out the new folder"
    );
    shell.capture("share-to-package__04-shared-entry-ready__1200x800");
}

fn share_orders(shell: &mut Shell, two_dependencies: bool) -> uuid::Uuid {
    let root = shell.campaign().path;
    let (entries, _) = splat::content::read_directory(&root).unwrap();
    let varra = entries
        .iter()
        .find(|entry| entry.name == "Captain Varra")
        .unwrap();
    if !two_dependencies {
        let path = root.join(&varra.path);
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(path, format!("{text}\nPrivate route across the ford.\n")).unwrap();
    }
    let mut required = vec![crate::content_workspace::EntryRef::id(varra.id)];
    if two_dependencies {
        let note = crate::library::note_text("Night Watch", "rule", None);
        let id = splat::content::Entry::parse("Night Watch.md", &note)
            .unwrap()
            .id;
        std::fs::write(root.join("Night Watch.md"), note).unwrap();
        required.push(crate::content_workspace::EntryRef::id(id));
    }
    let text = crate::library::note_text("Watch Orders", "rule", None);
    let text = splat::content::formats::patch_model(
        &text,
        &[(
            "splat_requires",
            Some(serde_yaml_ng::to_value(required).unwrap()),
        )],
    )
    .unwrap();
    std::fs::write(root.join("Watch Orders.md"), text).unwrap();
    library(shell);
    scope(shell, "Campaign only");
    search(shell, "Watch Orders");
    open_row(shell, "Watch Orders · ");
    show_action(shell, "Copy to…");
    shell.click("Copy to…");
    shell.wait_until("the copy destinations", |root| {
        root.app.copy_dialog.as_ref().is_some_and(|d| !d.busy())
    });
    shell.expect_unclipped("Copy");
    shell.expect_words("Choose a destination first.");
    shell.click_through(&["Destination", "Package · Ashen Marches"]);
    wait_for_copy_plan(shell);
    varra.id
}

#[test]
fn copy_review_layout() {
    let views = crate::gui::harness::layout(
        "copy-review",
        Seed::Campaign,
        |shell| {
            share_orders(shell, true);
        },
        |shell| {
            let field = shell.expect_unclipped("Copy name");
            let commit = shell.expect_unclipped("Copy 3 entries");
            shell.expect_unclipped("Keep draft");
            shell.expect_unclipped("Discard draft");
            if shell.size().height >= px(1080.) {
                assert!(shell.has_text(|words| words.starts_with("# Watch Orders")));
                assert!(!shell.has_text(|words| words.contains("splat_schema")));
                for file in ["Watch Orders", "Night Watch", "Captain Varra"] {
                    assert!(shell.shows_text(&format!("Will create Ashen Marches/{file}.md")));
                }
            }
            shell.replace_in("Copy name", "Orders for the Ford");
            wait_for_copy_plan(shell);
            assert_eq!(field, shell.expect_unclipped("Copy name"));
            shell.click("Review files and fields");
            shell.capture_layout("copy-review-files");
            let expanded = shell.expect_unclipped("Copy 3 entries");
            (commit.origin.y, field.size.width, expanded.origin.y)
        },
    );
    assert!(
        views.minimum.0 < views.compact.0 && views.compact.0 <= views.desktop.0,
        "the taller dialog gives the review more room: {views:?}"
    );
    assert!(
        views.compact.2 < views.desktop.2 && views.desktop.2 < views.tall.2,
        "a taller review shows more of the files"
    );
    let views = views.map(|v| (v.0, v.1));
    assert_eq!(views.desktop, views.narrow, "one reading width");
    assert_eq!(views.desktop, views.tall, "the full review fits");
    assert_eq!(views.tall, views.full_4k, "the form stays at reading width");
}

fn copy_aboleth(shell: &mut Shell) {
    library(shell);
    search(shell, "Aboleth");
    open_row(shell, "Aboleth · ");
    shell.click("Copy to…");
    wait_for_copy_plan(shell);
}

#[track_caller]
fn wait_for_copy_plan(shell: &mut Shell) {
    shell.wait_until("the copy plan", |root| {
        let dialog = root.app.copy_dialog.as_ref();
        dialog.is_some_and(|dialog| dialog.plan().is_some())
    });
}

#[test]
fn book_to_package() {
    let mut shell = Shell::new("book-to-package", Seed::Campaign);
    copy_aboleth(&mut shell);
    shell.click_through(&["Destination", "Package · Ashen Marches"]);
    wait_for_copy_plan(&mut shell);
    shell.replace_in("Copy name", "Watch Aboleth");
    shell.replace_in("Folder", "Creatures");
    wait_for_copy_plan(&mut shell);
    assert_eq!(
        shell.read_app(|app| app
            .copy_dialog
            .as_ref()
            .map(|dialog| (dialog.name().to_owned(), dialog.folder().to_owned()))),
        Some(("Watch Aboleth".to_owned(), "Creatures".to_owned()))
    );
    shell.press("escape");
    reader_action(&mut shell, "Copy to…");
    wait_for_copy_plan(&mut shell);
    shell.click_through(&["Discard draft", "Undo discard"]);
    wait_for_copy_plan(&mut shell);
    assert_eq!(
        shell.read_app(|app| {
            let dialog = app.copy_dialog.as_ref().unwrap();
            (
                dialog.name().to_owned(),
                dialog.folder().to_owned(),
                dialog.destination().unwrap().0,
                dialog.completed().is_some(),
            )
        }),
        (
            "Watch Aboleth".to_owned(),
            "Creatures".to_owned(),
            false,
            false
        ),
        "Escape, reopen and Undo discard keep the source’s fields without submitting"
    );
    shell.capture("book-to-package__01-book-copy-to-package__1200x800");
    shell.click("Copy");
    wait_for_copy(&mut shell);
    shell.click("Edit the copy");
    shell.wait_until("the copy in the Library", |root| {
        root.app.copy_dialog.is_none() && !root.app.library.loading()
    });
    loaded(&mut shell);
    shell.expect_library_entry("Watch Aboleth");
    if !shell.library_source_open() {
        shell.click("Edit Markdown");
    }
    let original = shell.library_draft();
    assert!(
        original.contains("> [!quote]- Printed stat block (not read; edit the table above)"),
        "the copy keeps the printed record"
    );
    let archived = original.replace("HP 150 (20d10 + 40)", "HP 180 (20d10 + 70)");
    let edit = |shell: &mut Shell, words: String| {
        shell.update_app(move |app| app.library.edit_draft(&words));
    };
    edit(&mut shell, archived.clone());
    shell.expect_no_target("Use 180", "the printed record's HP is not checked");
    shell.click("Markdown editor");
    let record = "> [!quote]- Printed stat block";
    let at = archived.find(record).expect("the printed record");
    let hp = archived
        .find("HP 180 (20d10 + 70)")
        .expect("the changed HP");
    shell.update(move |root, _, cx| {
        let (_, handle) = root.pages.library.editor.as_ref().expect("the editor");
        handle.set_caret(hp + 1, cx);
    });
    shell.press("left");
    let editor = shell.expect_bounds("Markdown editor", "the editor");
    let shown = shell.update(move |root, _, cx| {
        let (_, handle) = root.pages.library.editor.as_ref().expect("the editor");
        [at, hp].map(|offset| handle.bounds_at(offset, cx))
    });
    assert!(
        shown
            .iter()
            .all(|place| place.is_some_and(|place| editor.contains(&place.center()))),
        "the editor shows the printed record and its HP: {shown:?} in {editor:?}"
    );
    shell.capture("book-to-package__02-book-creature-printed-record__1200x800");
    shell.click("Read");
    assert!(!shell.library_source_open());
    assert!(
        shell.read_app(|app| app.library.draft_text().contains("HP 180 (20d10 + 70)")),
        "the draft keeps the record's change"
    );
    let shown = reader_shows;
    assert!(
        shown(&mut shell, "150 (20d10 + 40)") && !shown(&mut shell, "180 (20d10"),
        "the reader lays out the table's HP in view, not the printed record's: {:?}",
        shell
            .visible_words()
            .filter(|text| text.contains("20d10"))
            .collect::<Vec<_>>()
    );
    shell.capture("book-to-package__03-book-creature-printed-record-ignored__1200x800");
    shell.click("Edit Markdown");
    let edited = archived.replace(
        "| Hit Points | 150 (20d10 + 40) |",
        "| Hit Points | 180 (20d10 + 40) |",
    );
    edit(&mut shell, edited);
    shell.click("id:library-save");
    loaded(&mut shell);
    shell.click("Read");
    assert!(!shell.library_dirty(), "saved");
    let text =
        std::fs::read_to_string(package_folder(&mut shell).join("Creatures/Watch Aboleth.md"))
            .unwrap();
    assert!(text.contains("# Watch Aboleth") && text.contains("| Hit Points | 180 (20d10 + 40) |"));
    assert!(
        shown(&mut shell, "180 (20d10 + 40)"),
        "the reader lays out the saved HP in view"
    );
    shell.capture("book-to-package__04-book-creature-changed-in-package__1200x800");

    shell.show_page(Page::Encounters);
    shell.type_in("New encounter", "Bridge Watch");
    library(&mut shell);
    shell.expect_index();
    reader_action(&mut shell, "Add to Bridge Watch");
    let id = crate::content_workspace::note_id(&text).unwrap();
    assert!(
        shell.read_app(|app| app.encounters.draft_uses_creature(id)),
        "the edited creature with the saved hit points joins the open draft by ID"
    );
    shell.click("Undo add Watch Aboleth");
    assert!(!shell.read_app(|app| app.encounters.draft_uses_creature(id)));
    let (second, id) = same_name_package(&mut shell);
    reader_action(&mut shell, "Copy to…");
    wait_for_copy_plan(&mut shell);
    shell.click("Destination");
    shell.capture("book-to-package__05-same-name-destinations__1200x800");
    shell.press("home down");
    shell.update_app(|app| {
        let first = app.campaigns.modules()[0].clone();
        app.campaigns.unregister_module(&first).unwrap();
        app.campaigns.register_module(first).unwrap();
    });
    shell.press("enter");
    wait_for_copy_plan(&mut shell);
    shell.click("Copy");
    wait_for_copy(&mut shell);
    assert!(second.join("Watch Aboleth.md").is_file());
    let campaign = crate::content_workspace::CampaignDocument::load(&shell.campaign()).unwrap();
    let choice = campaign
        .selections
        .iter()
        .find(|s| s.package.id == Some(id))
        .unwrap();
    assert_eq!(choice.name.as_deref(), Some("Ashen Marches"));

    shell.click("Copy again to…");
    shell.wait_until("new destination prompt", |root| {
        root.app.copy_dialog.as_ref().is_some_and(|d| !d.busy())
    });
    shell.expect_words("Choose a destination first.");
    assert!(!shell.has_text(|words| words.contains("already exists")));
    shell.expect_unclipped("Copy");
    shell.type_text("River Watch");
    shell.press("enter");
    assert!(
        shell.read_app(|app| app.copy_dialog.as_ref().is_some_and(|d| {
            d.name() == "River Watch" && d.destination().is_none() && d.completed().is_none()
        }))
    );
    shell.click_through(&["Destination", "Campaign · Hollow Keep"]);
    wait_for_copy_plan(&mut shell);
    let hollow = shell.read_app(|app| {
        app.campaigns
            .all()
            .iter()
            .find(|c| c.name == "Hollow Keep")
            .unwrap()
            .path
            .clone()
    });
    let moved = hollow.with_extension("moved");
    std::fs::rename(&hollow, &moved).unwrap();
    std::fs::create_dir(&hollow).unwrap();
    shell.click("Copy");
    assert!(
        std::fs::read_dir(&hollow).unwrap().next().is_none(),
        "the replacement folder stays empty"
    );
    assert!(
        shell.has_text(|line| line.contains("Cannot find Campaign.md")),
        "the missing owner is named"
    );
    std::fs::remove_dir(&hollow).unwrap();
    std::fs::rename(&moved, &hollow).unwrap();
    shell.click("id:copy-retry");
    wait_for_copy_plan(&mut shell);
    shell.click("Copy");
    wait_for_copy(&mut shell);
    shell.expect_no_target("Edit the copy", "Hollow Keep is not active");
    shell.expect_words("Open Hollow Keep to edit this copy.");
    assert!(shell.has_text(|words| words.ends_with("River Watch.md")));
    assert_eq!(shell.campaign().name, crate::fixtures::CAMPAIGN);
    shell.capture("book-to-package__06-copy-other-campaign__1200x800");

    let active = shell.campaign();
    let manifest = active.path.join("Campaign.md");
    let partial = std::fs::read(&manifest).unwrap();
    crate::content_workspace::use_in_campaign(&active, id, "Ashen Marches", None).unwrap();
    let before = std::fs::read(&manifest).unwrap();
    shell.click("Copy again to…");
    shell.wait_until("whole package choices", |root| {
        root.app.copy_dialog.as_ref().is_some_and(|d| !d.busy())
    });
    shell.click_through(&["Destination", "Package · other-ashes · Ashen Marches"]);
    wait_for_copy_plan(&mut shell);
    shell.expect_no_target(
        "Choose for this campaign",
        "all future notes are already included",
    );
    shell.expect_words("The campaign already includes every entry in this package.");
    std::fs::write(&manifest, &partial).unwrap();
    shell.click("Copy");
    assert!(!second.join("River Watch.md").exists());
    assert_eq!(std::fs::read(&manifest).unwrap(), partial);
    shell.expect_contains("Campaign.md changed on disk");
    std::fs::write(&manifest, &before).unwrap();
    shell.click("id:copy-retry");
    wait_for_copy_plan(&mut shell);
    shell.click("Copy");
    wait_for_copy(&mut shell);
    assert!(second.join("River Watch.md").is_file());
    assert_eq!(std::fs::read(manifest).unwrap(), before);

    shell.click("Close");
    let target = second_campaign(&mut shell, "Hollow Keep", "hollow-keep-east");
    let spare =
        crate::library::create_module(&shell.home().join("spare"), "Spare", "spare").unwrap();
    let explicit = spare.id;
    shell.update_app(|app| app.campaigns.register_module(spare).unwrap());
    let manifest = active.path.join("Campaign.md");
    let text = std::fs::read_to_string(&manifest).unwrap().replace(
        "## Packages",
        "## Packages\n\n- [x] Guide\n  - Only: [[Goblin]]",
    );
    std::fs::write(&manifest, text).unwrap();
    shell.show_page(Page::Campaign);
    shell.expect_campaign_content();
    shell.click(&format!("id:content-use-{explicit}"));
    let selected = |shell: &mut Shell| {
        shell.read_app(|app| {
            (
                app.campaign_content.selection_draft(),
                app.campaign_content
                    .package_rows(&app.campaigns)
                    .iter()
                    .find(|row| row.id == explicit)
                    .map(|row| row.checked),
            )
        })
    };
    assert_eq!(
        selected(&mut shell),
        (Some(active.id), Some(true)),
        "start with an unsent explicit choice"
    );
    library(&mut shell);
    search(&mut shell, "Aboleth");
    open_row(&mut shell, "Aboleth · ");
    reader_action(&mut shell, "Copy to…");
    shell.click_through(&["Destination", "Campaign · hollow-keep-east · Hollow Keep"]);
    wait_for_copy_plan(&mut shell);
    let moved = target.path.with_extension("moved");
    std::fs::rename(&target.path, &moved).unwrap();
    std::fs::create_dir(&target.path).unwrap();
    let roots = shell.read_app(|app| {
        app.campaigns
            .all()
            .iter()
            .map(|c| c.path.clone())
            .chain(app.campaigns.modules().iter().map(|m| m.path.clone()))
            .chain([moved])
            .collect::<Vec<_>>()
    });
    let files = || {
        let mut files = Vec::new();
        for root in &roots {
            notes_in(root, &mut files);
        }
        files.sort();
        files
    };
    let before = files();
    shell.click("Copy");
    assert!(
        files() == before,
        "a refused copy leaves all campaigns and packages intact"
    );
    assert_eq!(
        selected(&mut shell),
        (Some(active.id), Some(true)),
        "refusal keeps the unsent package selection"
    );
}

#[test]
fn two_paused_copies_keep_their_inputs_after_a_move() {
    let mut shell = Shell::sized("paused-copies", Seed::Campaign, 960., 640.);
    library(&mut shell);
    let root = package_folder(&mut shell);
    for (name, copy) in [("Ash Exposure", "First copy"), ("Ashfall", "Second copy")] {
        shell.replace_in("id:library-search", name);
        shell.click_starting(&format!("{name} · "));
        shell.click("Copy to…");
        shell.replace_in("Copy name", copy);
        shell.click("Keep draft");
    }
    shell.update_and_notify(|root| root.checkpoint());
    let mut shell = shell.restart("paused-copies", Exit::Crash);
    shell.press("escape");
    let path = root.join("Rules/Ash Exposure.md");
    std::fs::rename(&path, root.join("Moved.md")).unwrap();
    let menu = "Draft saved locally";
    for (file, copy) in [
        ("Rules/Ash Exposure.md", "First copy"),
        ("Spells/Ashfall.md", "Second copy"),
    ] {
        shell.click(menu);
        if copy == "First copy" {
            shell.press("end");
            shell.capture("paused-copies__01-resume__960x640");
            shell.press("home enter");
        } else {
            shell.click_starting(&format!("Copy · ashen-marches/{file} → Campaign"));
        }
        assert_eq!(
            shell
                .read_app(|app| app.copy_dialog.as_ref().map(|d| d.name().to_owned()))
                .as_deref(),
            Some(copy),
            "resume the selected copy"
        );
        if copy == "First copy" {
            shell.click_through(&["Discard draft", "Undo discard"]);
            assert_eq!(
                shell.read_app(|app| app.copy_dialog.as_ref().unwrap().name().to_owned()),
                copy,
                "Undo restores the moved source’s fields"
            );
        }
        shell.press("escape");
        assert!(
            !shell.campaign().path.join(format!("{copy}.md")).exists(),
            "resume does not create a file"
        );
    }
}

#[test]
fn a_waiting_source_can_be_copied_and_retired_while_another_is_open() {
    let mut shell = Shell::new("waiting-source", Seed::Campaign);
    library(&mut shell);
    shell.replace_in("id:library-search", "Ash Exposure");
    shell.click_starting("Ash Exposure · ");
    shell.click("Edit Markdown");
    let draft = format!("{}\nThe road is closed.", shell.library_draft());
    shell.update_and_notify(|root| {
        root.app.library.edit_draft(&draft);
        root.checkpoint();
    });
    shell.update_app(|app| {
        let module = app.campaigns.modules()[0].clone();
        app.campaigns.unregister_module(&module).unwrap();
    });
    let mut shell = shell.restart("waiting-source", Exit::Crash);
    library(&mut shell);
    shell.replace_in("id:library-search", "Captain Varra");
    shell.click_starting("Captain Varra · ");
    shell.click("Edit Markdown");
    shell.update_and_notify(|root| {
        root.app.library.edit_draft("A second edit");
        root.checkpoint();
    });
    shell.click("Drafts saved locally");
    shell.click("Review Ashen Marches · Rules/Ash Exposure.md");
    shell.click("Copy draft");
    shell.expect_clipboard(&draft, "copy the exact missing source");
    shell.click("Discard draft");
    shell.click_starting("Undo discard of Ashen Marches");
    assert_eq!(
        shell.library_draft(),
        "A second edit",
        "Undo keeps the live editor"
    );
    shell.update_and_notify(|root| {
        root.app.library.discard();
        root.checkpoint();
    });
    shell.click("Draft saved locally");
    shell.expect_target(
        "Review Ashen Marches · Rules/Ash Exposure.md",
        "the first source remains reachable",
    );
}

#[test]
fn copy_retries() {
    let mut shell = Shell::new("copy-retries", Seed::Campaign);
    copy_aboleth(&mut shell);
    let package = package_folder(&mut shell);
    let broken = package.join("Creatures/Broken.md");
    let invalid = "---\nsplat_id: [\n---\n";
    std::fs::write(&broken, invalid).unwrap();
    let previous = shell.read_app(|app| app.copy_dialog.as_ref().unwrap().approval().unwrap());
    let inspected = crate::copy_dialog::INSPECTIONS.get();
    shell.click_through(&["Destination", "Package · Ashen Marches"]);
    wait_for_copy_plan(&mut shell);
    let walks = splat::content::work::folders_walked();
    for n in 0..20 {
        shell.replace_in("Copy name", &format!("River Watch {n}"));
        shell.replace_in("Folder", &format!("Watch {n}"));
    }
    assert_eq!(
        splat::content::work::folders_walked(),
        walks,
        "typing must not walk the destination"
    );
    assert_eq!(
        crate::copy_dialog::INSPECTIONS.get(),
        inspected + 1,
        "one background walk for the new destination"
    );
    shell.click("Folder");
    shell.press("ctrl-a backspace");
    shell.replace_in("Copy name", "River Watch");
    wait_for_copy_plan(&mut shell);
    let manifest = shell.campaign().path.join("Campaign.md");
    let campaign = std::fs::read(&manifest).unwrap();
    let file = package_folder(&mut shell).join("River Watch.md");
    let before = shell.read_app(|app| app.library.total());
    let submit = |shell: &mut Shell, approval| {
        shell.update_app(|app| {
            app.copy_dialog
                .as_mut()
                .unwrap()
                .create(approval, &app.campaigns);
        });
        assert!(!file.exists());
        assert_eq!(std::fs::read(&manifest).unwrap(), campaign);
        assert!(shell.read_app(|app| app.copy_dialog.as_ref().unwrap().plan().is_some()));
    };
    submit(&mut shell, &previous);
    let chosen = shell.read_app(|app| app.copy_dialog.as_ref().unwrap().approval().unwrap());
    shell.click("Choose for this campaign");
    submit(&mut shell, &chosen);
    let owner = package.join("Package.md");
    let valid = std::fs::read(&owner).unwrap();
    std::fs::write(&owner, invalid).unwrap();
    shell.click("Copy");
    assert!(!file.exists(), "a broken package manifest blocks Copy");
    assert!(
        shell.has_text(|words| words.contains("Package.md")),
        "identify the damaged manifest"
    );
    std::fs::remove_file(&broken).unwrap();
    std::fs::write(&owner, valid).unwrap();
    shell.click("id:copy-retry");
    wait_for_copy_plan(&mut shell);
    shell.click("Choose for this campaign");
    std::fs::write(&manifest, "Campaign note under repair.").unwrap();
    shell.click("Copy");
    let written = std::fs::read(&file).expect("the package copy was saved");
    shell.expect_no_target("id:copy-create", "the copy is complete");
    shell.expect_unclipped("Try again to choose for this campaign");
    shell.capture("copy-retries__01-choice-failed__1200x800");
    std::fs::write(&manifest, &campaign).unwrap();
    let mut changed = written.clone();
    changed.extend_from_slice(
        b"
A new paragraph from outside.
",
    );
    std::fs::write(&file, &changed).unwrap();
    shell.click("Try again to choose for this campaign");
    shell.expect_contains("River Watch.md changed since the copy was saved.");
    assert_eq!(std::fs::read(&manifest).unwrap(), campaign);
    assert_eq!(std::fs::read(&file).unwrap(), changed);
    shell.expect_unclipped("Try again to choose for this campaign");
    std::fs::write(&file, &written).unwrap();
    let package_files = || {
        let mut files = Vec::new();
        notes_in(&package, &mut files);
        files.sort();
        files
    };
    let saved_files = package_files();
    shell.click("Try again to choose for this campaign");
    shell.expect_no_target(
        "Try again to choose for this campaign",
        "the campaign choice now stands",
    );
    shell.expect_contains("Chosen for this campaign.");
    assert_ne!(std::fs::read(&manifest).unwrap(), campaign);
    assert_eq!(std::fs::read(&file).unwrap(), written);
    shell.click("Close");
    loaded(&mut shell);
    assert_eq!(shell.read_app(|app| app.library.total()), before + 1);
    assert!(
        package_files() == saved_files,
        "retrying the campaign choice leaves every package file unchanged"
    );
    shell.click("Undo copy River Watch to Ashen Marches");
    assert!(!file.exists());
    assert_eq!(
        std::fs::read(&manifest).unwrap(),
        campaign,
        "one Undo for the whole copy"
    );

    loaded(&mut shell);
    std::fs::write(&broken, invalid).unwrap();
    search(&mut shell, "Aboleth");
    open_row(&mut shell, "Aboleth · ");
    reader_action(&mut shell, "Copy to…");
    shell.click_through(&["Destination", "Package · Ashen Marches"]);
    shell.replace_in("Copy name", "River Watch");
    wait_for_copy_plan(&mut shell);
    shell.click_through(&["Choose for this campaign", "Copy"]);
    assert!(
        file.is_file(),
        "an unrelated broken note allows an independent copy"
    );
    assert_eq!(
        std::fs::read_to_string(&broken).unwrap(),
        invalid,
        "Copy keeps the unrelated broken note"
    );
    assert_eq!(
        std::fs::read(&manifest).unwrap(),
        campaign,
        "Copy with the box off leaves the choices alone"
    );
}

#[test]
fn copy_dependency_retry() {
    let mut shell = Shell::new("copy-dependency-retry", Seed::Campaign);
    let active = shell.campaign();
    let path = active.path.join("Campaign.md");
    let original = std::fs::read_to_string(&path).unwrap();
    let other = original.replace(&active.id.to_string(), &uuid::Uuid::new_v4().to_string());
    assert_ne!(original, other);
    library(&mut shell);
    scope(&mut shell, "Campaign only");
    search(&mut shell, "Captain Varra");
    open_row(&mut shell, "Captain Varra · ");
    std::fs::write(&path, other).unwrap();
    shell.click("Copy to…");
    shell.wait_until("the dependency check stops", |root| {
        root.app.copy_dialog.as_ref().is_some_and(|d| !d.busy())
    });
    let fault = &format!(
        "Campaign.md in {} has a different ID from “{}” in Settings. Check that this is the right folder and restore the campaign’s own Campaign.md before trying again.",
        active.path.display(),
        active.name
    );
    shell.expect_unclipped("Show folder");
    shell.expect_words(fault);
    shell.replace_in("Copy name", "West Watch");
    shell.press("enter");
    assert!(
        shell.shows_text(fault),
        "editing the name must keep the failure"
    );
    assert!(!shell.has_text(|words| words.contains("Checking content dependencies")));
    shell.expect_unclipped("Copy");
    shell.capture("copy-dependency-retry__01-stopped__1200x800");
    std::fs::write(&path, original).unwrap();
    shell.click("id:copy-retry");
    shell.click_through(&["Destination", "Package · Ashen Marches"]);
    wait_for_copy_plan(&mut shell);
    shell.expect_words("Will create Ashen Marches/West Watch.md");
    assert!(!shell.shows_text(fault));
    shell.expect_no_target("id:copy-retry", "the new check succeeded");
}

#[test]
fn copy_to_two_folders() {
    let mut shell = Shell::sized("copy-two-folders", Seed::Campaign, 960., 640.);
    library(&mut shell);
    search(&mut shell, "Aboleth");
    open_row(&mut shell, "Aboleth · ");
    show_action(&mut shell, "Copy to…");
    shell.click("Copy to…");
    let root = shell.campaign().path;
    for folder in ["North", "South"] {
        if folder == "South" {
            shell.click("Copy again to…");
            shell.click_through(&["Destination", "Campaign · The Emberfall Marches"]);
        } else {
            wait_for_copy_plan(&mut shell);
        }
        shell.replace_in("Folder", folder);
        wait_for_copy_plan(&mut shell);
        shell.click("Copy");
        wait_for_copy(&mut shell);
        assert!(root.join(format!("{folder}/Aboleth.md")).is_file());
    }
    shell.click("Close");
    loaded(&mut shell);
    if shell.has_target("1 older result") {
        shell.click("1 older result");
    }
    for folder in ["North", "South"] {
        assert!(shell.shows_text(&format!(
            "Copied “Aboleth” to The Emberfall Marches/{folder}."
        )));
        shell.expect_unclipped(&format!(
            "Undo copy Aboleth to The Emberfall Marches/{folder}"
        ));
        assert!(
            names_starting("Aboleth · Creature")
                .iter()
                .any(|row| row.ends_with(&format!(" · {folder}/"))),
            "the campaign copy names its own folder"
        );
    }
    shell.capture("copy-two-folders__01-two-undos__960x640");
    let south = root.join("South/Aboleth.md");
    let saved = std::fs::read(&south).unwrap();
    let north_undo = "Undo copy Aboleth to The Emberfall Marches/North";
    shell.click(north_undo);
    loaded(&mut shell);
    assert!(!root.join("North/Aboleth.md").exists());
    shell.expect_no_target(north_undo, "the North result ends with its copy");
    assert_eq!(
        std::fs::read(south).unwrap(),
        saved,
        "the South copy is unchanged"
    );
    shell.expect_unclipped("Undo copy Aboleth to The Emberfall Marches/South");

    let path = "South/Aboleth.md";
    let creature =
        splat::content::Entry::parse(path, std::str::from_utf8(&saved).unwrap()).unwrap();
    shell.update_and_notify(|root| {
        root.app.library.open_link_to(creature.id, path, None);
    });
    reader_action(&mut shell, "Make NPC note");
    let undo =
        crate::design::outcome::UndoStep::of(crate::design::outcome::Verb::Create, "Aboleth")
            .label();
    assert!(
        shell.page() == Page::World && shell.has_target(&undo),
        "Library opens the new NPC with creation Undo"
    );
    let id = shell.selected_world_note().unwrap();
    let npc = shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        root.join(&index.items[index.position(id).unwrap()].entry.path)
    });
    shell.capture("copy-two-folders__02-npc-undo__960x640");
    let other = root.join("Harbour.md");
    std::fs::write(&other, format!("[[{id}]]")).unwrap();
    shell.click(&undo);
    assert!(
        npc.exists() && shell.has_text(|line| line.contains("Harbour.md links to this note")),
        "a later link keeps the Library NPC"
    );
    std::fs::write(&other, "The tide turned.").unwrap();
    shell.click(&undo);
    let removed = !npc.exists() && shell.selected_world_note() != Some(id);
    library(&mut shell);
    assert!(
        removed
            && shell.has_target("Undo copy Aboleth to The Emberfall Marches/South")
            && std::fs::read(root.join(path)).unwrap() == saved
            && std::fs::read_to_string(other).unwrap() == "The tide turned.",
        "Undo removes only the Library NPC and leaves the creature and other note intact"
    );
}

fn wait_for_copy(shell: &mut Shell) {
    let done = shell.poll_until(100, |shell| {
        shell.read_app(|app| {
            app.copy_dialog
                .as_ref()
                .is_none_or(|d| d.completed().is_some())
        })
    });
    assert!(done, "the copy is written");
}

#[test]
fn package_folder_copied() {
    fn copy_folder(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).unwrap();
        for file in std::fs::read_dir(from).unwrap() {
            let file = file.unwrap();
            let target = to.join(file.file_name());
            if file.path().is_dir() {
                copy_folder(&file.path(), &target);
            } else {
                std::fs::copy(file.path(), target).unwrap();
            }
        }
    }
    let mut shell = Shell::new("package-folder-copied", Seed::Campaign);
    let original = package_folder(&mut shell);
    let copied = original.with_file_name("ashen-marches-copy");
    copy_folder(&original, &copied);
    library(&mut shell);
    shell.click_through(&["Manage packages…", "Package folder"]);
    shell.insert_text(&copied.to_string_lossy());
    shell.expect_unclipped("Add folder");
    shell.press("enter");
    assert_eq!(
        shell.read_app(|app| app.campaigns.modules().len()),
        1,
        "the copy waits"
    );
    shell.expect_bounds(
        "id:library-copy-technical",
        "the copy's id is under a closed Technical details",
    );
    assert!(
        shell.expect_unclipped("Add folder").bottom() + crate::gui::theme::S
            <= shell.expect_unclipped("Register as a new package").top()
    );
    shell.capture("package-folder-copied__01-copied-package-names-duplicate-identity__1200x800");
    let before = std::fs::read(copied.join("Package.md")).unwrap();
    let ids_of = |folder: &std::path::Path| {
        let (entries, _) = splat::content::read_directory(folder).unwrap();
        let mut ids: Vec<_> = entries
            .into_iter()
            .map(|entry| (entry.path.clone(), entry.id))
            .collect();
        ids.sort();
        ids
    };
    let original_ids = ids_of(&original);
    let modules = |shell: &mut Shell| shell.read_app(|app| app.campaigns.modules().len());
    shell.click_through(&["Register as a new package", "New package name"]);
    shell.press("ctrl-a backspace");
    assert!(
        shown(&mut shell, "Type a name first."),
        "Register says why it waits"
    );
    assert_eq!(modules(&mut shell), 1);
    shell.capture("package-folder-copied__02-copied-package-needs-a-name__1200x800");
    shell.type_text("Ashen Reaches");
    let keeps = "This campaign keeps the original. The copy is registered but not chosen.";
    assert!(shown(&mut shell, keeps) && !shown(&mut shell, "Type a name first."));
    assert!(shell.expect_unclipped("Cancel").right() < shell.expect_unclipped("Register").left());
    shell.capture("package-folder-copied__03-copied-package-new-name__1200x800");
    shell.click("Choose for this campaign");
    let every = "Uses every entry in this package, including future entries.";
    assert!(shown(&mut shell, every) && !shown(&mut shell, keeps));
    shell.capture("package-folder-copied__04-copied-package-use-enabled__1200x800");
    shell.click("Cancel");
    assert!(shell.has_target("Register as a new package"));
    assert!(!shell.has_target("New package name"));
    assert_eq!(modules(&mut shell), 1);
    assert_eq!(std::fs::read(copied.join("Package.md")).unwrap(), before);
    assert!(shown(&mut shell, "This folder is a copy of Ashen Marches."));
    shell.capture("package-folder-copied__05-copied-package-registration-cancelled__1200x800");
    shell.click("Register as a new package");
    if shell.read_app(|app| app.library.forms().0) && shown(&mut shell, every) {
        shell.click("Choose for this campaign");
    }
    assert!(shown(&mut shell, keeps), "the copy is not chosen");
    shell.replace_in("New package name", "Ashen Reaches");
    shell.click("Register");
    loaded(&mut shell);
    let registered = "Registered “Ashen Reaches”, with no entries chosen for this campaign.";
    assert!(
        shown(&mut shell, registered) && shell.has_target("Undo package registration"),
        "the registered copy names its campaign choice: {:?}",
        names_starting("Undo")
    );
    assert_eq!(modules(&mut shell), 2);
    search(&mut shell, "Cinder Wolf");
    let rows = names_starting("Cinder Wolf");
    assert!(
        rows.iter().any(|row| row.contains("Ashen Marches"))
            && rows.iter().any(|row| row.contains("Ashen Reaches")),
        "{rows:?}"
    );
    shell.capture(
        "package-folder-copied__06-copied-package-registered-alongside-original__1200x800",
    );
    let [first, second] = ["Ashen Marches", "Ashen Reaches"].map(|package| {
        rows.iter()
            .find(|row| row.contains(package))
            .unwrap()
            .as_str()
    });
    shell.click_through(&[first, "Bite"]);
    let bite = shell.attack_preview("Bite").expect("the original rolled");
    shell.click(second);
    assert_eq!(
        shell.attack_preview("Bite"),
        None,
        "the copy has not rolled"
    );
    shell.click("Bite");
    let other = shell.attack_preview("Bite").expect("the copy rolled");
    assert_ne!(bite, other);
    shell.click(first);
    shell.expect_unclipped(&bite);
    shell.capture("package-folder-copied__06b-original-bite__1200x800");
    shell.click("Dexterity +2");
    shell.expect_unclipped("id:rail-preview");
    assert_eq!(
        shell.attack_preview("Bite"),
        None,
        "a new check replaces Bite"
    );
    shell.click(second);
    shell.expect_unclipped(&other);
    shell.capture("package-folder-copied__06c-copy-bite__1200x800");
    let (entries, _) = splat::content::read_directory(&copied).unwrap();
    let file = copied.join(
        &entries
            .iter()
            .find(|entry| entry.kind != "package")
            .expect("a copied entry")
            .path,
    );
    let written = std::fs::read(&file).unwrap();
    let mut outside = written.clone();
    outside.extend_from_slice(b"\nAn outside note.\n");
    std::fs::write(&file, &outside).unwrap();
    reload(&mut shell);
    assert!(
        hover_shows(
            &mut shell,
            "Undo package registration",
            crate::content_workspace::UNDO_ENDED_REASON.as_str()
        ),
        "the blocked Undo says why on hover"
    );
    shell.click("Undo package registration");
    loaded(&mut shell);
    assert_eq!(
        modules(&mut shell),
        2,
        "Undo package registration waits for the outside change"
    );
    assert!(shell.has_target("Undo package registration"));
    assert!(shell.has_target(crate::library::USE_COPY));
    assert_eq!(std::fs::read(&file).unwrap(), outside);
    assert!(
        reason_at_result(
            &mut shell,
            "Registered “Ashen Reaches”, with no entries chosen for this campaign."
        ),
        "the blocked Undo's reason is laid out at the result's words"
    );
    shell.capture("package-folder-copied__07-registration-undo-blocked__1200x800");
    std::fs::write(&file, &written).unwrap();
    reload(&mut shell);
    shell.click_through(&["Campaign", "id:campaign-tabs-Packages"]);
    shell.expect_campaign_content();
    assert!(shown(&mut shell, "Ashen Reaches"));
    shell.capture("package-folder-copied__08-campaign-after-copy-registration__1200x800");
    library(&mut shell);
    let campaign = shell.campaign().path;
    let notes = || {
        let mut notes = Vec::new();
        notes_in(&campaign, &mut notes);
        notes.sort();
        notes
    };
    let notes_before = notes();
    shell.click(crate::library::USE_COPY);
    loaded(&mut shell);
    let used = notes();
    let rewritten: Vec<_> = used
        .iter()
        .filter(|now| !notes_before.contains(now))
        .map(|(path, _)| path.clone())
        .collect();
    assert!(
        rewritten
            .iter()
            .any(|path| path.to_string_lossy().contains("Encounters/")),
        "Use the copy in encounters rewrote an encounter: {rewritten:?}"
    );
    shell.click("1 older result");
    assert!(
        shown(&mut shell, crate::library::USE_COPY_RESULT.as_str())
            && shell.has_target("Undo source change")
            && shown(&mut shell, "Registered “Ashen Reaches”.")
            && shell.has_target("Undo package registration"),
        "{:?}",
        names_starting("Undo")
    );
    shell.capture("package-folder-copied__09-copy-entries-used__1200x800");
    let (encounter, written) = used
        .iter()
        .find(|(path, _)| rewritten.contains(path))
        .cloned()
        .expect("the rewritten encounter");
    let mut changed = written.clone();
    changed.extend_from_slice(b"\nAn outside note.\n");
    std::fs::write(&encounter, &changed).unwrap();
    reload(&mut shell);
    assert!(
        reason_at_result(&mut shell, crate::library::USE_COPY_RESULT.as_str()),
        "the blocked source change's reason is laid out at its result's words"
    );
    std::fs::write(&encounter, &written).unwrap();
    reload(&mut shell);
    assert!(
        !reason_at_result(&mut shell, crate::library::USE_COPY_RESULT.as_str()),
        "with the written bytes back, the reason goes"
    );
    open_paused_encounter(&mut shell);
    shell.type_in("Find a creature or party member", "Cinder Wolf");
    assert!(shell.poll_until(100, |shell| shell.has_target("Ashen Reaches")));
    let source = shell.expect_bounds("Ashen Reaches", "a result names the copy");
    let field = shell.expect_bounds("Find a creature or party member", "the search");
    assert!(
        source.left() >= field.left() && source.top() > field.bottom(),
        "the copy's name is on a result under the search: {source:?}"
    );
    shell.capture("package-folder-copied__10-encounter-uses-copy-with-kept-changes__1200x800");
    library(&mut shell);
    shell.click("Undo source change");
    loaded(&mut shell);
    shell.click("Undo package registration");
    loaded(&mut shell);
    assert_eq!(modules(&mut shell), 1);
    assert_eq!(std::fs::read(copied.join("Package.md")).unwrap(), before);
    assert!(!shell.has_target("Undo package registration"));
    let back = notes();
    assert!(
        back == notes_before,
        "Undo source change gives the campaign's files back byte for byte"
    );
    shell.capture("package-folder-copied__11-copied-package-registration-undone__1200x800");

    let hand_edit = crate::content_workspace::patch_fields(
        std::str::from_utf8(&before).unwrap(),
        &[
            (
                "splat_id",
                Some(crate::hermetic::new_uuid().to_string().into()),
            ),
            ("splat_namespace", Some("manual_copy".into())),
            ("splat_key", Some("manual_copy:library".into())),
        ],
    )
    .unwrap();
    std::fs::write(copied.join("Package.md"), hand_edit).unwrap();
    let module = crate::library::local_module(&copied).unwrap();
    shell.update_app(move |app| app.campaigns.register_module(module).unwrap());
    loaded(&mut shell);
    let single = "Make Cinder Wolf.md in ashen-marches-copy/ a separate entry";
    let original_file = original.join("Creatures/Cinder Wolf.md");
    let expect_original = |shell: &mut Shell| {
        assert_eq!(
            shell.read_app(|app| app.library.open_file()).as_ref(),
            Some(&original_file),
            "the original stays open"
        );
    };
    expect_original(&mut shell);
    assert!(
        reader_shows(&mut shell, duplicate_entry().as_str()) && shell.bounds(single).is_some(),
        "{:?}",
        names_starting("Make")
    );
    let repairs = |shell: &mut Shell| {
        let mut choices = names_starting("Make ");
        choices.retain(|name| name != "Make NPC note");
        choices.sort();
        choices.dedup();
        let mut consequences: Vec<String> = shell
            .visible_words()
            .filter(|text| text.starts_with("Bridge Ambush"))
            .collect();
        consequences.sort();
        (choices, consequences)
    };
    let repairs_shown = repairs(&mut shell);
    assert_eq!(
        repairs_shown.0,
        vec![
            "Make Cinder Wolf.md in ashen-marches-copy/ a separate entry".to_owned(),
            "Make Cinder Wolf.md in ashen-marches/ a separate entry".to_owned(),
            format!(
                "Make all {count} files in ashen-marches-copy/ separate entries",
                count = entries
                    .iter()
                    .filter(|entry| entry.kind != "package")
                    .count()
            ),
            format!(
                "Make all {count} files in ashen-marches/ separate entries",
                count = entries
                    .iter()
                    .filter(|entry| entry.kind != "package")
                    .count()
            ),
        ],
        "both folders' repairs"
    );
    assert_eq!(
        repairs_shown.1.len(),
        4,
        "each with its consequence: {:?}",
        repairs_shown.1
    );
    shell.capture("package-folder-copied__12-manifest-only-hand-repair-keeps-both-files__1200x800");
    let reopen_original = |shell: &mut Shell| {
        search(shell, "Cinder Wolf");
        let row = names_starting("Cinder Wolf")
            .into_iter()
            .find(|row| row.contains("· ashen-marches/"))
            .expect("the original's row");
        shell.click(&row);
        loaded(shell);
        expect_original(shell);
    };
    reopen_original(&mut shell);
    assert_eq!(
        repairs(&mut shell),
        repairs_shown,
        "with the same four repairs and their consequences"
    );
    assert!(
        reader_shows(&mut shell, duplicate_entry().as_str()),
        "and the same warning"
    );

    let count = entries
        .iter()
        .filter(|entry| entry.kind != "package")
        .count();
    let all = format!("Make all {count} files in ashen-marches-copy/ separate entries");
    let batch = format!("{count} files in ashen-marches-copy/ are now separate entries.");
    shell.click(&all);
    loaded(&mut shell);
    assert!(
        reader_shows(&mut shell, &batch) && shell.has_target("Undo separate entries"),
        "{:?}",
        names_starting("Undo")
    );
    shell.capture("package-folder-copied__14-copied-folder-identities-repaired-together__1200x800");

    shell.click("Undo separate entries");
    loaded(&mut shell);
    assert!(shell.has_target(single));
    shell.click(&all);
    loaded(&mut shell);
    assert!(reader_shows(&mut shell, &batch));
    let wolf = entries
        .iter()
        .find(|entry| entry.name == "Cinder Wolf")
        .unwrap();
    std::fs::copy(original.join(&wolf.path), copied.join(&wolf.path)).unwrap();
    let on_disk = || {
        entries
            .iter()
            .map(|entry| std::fs::read(copied.join(&entry.path)).unwrap())
            .collect::<Vec<_>>()
    };
    let outside = on_disk();
    reload(&mut shell);
    reopen_original(&mut shell);
    assert!(
        shell.has_target(single)
            && !shell.has_target("Undo separate entries")
            && !reader_shows(&mut shell, &batch),
        "{:?}",
        names_starting("U")
    );
    assert_eq!(on_disk(), outside, "no file changed");
    assert!(
        reader_shows(&mut shell, "Creature · CR 1 · ashen-marches/"),
        "the kind line names the folder that tells the files apart"
    );
    shell.capture(
        "package-folder-copied__16-one-entry-copied-between-registered-packages__1200x800",
    );
    assert_eq!(
        ids_of(&original),
        original_ids,
        "the original keeps its ids"
    );
    open_paused_encounter(&mut shell);
    let roster = shell.update(|root, _, _| {
        let ctx = root.ctx.clone();
        root.app
            .encounters
            .roster_view(&ctx, &root.app.party, true)
            .expect("the roster")
            .rows
            .iter()
            .map(|row| row.name.clone())
            .collect::<Vec<_>>()
    });
    assert!(
        roster
            .iter()
            .filter(|name| name.contains("Cinder Wolf"))
            .count()
            == 2
            && roster.iter().any(|name| name.contains("Ember Cultist")),
        "{roster:?}"
    );
    assert!(
        names_starting("Edit Cinder Wolf").len() == 2,
        "both wolves are readable rows: {:?}",
        names_starting("Edit")
    );
    shell.capture(
        "package-folder-copied__17-manifest-only-hand-repair-keeps-original-roster__1200x800",
    );
}

#[test]
fn package_to_table() {
    let mut shell = Shell::new("package-to-table", Seed::Campaign);
    shell.click_through(&["id:nav-Encounters", "New encounter"]);
    assert!(shell.encounter_editor_open());
    library(&mut shell);
    shell.click("Manage packages…");
    assert!(shell.read_app(|app| app.library.forms().0));
    shell.update(|_, _, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("Copper Coast".into()));
    });
    shell.press("ctrl-v");
    shell.capture("package-to-table__01-create-package-location__1200x800");
    shell.expect_unclipped("Create package");
    shell.press("enter");
    loaded(&mut shell);
    assert!(
        shell.read_app(|app| app
            .campaigns
            .modules()
            .iter()
            .any(|module| module.name == "Copper Coast")),
        "the package is registered"
    );
    shell.type_text("Copper Drake");
    shell.capture("package-to-table__02-new-entry-used-by-default__1200x800");
    shell.click("Create entry");
    loaded(&mut shell);
    shell.expect_library_entry("Copper Drake");
    let package = shell.read_app(|app| {
        app.campaigns
            .modules()
            .iter()
            .find(|module| module.name == "Copper Coast")
            .map(|module| module.path.clone())
            .expect("the package")
    });
    let file = package.join("Creatures/Copper Drake.md");
    let saved = std::fs::read_to_string(&file).expect("the authored creature");
    assert!(
        !saved.contains("Describe the"),
        "instructions never become rules"
    );
    shell.expect_words("No actions yet. Add attacks under Actions.");
    assert!(
        reader_shows(&mut shell, "Creatures/Copper Drake.md"),
        "the reader's file line lays out the new file"
    );
    shell.capture("package-to-table__03-created-entry__1200x800");
    shell.click("Read");
    shell.expect_words("No actions yet. Choose Edit Markdown and add attacks under Actions.");
    shell.click("id:nav-Encounters");
    shell.type_in("Find a creature or party member", "Copper Drake");
    assert!(shell.poll_until(100, |shell| shell.has_target("Add Copper Drake")));
    shell.click("Add Copper Drake");
    assert!(shell.read_app(|app| app.encounters.draft_dirty()));
    assert!(
        !names_starting("Edit Copper Drake").is_empty(),
        "the roster has the new creature: {:?}",
        names_starting("Edit")
    );
    shell.capture("package-to-table__04-new-package-at-the-table__1200x800");
    library(&mut shell);
    if !shell.library_source_open() {
        shell.click("Edit Markdown");
    }
    let text = shell.library_draft();
    let edited = text
        .replace("| Hit Points |  |", "| Hit Points | 22 |")
        .replace("| Armor Class |  |", "| Armor Class | 15 |")
        .replace("| Str | 10 | +0 |", "| Str | 18 | +4 |")
        .replace("| Dex | 10 | +0 |", "| Dex | 14 | +2 |");
    shell.update_app(move |app| app.library.edit_draft(&edited));
    shell.click("id:library-save");
    loaded(&mut shell);
    shell.click("Read");
    assert!(!shell.library_source_open());
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(saved.contains("| Hit Points | 22 |") && saved.contains("| Str | 18 | +4 |"));
    let exact = |shell: &mut Shell, words: &str| {
        let reader = shell.expect_bounds("Read", "the Read tab").left() - px(4.0);
        shell
            .texts()
            .iter()
            .any(|(text, seen)| text == words && seen.left() >= reader)
    };
    assert!(
        exact(&mut shell, "22") && exact(&mut shell, "15"),
        "the reader lays out the creature's HP and AC in view: {:?}",
        shell.visible_words().collect::<Vec<_>>()
    );
    shell.capture("package-to-table__05-new-creature-read__1200x800");
    shell.type_in("id:library-new", "Copper Spark");
    shell.click_through(&["Kind of entry", "Spell", "Create entry"]);
    loaded(&mut shell);
    shell.expect_library_entry("Copper Spark");
    assert!(shell.library_source_open());
    let level = shell
        .read_app(|app| app.library.draft_text().find("| Level |"))
        .expect("the template's Level row");
    let editor = shell.expect_bounds("Markdown editor", "the editor");
    let place = shell.update(move |root, _, cx| {
        let (_, handle) = root.pages.library.editor.as_ref().expect("the editor");
        handle.bounds_at(level, cx)
    });
    assert!(
        place.is_some_and(|place| editor.contains(&place.center())),
        "the Level row is in view: {place:?} in {editor:?}"
    );
    shell.capture("package-to-table__06-new-spell-table-editor__1200x800");
    shell.click("Read");
    assert!(
        shell.read_app(|app| app.library.draft_text().contains("Describe the spell.")),
        "the spell's template words"
    );
    shell.expect_no_target("Markdown editor", "Read closed the editor");
    assert!(
        reader_shows(&mut shell, "Describe the spell."),
        "the reader lays out the spell's words in view: {:?}",
        shell.visible_words().collect::<Vec<_>>()
    );
    let picture = shell.capture_pixels("package-to-table__07-new-spell-table-reader__1200x800");
    let words = shell
        .text_bounds(|text| text == "Describe the spell.")
        .expect("the spell's words laid out in view");
    assert!(
        inked(&picture, words, shell.size().width),
        "the spell's words are drawn in a colour other than the background's: {words:?}"
    );
    shell.expect_words("Range: 60 feet");
    assert!(!shell.shows_text("Spell · Level 1 Evocation"));
    shell.click("id:nav-Encounters");
    shell.replace_in("Encounter name", "Copper Coast patrol");
    shell.update(|root, _, _| {
        let ctx = root.ctx.clone();
        let folder = root.app.campaigns.active_campaign().unwrap().path.clone();
        root.app.encounters.hold_reads = true;
        root.app
            .encounters
            .refresh_content(&ctx, &root.app.campaigns, &folder);
    });
    assert!(
        shell.read_app(|app| app.encounters.busy()),
        "a read is in flight"
    );
    shell.click("Save and start");
    assert!(
        shell.read_app(|app| app.encounters.run().is_none()),
        "no run opened while the read was in flight"
    );
    shell.update_app(|app| app.encounters.hold_reads = false);
    shell.click("Save and start");
    assert!(
        shell.read_app(|app| app.encounters.run().is_some_and(|run| run
            .state()
            .participants
            .iter()
            .any(|p| p.name == "Copper Drake"))),
        "the fight has the new creature"
    );
    let row = names_starting("Copper Drake")
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("the run's row: {:?}", names_starting("C")));
    shell.click(&row);
    shell.click("Stat block");
    let strength = names_starting("Strength");
    let modifier = strength
        .iter()
        .find(|name| name.ends_with("+4"))
        .unwrap_or_else(|| panic!("the panel's Strength check is +4: {strength:?}"))
        .clone();
    let panel = shell.expect_bounds("Stat block", "the panel's tab");
    let cell = shell.bounds(&modifier).expect("the Strength cell");
    assert!(
        cell.left() >= panel.left() && cell.bottom() <= shell.size().height,
        "the ability table is in the panel, in view: {cell:?}"
    );
    let picture =
        shell.capture_pixels("package-to-table__08-authored-creature-beside-run__1200x800");
    assert!(
        inked(&picture, cell, shell.size().width),
        "the Strength modifier is drawn: {cell:?}"
    );
}

fn reason_at_result(shell: &mut Shell, words: &str) -> bool {
    let texts = shell.texts();
    let Some((_, result)) = texts.iter().find(|(text, _)| text == words) else {
        return false;
    };
    texts.iter().any(|(text, seen)| {
        text == crate::content_workspace::UNDO_ENDED_REASON.as_str()
            && seen.left() == result.left()
            && seen.top() > result.bottom()
    })
}

fn hover_shows(shell: &mut Shell, target: &str, words: &str) -> bool {
    let at = shell.expect_bounds(target, "the hovered control").center();
    let to = |shell: &mut Shell, position: gpui::Point<gpui::Pixels>| {
        shell.update(move |_, window, cx| {
            window.dispatch_event(pointer::hover(position), cx);
        });
    };
    let count = |shell: &mut Shell| {
        shell
            .texts()
            .iter()
            .filter(|(text, _)| text == words)
            .count()
    };
    let before = count(shell);
    to(shell, at);
    let mut shown = false;
    for _ in 0..60 {
        shown = count(shell) > before;
        if shown {
            break;
        }
        shell.wait(std::time::Duration::from_millis(50));
    }
    to(shell, gpui::point(px(1.0), px(1.0)));
    shell.settle();
    shown
}

fn reader_text(shell: &mut Shell, name: &str) -> String {
    reader_words(shell, name)
        .into_iter()
        .map(|(words, _)| words)
        .collect::<Vec<_>>()
        .join("\n")
}

fn reader_words(shell: &mut Shell, name: &str) -> Vec<(String, gpui::Bounds<gpui::Pixels>)> {
    open_found(shell, name);
    let edge = shell
        .expect_bounds("id:library-search", "the list column")
        .right();
    let window = shell.size();
    shell
        .texts()
        .into_iter()
        .filter(|(_, bounds)| {
            bounds.left() >= edge
                && bounds.top() >= px(0.0)
                && bounds.bottom() <= window.height
                && bounds.right() <= window.width
        })
        .map(|(words, bounds)| (words.replace('\u{200A}', ""), bounds))
        .collect()
}

#[test]
fn builtin_reader_text() {
    let mut loud = Vec::new();
    let mut shell = Shell::sized("library-reader-text", Seed::Empty, 1200.0, 3000.0);
    library(&mut shell);
    let text = reader_text(&mut shell, "Dragon Orb");
    loud.extend(
        crate::gui::pages::reader::entry::quiet_frame(&mut shell, "the Library reader").err(),
    );
    assert!(!text.contains("Source classification"), "{text}");
    assert!(!text.contains("wondrous item · artifact"), "{text}");
    let identity = text.find("(Requires Attunement)").expect("the book's line");
    assert!(
        identity < text.find("An orb is an etched crystal").unwrap(),
        "{text}"
    );
    let text = reader_text(&mut shell, "Wizard");
    assert!(text.contains("Class features"), "{text}");
    let line = |text: &str, words: &str| {
        text.split('\n')
            .collect::<Vec<_>>()
            .iter()
            .rposition(|line| *line == words)
            .unwrap_or_else(|| panic!("no line {words:?}: {text}"))
    };
    assert!(line(&text, "Arcane Recovery") < line(&text, "Signature Spells"));
    assert!(text.contains("Wizard Spell List"), "{text}");
    assert!(text.contains("Wizard Progression"), "{text}");
    assert_eq!(text.matches("Wizard Features").count(), 1, "{text}");
    assert!(!text.contains("Class table"), "{text}");
    assert!(text.contains("Primary ability\nIntelligence"), "{text}");
    assert!(text.contains("Option A\n"), "{text}");
    assert!(text.contains("Option B\n55 GP"), "{text}");
    let text = reader_text(&mut shell, "College of Lore");
    assert!(text.contains("Subclass features"), "{text}");
    assert!(text.contains("Cutting Words"), "{text}");
    let text = reader_text(&mut shell, "Barbarian");
    assert!(text.contains("Primary ability\nStrength"), "{text}");
    assert!(text.contains("Starting equipment"), "{text}");
    assert!(!text.contains("dnd2024:class_features/"), "{text}");
    assert!(line(&text, "Rage") < line(&text, "Relentless Rage"));
    assert_eq!(text.matches("Barbarian Features").count(), 1, "{text}");
    shell.press("ctrl-k");
    shell.expect_index();
    shell.type_text("Dragon Orb");
    assert!(
        shell.read_app(|app| app.campaigns.active_campaign().is_none()
            && matches!(
                app.lookup.showing(),
                crate::lookup::panel_view::Showing::Entry(_)
            )),
        "Lookup shows an entry with no campaign open"
    );
    loud.extend(
        crate::gui::pages::reader::entry::quiet_frame(&mut shell, "Lookup, no campaign").err(),
    );
    {
        let mut shell = Shell::new("library-reader-text", Seed::Empty);
        library(&mut shell);
        shell.press("ctrl-k");
        shell.expect_index();
        let wizard = shell.update(|root, _, cx| {
            let index = root.app.lookup.index().unwrap();
            let wizard = index
                .items
                .iter()
                .find(|item| item.entry.name == "Wizard")
                .unwrap()
                .entry
                .id;
            let crate::gui::SplatRoot { app, ctx, .. } = root;
            app.lookup
                .open_note_link(&format!("{wizard}#Class features"), None, ctx);
            cx.notify();
            wizard
        });
        shell.settle();
        let at = shell.update(|root, _, _| root.pages.lookup.jump.scroll(wizard).offset().y);
        assert!(
            shell.read_app(|app| app.campaigns.active_campaign().is_none()) && at < px(-200.),
            "Lookup with no campaign scrolls to a followed link's heading: {at:?}"
        );
    }
    assert!(!text.contains("Class table"), "{text}");
    for width in [1200.0, 960.0] {
        let mut shell = Shell::sized("library-reader-text", Seed::Empty, width, 3000.0);
        library(&mut shell);
        let words = reader_words(&mut shell, "Vampire Familiar");
        let text = words
            .iter()
            .map(|(words, _)| words.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(text.matches("65 (10d8 + 20)").count(), 1, "{text}");
        for expected in [
            "ARMOR CLASS",
            "STR",
            "Save +5",
            "Vampiric Connection.",
            "Deathless Agility.",
            "except from its vampire master",
        ] {
            assert!(
                text.contains(expected),
                "Missing {expected} at {width}: {text}"
            );
        }
        let tile = shell.expect_bounds("Umbral Dagger", "the Umbral Dagger tile");
        assert!(
            words
                .iter()
                .any(|(words, bounds)| words == "Umbral Dagger" && tile.contains(&bounds.origin)),
            "the tile shows its title at {width}: {tile:?}"
        );
        for duplicate in [
            "Creature data",
            "Abilities data",
            "Stats data",
            "MOD SAVE",
            "AC 15",
        ] {
            assert!(!text.contains(duplicate), "{duplicate}: {text}");
        }
    }
    let text = reader_text(&mut shell, "Adult Bronze Dragon");
    assert!(text.contains("Spellcasting."), "{text}");
    assert!(!text.contains("^splat-"), "{text}");
    assert!(!text.split('\n').any(|line| line == "Rule"), "{text}");
    loud.extend(
        crate::gui::pages::reader::entry::quiet_frame(
            &mut shell,
            "the Library reader, a creature that casts",
        )
        .err(),
    );
    assert_eq!(loud, Vec::<String>::new(), "each host's quiet frame");
}

#[test]
fn a_spell_description_link_comes_into_view_on_tab() {
    let mut shell = Shell::sized("library-spell-links", Seed::Campaign, 1200.0, 520.0);
    let path = package_folder(&mut shell).join("Creatures/Ember Cultist.md");
    let cultist = std::fs::read_to_string(&path).unwrap().replace(
        "The cultist casts Ashfall, using Wisdom as the spellcasting ability.",
        "In addition to Ashfall, the cultist casts the following spells:\n\nAt Will: Light, Mage Hand, Prestidigitation",
    );
    std::fs::write(path, cultist).unwrap();
    library(&mut shell);
    scope(&mut shell, "All sources");
    let link_id = || {
        crate::gui::kit::probe::unique_name(|name| {
            name.starts_with("id:") && name.ends_with("spell-link-0")
        })
    };
    open_found(&mut shell, "Mage");
    assert!(
        link_id().is_none(),
        "the Mage already lists Fireball and does not need the campaign copy"
    );
    open_found(&mut shell, "Ember Cultist");
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    let column = shell.read(|root| root.pages.library.reader_scroll.bounds());
    let id = link_id().expect("the Spell descriptions link");
    assert!(
        shell
            .bounds(&id)
            .is_some_and(|place| place.top() >= column.bottom()),
        "the link starts out of view"
    );
    for _ in 0..80 {
        shell.press("tab");
        let focused = crate::gui::kit::probe::unique_name(|name| {
            name.starts_with(crate::gui::kit::markdown::FOCUSED)
        });
        if let Some(focused) = focused {
            let place = shell.bounds(&focused).expect("the focused control");
            assert!(
                place.top() >= column.top() && place.bottom() <= column.bottom(),
                "{focused} is in view: {place:?} in {column:?}"
            );
            if shell.bounds(&id) == Some(place) {
                assert_eq!(
                    focused,
                    format!("{}Ashfall", crate::gui::kit::markdown::FOCUSED)
                );
                return;
            }
        }
    }
    panic!("Tab never reached the Spell descriptions link");
}

fn follow_missing_heading(shell: &mut Shell) -> (std::path::PathBuf, String) {
    let path = package_folder(shell).join("Rules/Ash Exposure.md");
    let spell = package_folder(shell).join("Spells/Ashfall.md");
    let old = std::fs::read_to_string(&spell).unwrap();
    let mut text = std::fs::read_to_string(&path).unwrap();
    let id = splat::content::Entry::parse("Spells/Ashfall.md", &old)
        .unwrap()
        .id;
    text.push_str(&format!("\n\n[[{id}#Lantern ford|Find ford]]\n"));
    std::fs::write(path, text).unwrap();
    library(shell);
    scope(shell, "Ashen Marches");
    open_row(shell, "Ash Exposure · ");
    let at = shell.expect_bounds(Query::link("Find ford"), "the heading link");
    shell.click_at(at.center());
    (spell, old)
}

fn a_missing_heading_ends_and_a_disk_edit_cannot_revive_it() {
    let mut shell = Shell::new("library-navigation", Seed::Campaign);
    let (spell, old) = follow_missing_heading(&mut shell);
    shell.expect_library_entry("Ashfall");
    let wanted = |shell: &mut Shell| shell.read(|root| root.pages.library.asked.pending());
    let offset = |shell: &mut Shell| shell.read(|root| root.pages.library.reader_scroll.offset().y);
    assert_eq!(offset(&mut shell), px(0.), "the link moved nothing");
    assert_eq!(wanted(&mut shell), None);
    for (key, note) in [("alt-left", "Ash Exposure"), ("alt-right", "Ashfall")] {
        shell.press(key);
        shell.expect_library_entry(note);
        assert_eq!(wanted(&mut shell), None);
    }
    shell.press("alt-left");
    shell.click(Query::link("Find ford"));
    assert_eq!(wanted(&mut shell), None);
    let fill = "Trail conditions.\n\n".repeat(70);
    std::fs::write(spell, format!("{old}\n\n{fill}### Lantern ford\n\n{fill}")).unwrap();
    reload(&mut shell);
    assert!(
        offset(&mut shell) > px(-500.),
        "adding a missing heading on disk does not request a jump"
    );
    search(&mut shell, "Fireball");
    assert_eq!(open_name(&mut shell), None);
    assert_eq!(wanted(&mut shell), None);
    scope(&mut shell, "All sources");
    search(&mut shell, "Fireball");
    open_row(&mut shell, "Fireball · Spell · Level 3 · Campaign");
    shell.expect_library_entry("Fireball");
    assert_eq!(wanted(&mut shell), None);
}

fn a_second_copy_with_the_heading_does_not_jump() {
    let mut shell = Shell::new("library-navigation", Seed::Campaign);
    let (spell, old) = follow_missing_heading(&mut shell);
    shell.expect_library_entry("Ashfall");
    let second = spell.with_file_name("Ashfall Copy.md");
    let fill = "Trail conditions.\n\n".repeat(70);
    let renamed = crate::content_workspace::patch_fields(
        &old,
        &[("splat_name", Some("Ashfall Copy".into()))],
    )
    .unwrap();
    std::fs::write(
        second,
        format!(
            "{renamed}\n\n[[#Lantern ford|Down to the ford]]\n\n{fill}### Lantern ford\n\n{fill}"
        ),
    )
    .unwrap();
    reload(&mut shell);
    shell.expect_library_entry("Ashfall");
    open_row(&mut shell, "Ashfall Copy · ");
    shell.expect_library_entry("Ashfall Copy");
    let end = shell.read(|root| root.pages.library.reader_scroll.offset().y);
    assert!(
        end > px(-500.),
        "selecting a second file with the same id must not scroll to the first file's missing heading"
    );
    let at = shell.expect_bounds(Query::link("Down to the ford"), "the heading link");
    shell.click_at(at.center());
    let down = shell.read(|root| root.pages.library.reader_scroll.offset().y);
    assert_eq!(
        (open_name(&mut shell).as_deref(), down < px(-500.)),
        (Some("Ashfall Copy"), true),
        "a link to a heading of the copy stays in the copy and goes to the heading: {down:?}"
    );
}

fn a_request_for_an_unpainted_entry_ends_with_a_form() {
    let mut shell = Shell::new("library-navigation", Seed::Campaign);
    let path = package_folder(&mut shell).join("Rules/Ash Exposure.md");
    let spell = package_folder(&mut shell).join("Spells/Ashfall.md");
    let full = std::fs::read_to_string(&path).unwrap();
    let id = splat::content::Entry::parse("Rules/Ash Exposure.md", &full)
        .unwrap()
        .id;
    let head = &full[..full.find("# Ash Exposure").unwrap()];
    std::fs::write(&path, format!("{head}# Ash Exposure\n")).unwrap();
    let source = std::fs::read_to_string(&spell).unwrap();
    std::fs::write(&spell, format!("{source}\n\n[[{id}#Beacon|Find beacon]]\n")).unwrap();
    let filler = "Out on the road.\n\n".repeat(70);
    let copy = format!("{full}\n\n{filler}### Beacon\n\nThe gate opened.\n\n{filler}")
        .replace("Ash Exposure", "Ash Exposure copy");
    std::fs::write(path.with_file_name("Ash Exposure copy.md"), copy).unwrap();
    let copy_path = "Rules/Ash Exposure copy.md";
    library(&mut shell);
    scope(&mut shell, "Ashen Marches");
    let scroll = shell.read(|root| root.pages.library.reader_scroll.clone());
    let press = |shell: &mut Shell| {
        shell.click_starting("All kinds ");
        search(shell, "Ashfall");
        open_row(shell, "Ashfall · ");
        let at = shell.expect_bounds(Query::link("Find beacon"), "the heading link");
        shell.click_at(at.center());
        shell.expect_library_entry("Ash Exposure");
        assert_eq!(
            (
                scroll.offset().y,
                shell.read(|root| root.pages.library.asked.pending())
            ),
            (px(0.), Some((id, "Beacon".to_owned()))),
            "the rule opens at its top, and no Reader of it ends the request"
        );
    };
    press(&mut shell);
    shell.update_and_notify(|root| {
        assert!(root.app.library.open_link_to(id, copy_path, None));
    });
    shell.expect_library_entry("Ash Exposure copy");
    let beacon = shell.shows_text("Beacon");
    assert_eq!(
        (
            scroll.offset().y,
            beacon,
            shell.read(|root| root.pages.library.asked.pending())
        ),
        (px(0.), false, None),
        "a second file with the rule's id opens at its top, and the request ends"
    );
    press(&mut shell);
    shell.click("New entry");
    assert!(shell.read_app(|app| app.library.forms().1));
    shell.click("id:library-new-cancel");
    assert_eq!(
        shell.read(|root| root.pages.library.asked.pending()),
        None,
        "the form ended the request"
    );
    std::fs::write(
        &path,
        format!("{full}\n\n{filler}### Beacon\n\nThe gate opened.\n\n{filler}"),
    )
    .unwrap();
    reload(&mut shell);
    search(&mut shell, "Ash Exposure");
    open_row(&mut shell, "Ash Exposure · ");
    shell.expect_library_entry("Ash Exposure");
    let beacon = shell.shows_text("Beacon");
    assert_eq!(
        (scroll.offset().y, beacon),
        (px(0.), false),
        "the request ended with the form, so the rule opens at its top"
    );
}

#[test]
fn reader_more_follows_the_open_file() {
    let mut previous_editor = px(0.);
    for (w, h) in [
        (960, 640),
        (960, 1080),
        (1200, 800),
        (1920, 1080),
        (1920, 2160),
        (3840, 2160),
    ] {
        let mut shell = Shell::sized("library-more", Seed::Campaign, w as f32, h as f32);
        let editor_beside_lookup = |shell: &mut Shell, previous: &mut gpui::Pixels| {
            reader_action(shell, "Edit Markdown");
            assert!(shell.library_source_open());
            let editor = shell.expect_unclipped("Markdown editor");
            assert!(
                editor.size.width >= *previous,
                "the source editor beside Lookup shrank from {previous:?} to {editor:?} at {w}×{h}"
            );
            *previous = editor.size.width;
            shell.capture(&format!("library-more__03-source-beside-lookup__{w}x{h}"));
            shell.press("ctrl-tab");
            assert!(!shell.library_source_open());
        };
        library(&mut shell);
        scope_label_fits(&mut shell, "Available here");
        let open = |shell: &mut Shell, name: &str, key: &str| {
            shell.update_app(|app| {
                assert!(app.library.open_link_to(
                    crate::fixtures::module_entry_id(key),
                    &format!("Creatures/{name}.md"),
                    None
                ));
            });
            shell.expect_library_entry(name);
        };
        open(&mut shell, "Cinder Wolf", "cinder_wolf");
        open(&mut shell, "Ember Cultist", "ember_cultist");
        let sections = shell.bounds("column library_sections");
        if sections.is_some() {
            shell.expect_no_target("Section", "the visible column replaces the picker");
        } else {
            shell.expect_unclipped("Section");
        }
        let scope_picker = shell.expect_unclipped("What the Library shows");
        shell.expect_unclipped("Start a fight with Ember Cultist");
        let challenge = shell
            .text_bounds(|s| s == "Challenge")
            .expect("the last stat");
        let actions = shell
            .text_bounds(|s| s == "Actions")
            .expect("the rules heading");
        if w >= 1920 {
            assert!(
                actions.left() >= challenge.right() && actions.top() < challenge.top(),
                "rules start beside the stats: {challenge:?}, {actions:?}"
            );
            assert!(shell.has_target("Open in Lookup"));
            shell.expect_no_target("id:library-more", "the whole toolbar fits");
            shell.capture(&format!("library-more__01-reader-actions__{w}x{h}"));
            shell.click("Open in Lookup");
            shell.expect_index();
            search(&mut shell, "Cinder Wolf");
            open_row(&mut shell, "Cinder Wolf · ");
            let art = shell.expect_unclipped("Ember Cultist");
            let title = shell.text_bounds(|text| text == "Ember Cultist").unwrap();
            assert!(
                art.right() - title.left() <= crate::gui::theme::READER_MEASURE,
                "the Lookup picture stays within the text measure"
            );
            shell.capture(&format!("library-more__02-beside-lookup__{w}x{h}"));
            assert!(sections.is_some() && shell.has_target("column library_sections"));
            editor_beside_lookup(&mut shell, &mut previous_editor);
            continue;
        }
        assert!(
            actions.top() >= challenge.bottom() && actions.left() == challenge.left(),
            "rules follow the stats in one column at {w}×{h}: {challenge:?}, {actions:?}"
        );
        shell.click("id:library-more");
        shell.capture(&format!("library-more__01-reader-actions__{w}x{h}"));
        shell.press("alt-left");
        shell.expect_library_entry("Cinder Wolf");
        shell.click("id:library-more");
        shell.press("alt-right");
        shell.expect_library_entry("Ember Cultist");
        shell.click("id:library-more");
        assert!(shell.has_target("Open in Lookup"));
        shell.press("end");
        shell.update_then_press(
            |root, _, _| {
                assert!(root.app.library.open_link_to(
                    crate::fixtures::module_entry_id("cinder_wolf"),
                    "Creatures/Cinder Wolf.md",
                    None
                ));
            },
            "enter",
        );
        shell.expect_library_entry("Cinder Wolf");
        assert!(!shell.read_window(crate::gui::kit::menu::any_open));
        assert!(!shell.lookup_open());
        shell.update_unsettled(|root, window, cx| root.lookup_key(window, cx));
        shell.display_frame(std::time::Duration::from_millis(16));
        assert!(shell.lookup_open());
        let more = shell.expect_bounds("id:library-more", "More beside Lookup");
        if w == 960 {
            shell.expect_no_target("id:library-back", "Back stays in the window header");
        }
        if w == 1200 {
            assert!(sections.is_some());
            shell.expect_no_target(
                "column library_sections",
                "the reader keeps its width beside Lookup",
            );
            let section = shell.expect_unclipped("Section");
            let scope = shell.expect_unclipped("What the Library shows");
            assert!(
                section.top() >= scope.bottom() && section.left() == scope.left(),
                "the folded column stacks the section picker below the scope at this width"
            );
            assert_eq!(
                scope_picker.top(),
                shell.expect_unclipped("What the Library shows").top(),
                "opening Lookup keeps the scope picker in place"
            );
            shell.expect_unclipped("Start a fight with Cinder Wolf");
            assert_eq!(
                shell.read_root_window(crate::gui::SplatRoot::side_width),
                Some(crate::gui::theme::PANEL_MIN_WIDTH)
            );
        }
        scope_label_fits(&mut shell, "Available here");
        let room = shell
            .expect_unclipped("Search the Library words")
            .size
            .width;
        let hint = shell.read_window(|window, _| {
            crate::gui::kit::measure::width(
                window,
                crate::gui::theme::Type::Body,
                super::list::SEARCH_HINT,
            )
        });
        assert!(
            room >= hint,
            "Library search has {room:?} for a {hint:?} hint at {w}×{h}"
        );
        shell.click("id:library-more");
        let compare = shell.expect_bounds("Open in Lookup", "More stays usable beside Lookup");
        assert!(
            compare.right() <= more.right(),
            "the menu stays in the reader: {compare:?}, {more:?}"
        );
        shell.capture(&format!("library-more__02-beside-lookup__{w}x{h}"));
        shell.press("escape");
        editor_beside_lookup(&mut shell, &mut previous_editor);
        if w == 1200 {
            shell.click("Close Lookup");
            reader_action(&mut shell, "Start a fight with Cinder Wolf");
            assert_eq!(shell.page(), Page::Run);
            assert!(shell.read_run(|run| {
                run.state()
                    .participants
                    .iter()
                    .any(|p| p.name == "Cinder Wolf")
            }));
            let before = shell.read_run(|run| run.state().participants.len());
            library(&mut shell);
            open(&mut shell, "Ember Cultist", "ember_cultist");
            reader_action(&mut shell, "Add Ember Cultist to the fight");
            assert_eq!(shell.page(), Page::Library);
            assert_eq!(
                shell.read_run(|run| run.state().participants.len()),
                before + 1
            );
            let undo = crate::gui::kit::probe::unique_name(|name| {
                name.starts_with("Undo") && name.contains("add Ember Cultist")
            })
            .expect("the run owns Undo after adding from the Library");
            shell.expect_unclipped(&undo);
            open(&mut shell, "Cinder Wolf", "cinder_wolf");
            shell.expect_no_target(&undo, "the wolf did not add the cultist");
            open(&mut shell, "Ember Cultist", "ember_cultist");
            shell.click(&undo);
            assert_eq!(shell.read_run(|run| run.state().participants.len()), before);
            shell.expect_no_target(&undo, "Undo ends the addition");
        }
    }
}
