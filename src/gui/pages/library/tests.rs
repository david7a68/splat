//! Screenshots and interaction tests of the Library page.
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use crate::Page;
use crate::fixtures::Seed;
use crate::gui::harness::{Exit, Query, Shell};
use gpui::px;
use splat::content::creature_filter::{Facet, Filter};
use splat_campaign::file_batch::outside;

fn set_mode(path: &std::path::Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

fn read(path: impl AsRef<std::path::Path>) -> String {
    std::fs::read_to_string(path).unwrap()
}

fn library(shell: &mut Shell) {
    shell.click("Library");
    loaded(shell);
}

pub(crate) fn loaded(shell: &mut Shell) {
    assert!(shell.read_app(|app| app.library.loaded.is_some() && !app.library.loading()));
}

pub(crate) fn scope(shell: &mut Shell, words: &str) {
    shell.click("id:library-scope");
    // The choice ends with its count.
    let choice = shell.target_starting(Query::menu(words));
    shell.click(Query::menu(&choice));
}

/// The last column with ink inside the right edge of `list`, on the middle lines of `field`.
fn arrow_end(
    shell: &mut Shell,
    list: gpui::Bounds<gpui::Pixels>,
    field: gpui::Bounds<gpui::Pixels>,
) -> Option<u32> {
    let picture = shell.screenshot();
    let right = f32::from(list.right()) as u32 - 3;
    let middle = f32::from(field.center().y) as u32;
    let light = |x: &u32| {
        let mut column = (middle - 6..middle + 6).map(|y| picture.get_pixel(*x, y)[0]);
        column.any(|red| red > 100)
    };
    (right - 60..right).rev().find(light)
}

fn scope_label_fits(shell: &mut Shell, label: &str) {
    let room = shell.expect_unclipped("What the Library shows value");
    assert_eq!(shell.expect_unclipped(label), room);
    let width = shell.read_window(|window, _| {
        crate::gui::kit::measure::width(window, crate::gui::theme::Type::Small, label)
    });
    assert!(room.size.width >= width);
}

fn search(shell: &mut Shell, words: &str) {
    if shell.has_target("id:library-search-clear") {
        shell.click("id:library-search-clear");
    }
    shell.click("id:library-search");
    shell.insert_text(words);
    assert_eq!(shell.library_search(), words);
}

/// The entry of the row that the keys act on.
fn ring(shell: &mut Shell) -> Option<String> {
    shell.read(|root| {
        let library = &root.app.library;
        let row = root.pages.library.keys.active(library.found()?.len())?;
        Some(library.entry_row(row, None, &[])?.name)
    })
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

fn caret(shell: &mut Shell) -> usize {
    shell.update(|root, _, cx| root.pages.library.editor.as_ref().unwrap().1.caret(cx))
}

impl Shell {
    #[track_caller]
    pub(crate) fn expect_library_entry(&mut self, name: &str) {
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
    shell.target_starting("Fireball · Spell · Level 3 · Evocation");
    assert!(
        names_starting("Damage against Multiple Targets · ")
            .iter()
            .any(|row| row.contains("casts Fireball")),
        "a prose hit shows the passage that matched"
    );
}

#[test]
fn library_search_layout() {
    use crate::gui::theme::{READER_MEASURE, S, SCROLL_BAR_WIDTH, XL};
    #[derive(Debug)]
    struct Results {
        rows: usize,
        width: gpui::Pixels,
        reader: gpui::Bounds<gpui::Pixels>,
        table: Option<gpui::Bounds<gpui::Pixels>>,
        last_paragraph: Option<gpui::Bounds<gpui::Pixels>>,
        cut: Option<bool>,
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
            let new = shell.expect_unclipped("id:library-new");
            let end = shell.expect_unclipped("Page header").right();
            assert!((end - px(1.)..=end).contains(&new.right()), "{new:?}");
            let manage = shell.expect_unclipped("id:library-packages");
            assert!(
                manage.right() <= new.left(),
                "the first step without a campaign"
            );
            let first = shell.target_starting("Dragon Orb · ");
            let mut results = Results {
                cut: None,
                rows: shell.whole_rows("library-row-"),
                width: shell.expect_unclipped(&first).size.width,
                reader: {
                    // The column starts before its text edge, for the ring of a button.
                    let mut reader = shell.read(|root| root.pages.library.scroll.bounds());
                    reader.origin.x += S;
                    reader.size.width -= S;
                    reader
                },
                table: shell.bounds(crate::gui::kit::markdown::TABLE),
                last_paragraph: shell.text_bounds(|s| s.contains("telepathic call")),
            };
            let top = shell.expect_unclipped(&first).top();
            shell.update_and_notify(|root| {
                root.app
                    .library
                    .choose_section(crate::library::Section::Items)
            });
            shell.expect_unclipped("id:library-show-hidden");
            let now = shell.target_starting("Dragon Orb · ");
            let now = shell.expect_unclipped(&now).top();
            assert_eq!(now, top, "the count adds no line");
            shell.capture_step("library-search__hidden");
            // Beside Lookup the closed menu shows the whole of a long section. Its hint has the count too.
            let choose = |shell: &mut Shell, section| {
                shell.update_and_notify(|root| root.app.library.choose_section(section));
            };
            choose(shell, crate::library::Section::Characters);
            shell.press("ctrl-k");
            if shell.bounds("column library_sections").is_none() {
                let words = crate::gui::kit::probe::unique_name(|name| {
                    let count = name.strip_prefix("Character options ");
                    count.is_some_and(|count| count.parse::<usize>().is_ok())
                });
                let words = words.expect("the closed menu counts its entries");
                let room = shell.expect_unclipped("Section value").size.width;
                results.cut = Some(shell.read_window(|window, _| {
                    let small = crate::gui::theme::Type::Small;
                    crate::gui::kit::measure::width(window, small, &words) > room
                }));
                shell.screen_reader();
                let menu = shell.accessible("ComboBox", "Section");
                assert_eq!(
                    (&menu["value"], &menu["description"]),
                    (&words.clone().into(), &words.into())
                );
            }
            shell.capture_step("library-search__long-section");
            shell.press("escape");
            choose(shell, crate::library::Section::Items);
            shell.click("id:library-show-hidden");
            shell.click("Filter entries");
            shell.capture_step("library-search__filters");
            let caret = |shell: &mut Shell, name: &str| {
                let row = shell.expect_unclipped(name);
                let arrow = shell.expect_unclipped(&format!("Fold caret: {name}"));
                assert!(arrow.left() >= row.left());
                arrow.left()
            };
            assert_eq!(caret(shell, "Habitat"), caret(shell, "Size"));
            shell.press("escape");
            // With a package New entry is ready, also beside an edit. Neither moves Manage packages.
            let package =
                crate::library::create_module(&shell.home().join("frost"), "Frost", "frost")
                    .unwrap();
            let text = crate::library::note_text("Deep frost", "rule", None);
            std::fs::write(package.path.join("Deep frost.md"), text).unwrap();
            shell.update_app(|app| app.campaigns.register_module(package).unwrap());
            loaded(shell);
            search(shell, "Deep frost");
            shell.click_starting("Deep frost · ");
            shell.click("Markdown");
            let ready = |shell: &mut Shell| {
                shell.read_app(|app| app.library.new_entry_blocked(&app.campaigns).is_none())
            };
            assert!(ready(shell));
            assert_eq!(shell.expect_unclipped("id:library-packages"), manage);
            shell.click("Markdown editor");
            shell.type_text("Cold.");
            assert!(shell.library_dirty() && ready(shell));
            assert_eq!(shell.expect_unclipped("id:library-packages"), manage);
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
    assert_eq!(
        views.minimum.cut,
        Some(false),
        "the longest section fits beside Lookup, with its count"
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
    assert!(third.left() >= views.full_4k.reader.left() + (READER_MEASURE + XL) * 2. - px(1.));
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

/// The id of the row at the top of the list.
fn top_row(shell: &mut Shell) -> String {
    let list = shell.expect_bounds("Entries", "the list");
    let mut rows = Vec::new();
    crate::gui::kit::probe::for_each_target(|name, at| {
        if name.starts_with("id:library-row-") && at.bottom() > list.top() + px(2.) {
            rows.push((f32::from(at.top()) as i32, name.to_owned()));
        }
    });
    rows.into_iter().min().expect("a row").1
}

/// The words of a row, each of them whole.
fn row_words(shell: &mut Shell, matches: impl Fn(&str) -> bool) -> Vec<String> {
    let texts = row_texts(shell, matches).into_iter();
    let whole = |(text, whole): (String, bool)| {
        assert!(whole, "{text} is cut");
        text
    };
    texts.map(whole).collect()
}

/// The words of a row, and whether each of them is whole.
fn row_texts(shell: &mut Shell, matches: impl Fn(&str) -> bool) -> Vec<(String, bool)> {
    let row = crate::gui::kit::probe::unique_name(matches).expect("one row");
    let row = shell.expect_unclipped(&row);
    let mut words = Vec::new();
    for (text, at) in shell.texts() {
        if row.contains(&at.center()) {
            let width = shell.read_window(|window, _| {
                crate::gui::kit::measure::width(window, crate::gui::theme::Type::Small, &text)
            });
            let words_of = text.trim_start_matches(" · ").to_owned();
            words.push((words_of, at.size.width >= width));
        }
    }
    words
}

/// The list as a place to choose from: its rows and the facts that it sorts by.
#[test]
fn library_browse_layout() {
    use crate::gui::kit;
    use crate::library::Section;
    #[derive(Debug)]
    struct List {
        grouped: usize,
        items: usize,
        rows: usize,
        facts: usize,
    }
    let views = crate::gui::harness::layouts("library-browse-layout", Seed::Campaign, |shell| {
        library(shell);
        shell.expect_words(crate::library::MADE_HERE);
        shell.capture_step("library-browse-layout__all-kinds");
        let grouped = shell.whole_rows("library-row-");
        // A row shows all its facts at every size.
        let varra = shell.target_starting("Captain Varra · ");
        let varra = shell.expect_unclipped(&varra);
        let mut texts = shell.texts().into_iter();
        let facts =
            texts.find(|(words, at)| varra.contains(&at.center()) && words.contains("AC 16"));
        let (words, at) = facts.expect("the facts of the row");
        let whole = shell.read_window(|window, _| {
            kit::measure::exact_width(window, crate::gui::theme::Type::Small, &words)
        });
        assert!(at.size.width >= whole, "{words} is cut: {at:?} of {whole}");
        let choose = |shell: &mut Shell, section, name| {
            shell.update_and_notify(|root| root.app.library.choose_section(section));
            shell.capture_step(&format!("library-browse-layout__{name}"));
            names_starting("Sort by ").len()
        };
        // A wider list never shows fewer facts.
        let shows = |shell: &mut Shell, name: &str, facts: &[&str]| {
            let words = row_words(shell, |row| row.starts_with(name)).join(" · ");
            assert!(facts.iter().all(|fact| words.contains(fact)), "{words}");
            words
        };
        let drawn = |shell: &mut Shell, prefix: &str| {
            let name = shell.target_starting(prefix);
            let row = shell.expect_unclipped(&name);
            shell.drawn_in(row)
        };
        choose(shell, Section::Spells, "spells");
        let alarm = shows(shell, "Alarm · ", &["Abjuration", "1 minute"]);
        assert!(alarm.contains("Ritual") || alarm.contains("Yes"), "{alarm}");
        // The campaign has its own Fireball, so each of the two shows its source, whole.
        shell.update_and_notify(|root| {
            let library = &root.app.library;
            let found = library.found().unwrap();
            let notes = &library.loaded.as_ref().unwrap().notes;
            let fireball = |row| notes[found.note(row).unwrap()].name() == "Fireball";
            let row = (0..found.len()).find(|row| fireball(*row)).unwrap();
            let scroll = root.pages.library.keys.scroll();
            scroll.scroll_to_item_strict(row, gpui::ScrollStrategy::Top);
        });
        shell.capture_step("library-browse-layout__same-name");
        if shell.size().width > px(1920.) {
            let spell = drawn(shell, "Freedom of Movement · ");
            assert!(spell.contains("Bard, Cleric, Druid, Ranger"), "{spell}");
        }
        for source in ["SRD", "Campaign"] {
            let words = row_words(shell, |row| {
                row.starts_with("Fireball · ") && row.ends_with(source)
            });
            assert!(words.iter().any(|word| word == source), "{words:?}");
        }
        choose(shell, Section::Items, "items");
        let items = shell.whole_rows("library-row-");
        let price = drawn(shell, "Alchemist’s Supplies");
        let bonus = drawn(shell, "Ammunition, +1");
        shell.expect_unclipped("Sort by Attunement");
        if shell.size().width > px(1920.) {
            let amulet = drawn(shell, "Amulet of Proof");
            assert!(
                amulet.contains("Amulet of Proof against Detection and Location"),
                "{amulet}"
            );
        }
        let facts = choose(shell, Section::Creatures, "creatures");
        shows(shell, "Aboleth · ", &["Aberration", "Large"]);
        if shell.size().width > px(1920.) {
            let cat = drawn(shell, "Cat · ");
            assert!(cat.contains("Desert, Forest, Grassland, Urban"), "{cat}");
        }
        shell.click("Sort by CR");
        shell.capture_step("library-browse-layout__sorted");
        let commoner = drawn(shell, "Commoner · ");
        let table = shell.size().width >= px(1920.);
        if table {
            for (fact, value) in [("Type", "Beast"), ("Size", "Tiny")] {
                shell.expect_unclipped(&format!("Sort by {fact}"));
                // The ground of the button starts before its words.
                let heading = shell
                    .expect_bounds(&format!("label:{fact}"), "the heading")
                    .left();
                let texts = kit::probe::texts();
                let mut values = texts.iter().filter(|(text, _)| text == value).peekable();
                assert!(values.peek().is_some());
                assert!(values.all(|(_, at)| at.left() == heading));
            }
        }
        let rows = shell.whole_rows("library-row-");
        if table {
            let first = shell.expect_unclipped("Entries").top();
            if !shell.has_target("Sort by Habitat") {
                shell.expect_unclipped("More sorts");
                shell.click("More sorts");
                shell.expect_unclipped(Query::menu("Habitat"));
                shell.capture_step("library-browse-layout__more-sorts");
                shell.click(Query::menu("Habitat"));
            } else {
                shell.click("Sort by Habitat");
            }
            shell.expect_unclipped("Reverse the order of Habitat");
            assert_eq!(shell.expect_unclipped("Entries").top(), first);
            shell.click("Sort by CR");
        }
        // Rows of another height keep the row at the top: in another kind, and in a narrower list.
        shell.update_and_notify(|root| {
            let scroll = root.pages.library.keys.scroll().clone();
            scroll.scroll_to_item_strict(120, gpui::ScrollStrategy::Top);
        });
        let top = top_row(shell);
        shell.click(&top);
        choose(shell, Section::Rules, "rules");
        shell.press("alt-left");
        assert_eq!(top_row(shell), top);
        let set_width = |shell: &mut Shell, width| {
            shell.update(|_, _, cx| {
                kit::edge::set_column_width(kit::edge::ENTRIES.key(), width, cx);
                cx.notify();
            });
        };
        set_width(shell, Some(300.));
        assert_eq!(top_row(shell), top);
        scroll_over(shell, "Entries", px(-8.));
        let row = shell.expect_bounds(&top, "the end of the row is in view");
        let cut = shell.expect_bounds("Entries", "the list").top() - row.top();
        assert!(cut > px(28.), "more than a table row is out of view: {cut}");
        set_width(shell, None);
        if table {
            assert_eq!(top_row(shell), top, "a row that gets lower shows whole");
        }
        shell.click("Sort by Size");
        set_width(shell, Some(220.));
        shell.expect_unclipped("Reverse the order of Size");
        set_width(shell, None);
        shell.update_and_notify(|root| {
            root.app
                .library
                .choose_scope(crate::library::Scope::Campaign)
        });
        choose(shell, Section::Items, "campaign-items");
        assert!(
            shell.whole_rows("library-row-") >= 11,
            "all eleven campaign items fit even at the minimum size"
        );
        let mail = drawn(shell, "Chain Mail · ");
        assert!(
            price.contains("Alchemist’s Supplies (50 GP)")
                && bonus.contains("Ammunition, +1, +2, or +3")
                && commoner.contains("Small, Medium")
                && mail.contains("Equipment"),
            "keep prices, bonuses, sizes and the kind: {price}, {bonus}, {commoner}, {mail}"
        );
        if table {
            assert_eq!(mail.matches('—').count(), 2, "no type or rarity: {mail}");
            let armor = drawn(shell, "Studded Leather Armor · ");
            assert!(
                armor.contains("Studded Leather Armor") && armor.contains("Equipment"),
                "{armor}"
            );
        }
        // Lookup can leave too little room even for Max HP. Every kind
        // still offers its sorts, and the chosen heading stays on one line.
        shell.press("ctrl-k");
        for (section, fact) in [
            (Section::Creatures, "Max HP"),
            (Section::Spells, "Class"),
            (Section::Items, "Attunement"),
        ] {
            shell.update_and_notify(|root| {
                let library = &mut root.app.library;
                library.choose_scope(crate::library::Scope::Uses);
                library.choose_section(section);
                library.sort_by(None);
            });
            assert!(shell.lookup_open());
            let top = shell.expect_unclipped("Entries").top();
            let direct = format!("Sort by {fact}");
            if shell.has_target(&direct) {
                shell.expect_unclipped(&direct);
                shell.click(&direct);
            } else {
                shell.expect_unclipped("More sorts");
                shell.click("More sorts");
                shell.expect_unclipped(Query::menu(fact));
                shell.capture_step(&format!("library-browse-layout__lookup-sorts-{section:?}"));
                shell.click(Query::menu(fact));
            }
            shell.expect_unclipped(&format!("Reverse the order of {fact}"));
            assert_eq!(shell.expect_unclipped("Entries").top(), top);
        }
        List {
            grouped,
            items,
            rows,
            facts,
        }
    });
    let items = views.map(|list| list.items);
    assert!(
        items.compact > items.minimum
            && items.desktop > items.narrow
            && items.tall > items.desktop
            && items.full_4k >= items.tall,
        "the table fits more items at the same height: {views:?}"
    );
    let (rows, facts) = (views.map(|list| list.rows), views.map(|list| list.facts));
    assert!(
        rows.minimum > 0
            && rows.compact > rows.minimum
            && rows.narrow > rows.minimum
            && rows.desktop > rows.narrow
            && rows.tall > rows.desktop
            && rows.full_4k >= rows.tall,
        "a taller list shows more creatures: {views:?}"
    );
    let grouped = views.map(|list| list.grouped);
    assert!(
        grouped.minimum > 0
            && grouped.compact > grouped.minimum
            && grouped.desktop > grouped.compact
            && grouped.tall > grouped.desktop
            && grouped.full_4k >= grouped.tall,
        "a taller list of all kinds shows more entries: {views:?}"
    );
    assert!(
        facts.minimum >= 3 && facts.desktop >= facts.compact && facts.full_4k > facts.desktop,
        "a wider list shows more facts: {views:?}"
    );
}

#[test]
fn library_uses_the_party_members_current_numbers() {
    use crate::gui::pages::run::tests_open::open_saved;
    let views = crate::gui::harness::layout(
        "library-party-member",
        Seed::Campaign,
        |shell| {
            open_saved(shell, crate::fixtures::RUN);
            shell.click("Brannoch Vale");
            shell.type_text("13");
            shell.press("enter");
            shell.update_app(|app| {
                let run = app.encounters.run_mut().unwrap();
                let at = crate::gui::pages::run::tests::index_in(run, "Brannoch Vale");
                run.fixture_state().participants[at].armor_class = Some(11);
            });
            library(shell);
            scope(shell, "Made for this campaign");
            open_row(shell, "Brannoch Vale · ");
        },
        |shell| {
            shell.expect_words("HP from the open fight · Sheet last read 3 h ago");
            let line = shell.expect_unclipped("Sheet comparisons");
            assert!(
                shell
                    .unique_text(|word, at| word == "50" && line.contains(&at.center()))
                    .is_some()
            );
            assert!(!shell.has_text(|text| text.contains("HP: 58;")));
            let armor = "Fight AC 11 · Saved AC 19";
            let grouped = shell.target_starting("Brannoch Vale · ");
            assert!(grouped.contains(armor), "{grouped}");
            let row = shell.expect_unclipped(&grouped);
            let drawn = shell.drawn_in(row);
            assert!(drawn.contains(armor));
            assert!(shell.drawn_in(line).contains("AC 11"));
            shell.expect_contains(&format!("Creature · {armor}"));
            let bottom = shell.size().height;
            let skills = (0..18)
                .filter(|i| {
                    shell
                        .bounds(&format!("library-skill-row-{i}"))
                        .is_some_and(|at| at.bottom() <= bottom)
                })
                .count();
            shell.update_and_notify(|root| {
                let library = &mut root.app.library;
                library.choose_section(crate::library::Section::Creatures);
                library.sort_by(Some(crate::library::facts::Fact::Armor));
            });
            shell.capture_step("library-party-member__saved-armor");
            let row = shell.target_starting("Brannoch Vale · ");
            assert!(row.contains(armor), "{row}");
            let row = shell.expect_unclipped(&row);
            let iselle = shell.target_starting("Iselle Marrowind · ");
            assert!(
                row.top() > shell.expect_unclipped(&iselle).top(),
                "19 sorts after 13"
            );
            shell.expect_unclipped("Reverse the order of Saved AC");
            assert!(grouped.contains("Max HP 62"), "{grouped}");
            assert!(drawn.contains("Max HP 62"), "{drawn}");
            shell.expect_unclipped("Sort by Max HP");
            let table = row.size.height == crate::gui::theme::Density::Read.row();
            if table {
                assert!(shell.drawn_in(row).contains("62"));
                assert!(shell.drawn_in(row).contains("19"));
            } else {
                assert!(shell.drawn_in(row).contains(armor));
            }
            let headings = names_starting("Sort by ").len();
            // The sheet has no CR. Both AC values belong to the first fact before a body match.
            shell.screen_reader();
            search(shell, "Inspiration");
            shell.capture_step("library-party-member__armor-match");
            let name = shell.target_starting("Brannoch Vale · ");
            assert!(
                name.contains(armor) && name.contains("Inspiration"),
                "{name}"
            );
            shell.accessible("ListBoxOption", &name);
            let area = shell.expect_unclipped(&name);
            let shown = shell.drawn_in(area);
            assert!(
                shown.contains(armor) && shown.contains("Inspiration"),
                "{shown}"
            );
            let title = area.origin + gpui::point(px(16.), px(10.));
            shell.hint_at(title, "Brannoch Vale.md");
            assert!(shell.drawn_words().iter().any(|(words, _)| {
                words.contains("Brannoch Vale.md")
                    && words.contains(armor)
                    && words.contains("Max HP 62")
                    && words.contains("Inspiration")
            }));
            shell.click("id:library-search-clear");
            let row = shell.target_starting("Brannoch Vale · ");
            let after = shell.expect_unclipped(&row);
            assert!(after.top() > shell.expect_unclipped(&iselle).top());
            (skills, headings, table)
        },
    );
    let facts = views.map(|(_, facts, _)| *facts);
    assert!(
        facts.desktop >= facts.compact && facts.full_4k > facts.minimum,
        "{facts:?}"
    );
    assert!(
        views.full_4k.2,
        "the widest list shows saved AC in a column"
    );
    let views = views.map(|(skills, ..)| *skills);
    assert!(
        views.minimum < views.narrow && views.compact <= views.desktop,
        "{views:?}"
    );
    assert_eq!([views.tall, views.full_4k], [18, 18]);
}

#[test]
fn library_marks_a_saved_sheet_after_a_member_leaves() {
    let mut shell = Shell::new("library-past-member", Seed::Campaign);
    shell.wait_until("the cached sheet", |root| {
        root.app.party.sheet("9100001").is_some()
    });
    let folder = shell.campaign().path;
    let path = shell.read_app(|app| app.party.sheet("9100001").unwrap().campaign_path(&folder));
    let original = read(&path);
    let edited = original.replacen("HP: 58;", "HP: 58 before the feast;", 1);
    assert_ne!(edited, original);
    outside::write(&path, &edited).unwrap();
    library(&mut shell);
    scope(&mut shell, "Made for this campaign");
    open_row(&mut shell, "Brannoch Vale · ");
    let source = "HP from the sheet · Sheet last read 3 h ago";
    shell.expect_words(source);
    let at = shell.expect_text(source.into()).center();
    shell.click_at(at);
    shell.press("ctrl-f");
    shell.type_text("before the feast");
    shell.expect_contains("HP: 58 before the feast;");
    shell.expect_contains("The numbers below are from the last save of this note. Now: HP 58/62");
    shell.press("escape");
    // Find leaves the reader at the edited line. Watch the live numbers disappear at the top.
    let up = shell.read(|root| root.pages.library.scroll.max_offset().y);
    let delta = gpui::ScrollDelta::Pixels(gpui::point(px(0.), up));
    shell.scroll(at, delta, Default::default());
    shell.expect_unclipped("Sheet comparisons");
    shell.update_app(|app| {
        let reader = &mut app.party.reader;
        let mut members = reader.members.clone();
        members.retain(|member| member.id != "9100001");
        reader.simulate_roster(members);
    });
    shell.settle();
    shell.expect_no_target("Sheet comparisons", "the member left");
    shell.expect_words("Character · Sheet read 3 h ago");
    shell.expect_contains("HP: 58 before the feast;");
}

/// A long creature fills the columns of its pane before it asks for a scroll.
#[test]
fn library_creature_layout() {
    const PARTS: [&str; 10] = [
        "Amphibious",
        "Eldritch Restoration",
        "Legendary Resistance",
        "Mucus Cloud",
        "Probing Telepathy",
        "Multiattack",
        "Consume Memories",
        "Dominate Mind",
        "Lash",
        "Psychic Drain",
    ];
    let views = crate::gui::harness::layouts("library-creature-layout", Seed::Campaign, |shell| {
        library(shell);
        search(shell, "Aboleth");
        shell.expect_library_entry("Aboleth");
        shell.capture_step("library-creature-layout");
        let foot = shell.size().height;
        let texts = shell.texts();
        let whole = |part: &&&str| {
            let mut texts = texts.iter();
            texts.any(|(words, at)| words.starts_with(**part) && at.bottom() < foot)
        };
        let heading = |name| {
            let mut texts = texts.iter();
            let heading = texts.find(|(words, at)| words == name && at.bottom() < foot);
            heading.map(|(_, at)| *at)
        };
        let places = ["Traits", "Actions"].map(heading);
        (PARTS.iter().filter(whole).count(), places)
    });
    let parts = views.map(|(parts, _)| *parts);
    assert!(
        parts.minimum <= parts.compact
            && parts.compact * 2 < parts.desktop
            && parts.desktop >= 8
            && [parts.tall, parts.full_4k] == [PARTS.len(); 2],
        "a larger window shows more parts of the creature: {views:?}"
    );
    // The traits go on under the values, and the actions stand high in the second column.
    let [Some(traits), Some(actions)] = views.desktop.1 else {
        panic!("both headings show at 1920 × 1080: {views:?}");
    };
    assert!(
        actions.left() > traits.right() && actions.bottom() < traits.top(),
        "{views:?}"
    );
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
            let room = shell.read(|root| root.pages.library.scroll.bounds());
            let words = shell.visible_words();
            let kind = words.filter(|words| words.contains("Transmutation Cantrip"));
            assert_eq!(kind.count(), 1, "the printed line does not come again");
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
                let taken = shell.campaign().path.join("Creatures/Grey hills.md");
                let text = crate::library::note_text("Grey hills", "creature", None);
                outside::create(taken, text).unwrap();
                library(shell);
                match packages {
                    true => manage_packages(shell),
                    false => shell.click("New entry"),
                }
                shell.type_text("Grey hills");
            },
            |shell| {
                let more = shell.expect_unclipped("id:page-more-button-Library");
                assert!(more.left() >= shell.expect_unclipped("id:library-new").right());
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
                if !packages {
                    shell.expect_words("Creatures/Grey hills.md is already there.");
                    let open = shell.expect_unclipped("Open it");
                    assert!(open.top() > name.bottom() && open.bottom() <= close.top());
                }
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
                    if shell.size().width == px(1200.) {
                        let list = shell.expect_unclipped("Destination");
                        let folder = shell.expect_unclipped("Folder");
                        let [a, b] = [list, folder].map(|field| arrow_end(shell, list, field));
                        assert!(
                            a.is_some() && a == b,
                            "the arrows stand in one line: {a:?} {b:?}"
                        );
                    }
                    shell.expect_unclipped("id:library-new-name");
                    shell.expect_words("No entries in Grey hills yet");
                    shell.expect_no_target(
                        "id:library-empty-new",
                        "the open form already creates the first package entry",
                    );
                }
                if !packages {
                    shell.press("escape");
                    shell.expect_unclipped("Unsaved entry Grey hills");
                    shell.capture_step("library-entry-form__held");
                    shell.click_starting("Unsaved entry");
                    shell.expect_unclipped("Discard “Grey hills”");
                }
                (name.size.width, visible)
            },
        );
        assert!(views.desktop.0 >= views.compact.0 && views.full_4k.0 == views.desktop.0);
        assert!(views.narrow.1 >= views.minimum.1);
    }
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
    shell.click(&format!("{} more in other kinds", all_dragons - creatures));
    let shown = (list_heading(&mut shell).1, shell.library_search());
    assert_eq!(shown, (all_dragons, "dragon".to_owned()), "all kinds");
    shell.click("Items");
    search(&mut shell, "goblin boss");
    shell.capture("library-browse__02c-hidden-by-kind__1200x800");
    shell.click("1 match in other kinds");
    shell.expect_library_entry("Goblin Boss");
    search(&mut shell, "dragon");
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
        (0..root.app.library.found().map_or(0, |found| found.len()))
            .filter_map(|row| root.app.library.entry_row(row, None, &[]))
            .find(|row| row.name == "Acid Arrow" && row.line.facts().contains("Class: Wizard"))
    });
    let matched = matched.expect("a class hit explains why the spell matched");
    assert!(matched.hover.contains("Class: Wizard"), "{}", matched.hover);
    open_row(&mut shell, "Wizard · Class");
    shell.expect_library_entry("Wizard");
    shell.capture("library-browse__05-class-traits-and-features__1200x800");
    shell.click("Markdown");
    assert!(shell.library_source_open());
    shell.expect_no_target("Copy to edit…", "no campaign or package can take the copy");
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
    assert_eq!(words(&mut shell).expect("the editor"), before);
    assert!(!shell.library_dirty());
    let mut shell = Shell::small("library-browse", Seed::Empty);
    library(&mut shell);
    search(&mut shell, "dragon");
    open_row(&mut shell, "Adult Black Dragon · ");
    shell.capture("library-browse__03-creature-stat-block__960x640");
    shell.click("Make NPC note");
    shell.press("tab");
    shell.press("shift-tab");
    shell.expect_contains("Open a campaign first.");

    let mut empty = Shell::new("library-empty-scope", Seed::Campaign);
    empty.click_through(&["id:active-campaign", "Hollow Keep"]);
    library(&mut empty);
    search(&mut empty, "adult black dragon");
    open_row(&mut empty, "Adult Black Dragon · ");
    empty.expect_unclipped(Query::link("Copy to edit…"));
    search(&mut empty, "");
    scope(&mut empty, "Made for this campaign");
    assert!(empty.shows_text("No entries of your own yet"));
    empty.expect_primary("New entry…");
    empty.click("id:library-empty-new");
    empty.type_text("Morning watch");
    assert!(empty.read_app(|app| app.library.entry_draft()));
    empty.click("id:library-new-cancel");
    manage_packages(&mut empty);
    empty.type_in("Package folder", "Sources/Weather");
    empty.press("escape");
    empty.open_draft("Sources/Weather · Library");
    empty.expect_bounds("Package folder", "the empty scope shows the package draft");
    empty.capture("library-browse__06-empty-scope-package__1200x800");
    empty.click("Package folder");
    empty.press("ctrl-a backspace");
    assert!(!empty.read_app(|app| app.library.package_draft()));
    empty.press("escape");
    scope(&mut empty, "Ashen Marches");
    empty.click_through(&["Ash Exposure · Rule", "Markdown", "Markdown editor"]);
    empty.type_text(DRAFT_WORDS);
    scope(&mut empty, "Made for this campaign");
    assert!(empty.shows_text("No entries of your own yet"));
    empty.expect_unclipped("Markdown editor");
    empty.press("ctrl-s");
    assert!(
        !empty.library_dirty(),
        "the draft stays beside an empty scope"
    );
}

#[test]
fn library_conflict_layout() {
    let sizes = crate::gui::harness::layout(
        "library-conflict",
        Seed::Campaign,
        |shell| {
            library(shell);
            scope(shell, "Ashen Marches");
            shell.click_through(&["Ash Exposure · Rule", "Markdown", "Markdown editor"]);
            shell.press("ctrl-end");
            shell.insert_text(SECOND_WORDS);
            assert!(shell.shows_text("Unsaved"));
            shell.expect_unclipped("Save entry");
            shell.capture_step("library-conflict__draft-only");
            let path = package_folder(shell).join("Rules/Ash Exposure.md");
            let saved = read(&path);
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

            let file = package_folder(shell).join("Rules/Ash Exposure.md");
            let (other, _) = same_name_package(shell);
            std::fs::write(other.join("Ash.md"), format!("{}\nMoved.\n", read(&file))).unwrap();
            std::fs::remove_file(file).unwrap();
            shell.focus_window_again();
            shell.expect_unclipped("Save my draft to Ash.md");
            shell.expect_unclipped("Use disk version");
            shell.expect_unclipped("Copy my draft");
            shell.capture_layout("library-moved-entry");
            shell.expect_contains("other-ashes/Ash.md");
            let moved = shell.expect_unclipped("Library file comparison").size;
            shell.click("Save my draft to Ash.md");
            let replace = shell.expect_unclipped(Query::menu("Replace file"));
            let target = shell.texts().into_iter().any(|(text, bounds)| {
                text == "other-ashes/Ash.md" && replace.contains(&bounds.center())
            });
            assert!(target, "confirm the new destination beside Replace file");
            shell.capture_layout("library-moved-confirmation");
            (room, moved)
        },
    );
    for sizes in [sizes.map(|v| v.0), sizes.map(|v| v.1)] {
        assert!(
            sizes.minimum.height < sizes.narrow.height && sizes.desktop.height < sizes.tall.height
        );
        assert!(
            sizes.minimum.width < sizes.compact.width
                && sizes.narrow.width < sizes.desktop.width
                && sizes.tall.width <= sizes.full_4k.width
        );
    }
}

#[test]
fn library_author() {
    let mut shell = Shell::new("library-author", Seed::Campaign);
    library(&mut shell);
    shell.click("id:library-new");
    shell.expect_unclipped("Create entry");
    shell.press("escape");
    shell.expect_focus("id:library-new");
    shell.expect_no_target("Unsaved entry", "an empty form leaves nothing");
    shell.type_in("id:library-new", "River crossing");
    shell.press("escape");
    shell.expect_unclipped("Unsaved entry River crossing");
    shell.capture("library-author__held-entry__1200x800");
    shell.click_starting("Unsaved entry");
    shell.click("Discard “River crossing”");
    shell.expect_words("Discarded the draft of “River crossing”.");
    shell.press("ctrl-z");
    shell.expect_unclipped("Discard “River crossing”");
    shell.click("Discard “River crossing”");
    scope(&mut shell, "Ashen Marches");
    shell.click("Ash Exposure · Rule");
    shell.expect_library_entry("Ash Exposure");
    shell.capture("library-author__01-local-package__1200x800");
    shell.click("Markdown");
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
    shell.click_through(&["Read", "Markdown"]);
    assert_eq!(caret(&mut shell), before_preview);
    shell.press("ctrl-end");
    assert!(shell.shows_text("Unsaved") && shell.shows_text("Draft only"));
    shell.capture("library-author__03-dirty__1200x800");
    shell.click("Campaign");
    shell.expect_campaign_content();
    shell.click("id:content-add-package");
    assert_eq!(shell.page(), Page::Library);
    assert!(shell.read_app(|app| app.library.form == crate::library::Form::Packages));
    assert!(!shell.library_dirty(), "the draft waits for its entry");
    shell.press("escape");
    assert_eq!(shell.page(), Page::Campaign, "back to the page that asked");
    shell.open_draft(ASH_DRAFT);
    shell.expect_unclipped("Markdown editor");
    shell.press("ctrl-s");
    loaded(&mut shell);
    assert!(!shell.library_dirty(), "Ctrl+S saves");
    assert!(!shell.shows_text("Draft only"));
    let file = package_folder(&mut shell).join("Rules/Ash Exposure.md");
    assert!(read(&file).contains(DRAFT_WORDS.trim()));
    shell.capture("library-author__05-saved-with-ctrl-s__1200x800");
    let saved = read(&file);
    shell.press("ctrl-end");
    shell.type_text(SECOND_WORDS);
    let edited = saved.replacen("# Ash Exposure\n", "# Ash Exposure\nEdited elsewhere.\n", 1);
    assert_ne!(edited, saved);
    std::fs::write(&file, &edited).unwrap();
    shell.press("ctrl-s");
    assert_eq!(read(&file), edited);
    shell.expect_bounds(
        "Overwrite with my draft",
        "Save offers an explicit overwrite",
    );
    assert!(shell.shows_text("2 lines differ · Under the heading “Ash Exposure”"));
    shell.expect_bounds("No line", "a missing line is named");
    shell.capture("library-author__06-save-conflict__1200x800");
    shell.expect_words("Change 1 of 2");
    shell.click("Previous difference");
    shell.expect_words("Change 2 of 2");
    shell.expect_unclipped("Copy change · Your draft");
    shell.tab_into("Copy change · Your draft", 40);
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
        shell.expect_unclipped("Copy my draft")
    );
    assert_eq!(
        shell.clipboard_text().as_deref(),
        Some(shell.library_draft().as_str())
    );
    let waits = "Choose one of the two versions first.";
    shell.press("ctrl-s");
    shell.expect_words(waits);
    assert_eq!(read(&file), edited);
    shell.click("Use disk version");
    loaded(&mut shell);
    assert!(!shell.shows_text(waits), "the DM chose the disk version");
    assert!(!shell.read_app(|app| app.library.disk.is_some()));
    assert!(shell.library_draft().contains("Edited elsewhere."));
    shell.click("Undo discard of Ash Exposure");
    assert!(shell.library_draft().contains(SECOND_WORDS.trim()));
    shell.expect_unclipped("Library file comparison");
    shell.press("ctrl-s");
    shell.expect_words(waits);
    shell.click_through(&["Overwrite with my draft", "Replace file"]);
    loaded(&mut shell);
    assert!(read(&file).contains(SECOND_WORDS.trim()));
    assert!(!shell.shows_text(waits), "the DM chose the draft");
    shell.click("Markdown editor");
    shell.press("ctrl-end");
    shell.type_text(THIRD_WORDS);
    let editor = shell.expect_unclipped("Markdown editor");
    shell.click("Discard");
    assert!(!shell.library_dirty());
    let undo = shell.expect_unclipped("Undo discard of Ash Exposure");
    let line = shell.expect_unclipped("Window results");
    assert!(
        undo.right() <= line.right() && line.right() <= editor.left(),
        "{line:?} over {editor:?}"
    );
    assert_eq!(
        shell.expect_unclipped("Markdown editor"),
        editor,
        "a result takes no editing room"
    );
    shell.capture("library-author__07-library-draft-discarded__1200x800");
    shell.click("id:page-more-button-Library");
    shell.capture("library-author__08-package-actions__1200x800");
    shell.click(Query::menu("Manage packages…"));
    assert!(shell.read_app(|app| app.library.form == crate::library::Form::Packages));
    shell.capture("library-author__09-manage-packages__1200x800");
    shell.replace_in("id:library-package-name", "Dnd2024");
    shell.expect_contains("Choose another package name.");
    shell.expect_unclipped("Parent folder");
    shell.replace_in("Parent folder", "/home/dm/Hill");
    shell.click_through(&["id:library-package-used", "Discard new package"]);
    shell.replace_in("Package folder", "pending-folder");
    shell.press("escape");
    manage_packages(&mut shell);
    shell.click("Undo discard of New package");
    shell.update_app(|app| {
        let form = &app.library.package.creation;
        assert_eq!(form.name, "Dnd2024");
        assert_eq!(form.folder, Some("/home/dm/Hill".into()));
        assert!(form.not_used && app.library.package.path == "pending-folder");
        app.library.set_package_path("");
    });
    shell.click("Discard new package");
    assert!(shell.shows_text(crate::library::presentation::PACKAGE_MEANS));
    shell.press("escape");
    assert!(!shell.read_app(|app| app.library.form == crate::library::Form::Packages));
    shell.click("Creatures");
    shell.type_in("id:library-new", "Cinder Hound");
    let form = |shell: &mut Shell| {
        shell.update(|root, _, _| {
            let form = &root.app.library.new_entry;
            (form.name.clone(), form.folder.clone())
        })
    };
    assert_eq!(form(&mut shell).0, "Cinder Hound");
    std::fs::create_dir_all(package_folder(&mut shell).join("Beasts/Ash")).unwrap();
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
    assert!(!shell.read_app(|app| app.library.form == crate::library::Form::Entry));
    shell.click("id:library-new");
    shell.choose_menu("Suggestions for Folder", "Main folder");
    shell.choose_menu("Suggestions for Folder", "Creatures");
    shell.capture("library-author__10-new-entry-form__1200x800");
    assert!(shell.shows_text("A monster or NPC with a stat block."));
    let campaign_file = shell.campaign_file();
    let before_create = std::fs::read(&campaign_file).unwrap();
    shell.click("Create entry");
    loaded(&mut shell);
    shell.expect_library_entry("Cinder Hound");
    assert!(shell.library_source_open());
    shell.expect_focus("id:library-field-Armor Class");
    shell.capture("library-author__11-new-entry-created__1200x800");
    // A DM who chose the Markdown gets the caret in the same cell.
    shell.click_through(&["Markdown", "Read", "Add in Markdown"]);
    shell.read_root_window(|root, window, cx| {
        let handle = &root.pages.library.editor.as_ref().unwrap().1;
        assert!(handle.focused(window, cx));
        assert!(handle.words(cx)[..handle.caret(cx)].ends_with("| Armor Class | "));
    });
    let made = package_folder(&mut shell).join("Creatures/Cinder Hound.md");
    assert!(made.is_file(), "Create entry wrote {}", made.display());
    shell.expect_contains("Created “Cinder Hound” in Ashen Marches/Creatures.");
    let chosen = std::fs::read(&campaign_file).unwrap();
    assert_ne!(chosen, before_create, "Create entry chose the entry");
    shell.click("Undo create Cinder Hound in Ashen Marches/Creatures");
    loaded(&mut shell);
    assert!(!made.exists(), "Undo removed the new entry's file");
    assert_eq!(std::fs::read(&campaign_file).unwrap(), before_create);
}

pub(crate) const ASH_DRAFT: &str = "Ash Exposure in the Ashen Marches package · Library";
const DRAFT_WORDS: &str = "Rangers of the ash line are exempt. ";
const SECOND_WORDS: &str = "Rangers carry spare cloth. ";
const THIRD_WORDS: &str = "Cloth wears out in a week. ";

#[test]
fn the_library_explains_why_another_draft_must_wait() {
    let mut shell = Shell::new("library-draft-choice", Seed::Campaign);
    library(&mut shell);
    manage_packages(&mut shell);
    shell.type_in("Package folder", "Sources/Weather");
    shell.press("escape");
    scope(&mut shell, "Ashen Marches");
    let package = package_folder(&mut shell);
    let rule = package.join("Rules/Ash Exposure.md");
    let saved = read(&rule);
    shell.click_through(&["Ash Exposure · Rule", "Markdown", "Markdown editor"]);
    shell.press("ctrl-end");
    shell.type_text(DRAFT_WORDS);
    let first = shell.library_draft();
    assert!(first.contains(DRAFT_WORDS));

    open_row(&mut shell, "Ashfall · ");
    shell.click_through(&["Markdown", "Markdown editor"]);
    shell.press("ctrl-end");
    shell.type_text(SECOND_WORDS);
    let second = shell.library_draft();
    assert!(second.contains(SECOND_WORDS));
    let spell = package.join("Spells/Ashfall.md");
    let outside = format!("{}\nEdited elsewhere.\n", read(&spell));
    std::fs::write(&spell, &outside).unwrap();
    shell.press("ctrl-s");
    shell.expect_unclipped("Library file comparison");
    let reason = crate::design::CHANGED_ON_DISK;
    let blocked = |shell: &mut Shell, choice| {
        assert!(!shell.shows_text(reason));
        shell.show_page(Page::Timeline);
        shell.open_draft(choice);
        assert_eq!(shell.page(), Page::Library);
        shell.expect_words(reason);
        shell.expect_library_entry("Ashfall");
        shell.expect_unclipped("Library file comparison");
        assert_eq!(shell.library_draft(), second);
        assert_eq!(read(&spell), outside);
        assert_eq!(read(&rule), saved);
    };
    blocked(&mut shell, ASH_DRAFT);
    shell.capture_step("library-draft-choice__changed-file-first");
    shell.click("Use disk version");
    loaded(&mut shell);
    assert!(!shell.shows_text(reason));
    shell.click("Undo discard of Ashfall");
    let folder = "Sources/Weather · Library";
    blocked(&mut shell, folder);
    shell.click("Use disk version");
    loaded(&mut shell);
    assert!(!shell.shows_text(reason));

    shell.open_draft(ASH_DRAFT);
    shell.expect_unclipped("Markdown editor");
    shell.expect_library_entry("Ash Exposure");
    assert_eq!(shell.library_draft(), first);
    shell.open_draft(folder);
    shell.expect_unclipped("Package folder");
    assert_eq!(
        shell.read_app(|app| app.library.package.path.clone()),
        "Sources/Weather"
    );
    assert_eq!(read(&spell), outside);
    assert_eq!(read(&rule), saved);
}

#[test]
fn library_author_small() {
    let mut shell = Shell::small("library-author", Seed::Campaign);
    library(&mut shell);
    scope(&mut shell, "Ashen Marches");
    shell.click("Ash Exposure · Rule");
    shell.capture("library-author__01-local-package__960x640");
    shell.click("Markdown");
    shell.capture("library-author__02-edit-markdown__960x640");
    shell.press("ctrl-k");
    shell.type_in("id:library-new", "Ember cat");
    shell.press("escape");
    assert!(shell.lookup_open());
    shell.expect_no_target("Search the Library", "the reader needs the list’s space");
    shell.expect_unclipped("Unsaved entry Ember cat");
    shell.capture("library-author__held-beside-lookup__960x640");
    shell.click_starting("Unsaved entry");
    shell.expect_unclipped("Discard “Ember cat”");
    shell.press("escape");
    shell.click("Close Lookup");
    let mut shell = shell.reopen("library-author");
    library(&mut shell);
    shell.click("id:library-new");
    shell.update(|root, _, _| {
        assert_eq!(root.app.library.new_entry.name, "Ember cat");
    });
    shell.press("escape");
    scope(&mut shell, "Ashen Marches");
    shell.click_through(&["Ash Exposure · Rule", "Markdown", "Markdown editor"]);
    shell.press("ctrl-end");
    shell.type_text(DRAFT_WORDS);
    shell.click("Read");
    shell.open_draft("Ember cat · Library");
    shell.expect_bounds("Create entry", "the unfinished entry opens over Read");
    shell.open_draft("Ash Exposure · Library");
    shell.expect_bounds("Markdown editor", "the Library draft opens its own editor");
    assert!(shell.library_draft().contains(DRAFT_WORDS));
    assert!(shell.read_app(|app| app.library.entry_draft()));
    shell.capture("library-author__03-resumed-source__960x640");
    let first = package_folder(&mut shell);
    let file = first.join("Rules/Ash Exposure.md");
    let saved = read(&file);
    let draft = shell.library_draft();
    assert_ne!(draft, saved);
    shell.press("ctrl-k");
    shell.click("Campaign");
    shell.choose_menu("id:page-more-button-Campaign", "Open campaign entries");
    shell.settle();
    assert_eq!(shell.page(), Page::Library);
    assert!(shell.lookup_open());
    shell.expect_unclipped("Search the Library");
    assert!(
        shell.whole_rows("library-row-") > 0,
        "campaign entries beside Lookup"
    );
    assert_eq!(
        shell.read_app(|app| app.library.view.scope),
        crate::library::Scope::Campaign
    );
    assert_eq!(read(&file), saved);
    shell.capture_step("library-author__03b-campaign-beside-lookup");
    shell.open_draft(ASH_DRAFT);
    shell.expect_unclipped("Markdown editor");
    assert_eq!(shell.library_draft(), draft);
    assert_eq!(read(&file), saved);
    if shell.lookup_open() {
        shell.click("Close Lookup");
    }
    let (second, _) = same_name_package(&mut shell);
    shell.open_draft("Ember cat · Library");
    shell.click("id:library-new-place");
    shell.capture("library-author__04-same-name-destinations__960x640");
    shell.press("end enter");
    let destination = |shell: &mut Shell| {
        shell.update(|root, _, _| {
            let app = &mut root.app;
            let owner = app.library.new_owner(&app.campaigns);
            owner.and_then(|owner| Some(owner.root()?.to_path_buf()))
        })
    };
    assert_eq!(destination(&mut shell).as_ref(), Some(&second));
    shell.expect_contains("Will create Ashen Marches · other-ashes/Creatures/Ember cat.md");
    shell.click("id:library-new-place");
    shell.click(&format!(
        "Package · Ashen Marches · {}",
        first.file_name().unwrap().to_string_lossy()
    ));
    assert_eq!(destination(&mut shell), Some(first.clone()));
    shell.expect_contains("Will create Ashen Marches · ashen-marches/Creatures/Ember cat.md");
    shell.press("escape");
    shell.expect_bounds(
        "Markdown editor",
        "the entry draft closes over the open one",
    );
    assert!(shell.library_draft().contains(DRAFT_WORDS));
    let (from, to) = (first.join("Rules/Ash Exposure.md"), second.join("Ash.md"));
    let saved = read(&from);
    std::fs::write(&to, format!("{saved}\nOutside.\n")).unwrap();
    std::fs::remove_file(&from).unwrap();
    shell.focus_window_again();
    shell.expect_unclipped("Save my draft to Ash.md");
    shell.expect_contains("other-ashes/Ash.md");
    shell.expect_contains("ashen-marches/Rules/Ash Exposure.md");
    assert!(!shown(
        &mut shell,
        "Ashen Marches · Required by this campaign"
    ));
    shell.capture("library-author__05-moved-to-another-package__960x640");
    shell.click("Save my draft to Ash.md");
    shell.expect_unclipped(Query::menu("Replace file"));
    shell.press("escape");
    shell.click("Show file");
    let shown = shell.read(|root| root.opened_files.last().cloned());
    assert!(shown.is_some_and(|url| url.ends_with("other-ashes/Ash.md")));
    std::fs::write(&from, saved).unwrap();
    std::fs::remove_file(&to).unwrap();
    shell.focus_window_again();
    shell.open_draft("Ember cat · Library");
    shell.click("Discard “Ember cat”");
    assert!(!shell.read_app(|app| app.library.entry_draft()));
    assert!(shell.library_draft().contains(DRAFT_WORDS));
    shell.click("Undo discard of Ember cat");
    assert_eq!(destination(&mut shell), Some(first));
    assert!(shell.read_app(|app| app.library.entry_draft()));
    shell.expect_unclipped("Discard “Ember cat”");
    assert!(shell.library_draft().contains(DRAFT_WORDS));
}

/// In the narrowest header a long package name gives way, not the mark of the entry that waits.
#[test]
fn a_waiting_entry_keeps_its_mark_beside_lookup() {
    let mut shell = Shell::small("library-waiting-entry", Seed::Campaign);
    library(&mut shell);
    let name = "The Drowned Coast of Emberfall";
    let folder = package_folder(&mut shell).with_file_name("drowned-coast");
    let module = crate::library::create_module(&folder, name, "drowned_coast").unwrap();
    shell.update_app(move |app| app.campaigns.register_module(module).unwrap());
    loaded(&mut shell);
    scope(&mut shell, name);
    shell.press("ctrl-k");
    shell.type_in("id:library-new", "Ember cat");
    shell.press("escape");
    assert!(shell.lookup_open());
    let clear = |shell: &mut Shell, step: &str, marks: &[&str]| {
        shell.capture(&format!("library-waiting-entry__{step}__960x640"));
        let mut left = shell.expect_unclipped("What the Library shows").right();
        for mark in marks {
            let at = shell.expect_unclipped(*mark);
            let least = crate::gui::theme::MIN_TARGET;
            assert!(
                at.size.width >= least && at.size.height >= least,
                "{mark}: {at:?}"
            );
            assert!(
                at.left() >= left + px(8.0),
                "{mark} touches the control before it"
            );
            left = at.right();
        }
        let main = shell.expect_unclipped("id:library-new");
        assert!(main.left() >= left + px(8.0), "{marks:?} touch {main:?}");
    };
    let waits = "Unsaved entry Ember cat";
    clear(&mut shell, "01-long-package", &[waits]);
    std::fs::write(folder.join("Torn.md"), [0xff, 0xfe]).unwrap();
    reload(&mut shell);
    clear(
        &mut shell,
        "02-and-a-fault",
        &["1 file needs fixing", waits],
    );
    let name = shell.target_starting("Torn.md");
    let row = shell.expect_unclipped(&name);
    // The list paints the icon separately. The words must not repeat it.
    let drawn = shell.drawn_words();
    assert!(
        drawn
            .iter()
            .any(|(text, at)| row.contains(&at.center()) && text == "Not a text file"),
        "expected the cause alone beside the icon: {}",
        shell.drawn_in(row)
    );
    shell.click_starting("Unsaved entry");
    shell.expect_unclipped("Discard “Ember cat”");
}

fn same_name_package(shell: &mut Shell) -> (std::path::PathBuf, uuid::Uuid) {
    let second = package_folder(shell).with_file_name("other-ashes");
    let module = crate::library::create_module(&second, "Ashen Marches", "other_ashes").unwrap();
    let id = module.id;
    shell.update_app(move |app| app.campaigns.register_module(module).unwrap());
    loaded(shell);
    (second, id)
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

/// The act of Try again.
fn reload(shell: &mut Shell) {
    shell.update_and_notify(|root| root.app.library.reload(&root.ctx, &root.app.campaigns));
    loaded(shell);
}

pub(crate) fn manage_packages(shell: &mut Shell) {
    shell.choose_menu("id:page-more-button-Library", "Manage packages…");
}

#[test]
fn library_scope() {
    let mut shell = Shell::new("library-scope", Seed::Campaign);
    library(&mut shell);
    shell.update_and_notify(|root| {
        root.app.library.loaded = None;
        root.app.library.load_error = Some("Library loading stopped.".into());
        root.app.library.new_entry.name = "Smoke Drake".into();
    });
    shell.expect_words("Error: Library loading stopped.");
    let held = |shell: &mut Shell| shell.has_text(|text| text.contains("Smoke Drake"));
    assert!(!held(&mut shell), "no form can open");
    let blocked = |shell: &mut Shell| {
        shell.read_app(|app| app.library.new_entry_blocked(&app.campaigns).is_some())
    };
    assert!(blocked(&mut shell));
    shell.capture("library-scope__00-try-again__1200x800");
    shell.click("Try again");
    loaded(&mut shell);
    assert!(held(&mut shell) && !blocked(&mut shell));
    shell.update_and_notify(|root| root.app.library.new_entry.name.clear());
    search(&mut shell, "fireball");
    let rows = names_starting("Fireball · Spell · Level 3 · Evocation · Action · ");
    let own = rows.iter().find(|row| row.ends_with(" · SRD"));
    shell.click(own.expect("the built-in Fireball").as_str());
    shell.expect_library_entry("Fireball");
    shell.expect_no_target(
        "Show file",
        "the built-in Fireball is open, which has no file",
    );
    shell.click("id:library-scope");
    shell.capture("library-scope__01-scope-menu__1200x800");
    shell.press("escape");
    scope(&mut shell, "Everything on this computer");
    assert_eq!(
        shell.read_app(|app| app.library.view.scope),
        crate::library::Scope::All
    );
    assert_eq!(shell.library_search(), "fireball");
    shell.expect_library_entry("Fireball");
    let total = shell.read_app(|app| app.library.found()?.in_kind(crate::library::Section::All));
    let total = crate::design::count(total.expect("a search"), "", "");
    shell.expect_bounds(
        &format!("All kinds {total}"),
        "during a search the row’s accessible name has the matches of all kinds",
    );
    shell.capture("library-scope__02-scope-everything__1200x800");
    let rows = names_starting("Fireball · Spell · Level 3 · ");
    let own = rows.iter().find(|row| row.ends_with(" · Campaign"));
    shell.click(own.expect("the campaign's Fireball"));
    shell.expect_bounds("Show file", "the campaign's Fireball is open");
    shell.expect_bounds("id:nav-back", "Back returns to the built-in Fireball");
    shell.expect_no_target(
        "Delete entry",
        "Delete stays inside More even with room beside Copy",
    );
    shell.capture("library-scope__03-campaign-fireball__1200x800");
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
    assert!(kept && shown(&mut shell, "This file is read only."));
    let campaign_root = shell.campaign().path;
    let broken = campaign_root.join("Torn Page.md");
    splat_campaign::file_batch::outside::write(&broken, "---\nsplat_id: [\n---\n").unwrap();
    let gate = campaign_root.join("Sluice Gate.md");
    let gate_text = crate::library::note_text("Sluice Gate", "rule", None);
    splat_campaign::file_batch::outside::write(&gate, &gate_text).unwrap();
    reload(&mut shell);
    assert_eq!(
        shell.read_app(|app| app.library.open_file()).as_ref(),
        Some(&file)
    );
    let selected = shell.read_app(|app| app.library.selected().unwrap());
    shell.click(&format!("id:library-row-{selected}"));
    shell.press("shift-f10");
    shell.expect_unclipped("Delete entry");
    assert!(shell.shows_text(crate::gui::icons::REMOVE));
    shell.press("escape delete");
    loaded(&mut shell);
    assert!(!file.exists(), "Delete entry removed {}", file.display());
    let trash = shell
        .home()
        .join(".data/Trash/files")
        .join(file.file_name().unwrap());
    assert_eq!(
        std::fs::read(&trash).ok().as_ref(),
        Some(&bytes),
        "the deleted entry stays in the Trash"
    );
    let relative = file.strip_prefix(&campaign_root).unwrap().display();
    shell.expect_contains(&format!("Deleted “Fireball” from Campaign/{relative}."));
    assert!(shown(&mut shell, "Splat could not read Torn Page.md"));
    std::fs::remove_file(&broken).unwrap();
    shell.click(&format!("Undo delete Fireball · Campaign/{relative}"));
    loaded(&mut shell);
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
    assert_eq!(
        shell.read_app(|app| app.library.open_file()).as_ref(),
        Some(&file)
    );
    shell.expect_library_entry("Fireball");
    search(&mut shell, "fireball");
    scope(&mut shell, "Ashen Marches");
    shell.click("About Ashen Marches");
    assert_eq!(open_name(&mut shell), Some("Ashen Marches".to_owned()));
    shell.capture("library-scope__04-package-about-title__1200x800");
    shell.expect_words("No entries in Ashen Marches match “fireball”.");
    shell.click("id:library-show-hidden");
    let place = shell.read_app(|app| (app.library.view.scope, app.library.view.search.clone()));
    assert!(place == (crate::library::Scope::All, "fireball".to_owned()));
    shell.expect_library_entry("Fireball");
    search(&mut shell, "ashen marches wolf");
    shell.expect_library_entry("Cinder Wolf");
    search(&mut shell, "fireball");
    // The count is of the same sources and the same filter, and the press changes only the kind.
    let off = package_folder(&mut shell).with_file_name("cinder-rites");
    let module = crate::library::create_module(&off, "Cinder Rites", "cinder_rites").unwrap();
    let spell = crate::library::note_text("Fireball Rite", "spell", None);
    let spell = spell.replace("| Level | 1 |", "| Level | 3 |");
    std::fs::write(off.join("Fireball Rite.md"), spell).unwrap();
    shell.update_app(move |app| app.campaigns.register_module(module).unwrap());
    loaded(&mut shell);
    let mut third = Filter::default();
    third.toggle(Facet::SpellLevel, "3");
    let shown_as = |shell: &mut Shell| {
        let rows = list_heading(shell).1;
        let view = shell.read_app(|app| app.library.view.clone());
        (rows, view.scope, view.filter(), view.search)
    };
    shell.update_and_notify(|root| root.app.library.set_filter(third));
    let everywhere = shown_as(&mut shell).0;
    scope(&mut shell, "This campaign can use");
    let here = shown_as(&mut shell);
    assert_eq!((here.0, everywhere), (2, 3), "one is in the package");
    shell.click("Items");
    assert_eq!(shown_as(&mut shell).0, 0, "the filter holds in each kind");
    // Each section counts its matches, and a section with none keeps its row, without a number.
    let matches = |shell: &mut Shell, section: &str| {
        let row = shell.expect_unclipped(section);
        let texts = shell.texts().into_iter();
        let mut texts = texts.filter(|(text, at)| text != section && row.contains(&at.center()));
        Some(texts.next()?.0)
    };
    let counts = ["Spells", "Items"].map(|section| matches(&mut shell, section));
    assert_eq!(counts, [Some(here.0.to_string()), None]);
    shell.click(&format!("{} matches in other kinds", here.0));
    assert_eq!(shown_as(&mut shell), here);
    // A fact by name counts the other sources, also when these sources have no such entry.
    scope(&mut shell, "Cinder Rites");
    search(&mut shell, "cr:3");
    assert_eq!(shown_as(&mut shell).0, 0);
    shell.expect_words("No entries in Cinder Rites match “cr:3”.");
    shell.click("id:library-show-hidden");
    assert!(shown_as(&mut shell).0 > 0);
    scope(&mut shell, "Everything on this computer");
    // World and Encounters show these notes. A search lists them, and they open on their page.
    let run = crate::fixtures::RUN;
    let encounter = shell.campaign().path.join(format!("Encounters/{run}.md"));
    let open_file = |shell: &mut Shell| shell.read_app(|app| app.library.open_file());
    let destination = |shell: &mut Shell, name: &str, word: &str, page: &str| {
        shell.settle();
        let label = shell.target_starting(&format!("{name} · "));
        assert!(label.contains(word) && label.ends_with(page), "{label}");
        let row = shell.expect_unclipped(&label);
        assert!(
            shell
                .drawn_words()
                .iter()
                .any(|(words, at)| row.contains(&at.center()) && words.ends_with(page)),
            "show {page} in {label}"
        );
    };
    search(&mut shell, "Ambush ropes");
    destination(&mut shell, run, "ropes", "In Encounters");
    search(&mut shell, run);
    shell.target_starting(&format!("{run} · Encounter · In Encounters"));
    assert_eq!(open_file(&mut shell), None, "it opens on Enter only");
    shell.expect_words(&format!("Press Enter to open “{run}”."));
    shell.capture("library-scope__07-encounter-in-a-search__1200x800");
    shell.press("enter");
    assert_eq!(shell.page(), Page::Encounters);
    assert_eq!(shell.draft_name().as_deref(), Some(run));
    let rook = shell.world_entry("NPCs/Rook Ambry.md", "npc", "");
    let elder = shell.world_entry("NPCs/Rook Ambry the Elder.md", "npc", "");
    library(&mut shell);
    reload(&mut shell);
    search(&mut shell, "Rook Ambry");
    shell.expect_words("Press Enter to open “Rook Ambry”.");
    shell.press("down");
    shell.wait(std::time::Duration::from_millis(150));
    shell.expect_words("Press Enter to open “Rook Ambry the Elder”.");
    assert_eq!(shell.page(), Page::Library, "a pause keeps the page");
    // A sync puts a row above the chosen one, and Enter still opens the chosen one.
    shell.world_entry("NPCs/Rook Ambry Junior.md", "npc", "");
    reload(&mut shell);
    shell.expect_words("Press Enter to open “Rook Ambry the Elder”.");
    // Only the text holds one of the words, so the names alone do not find the row.
    search(&mut shell, "Ambry tonight");
    destination(&mut shell, "Rook Ambry the Elder", "tonight", "In World");
    shell.press("down down");
    assert_eq!(ring(&mut shell).as_deref(), Some("Rook Ambry the Elder"));
    shell.update_and_notify(|root| root.app.library.hold_search(true));
    reload(&mut shell);
    shell.expect_words("Searching…");
    assert_eq!(ring(&mut shell).as_deref(), Some("Rook Ambry the Elder"));
    shell.update_and_notify(|root| root.app.library.hold_search(false));
    assert_eq!(ring(&mut shell).as_deref(), Some("Rook Ambry the Elder"));
    shell.press("enter");
    assert_eq!(shell.read_app(|app| app.world_page.at.note), Some(elder));
    library(&mut shell);
    // The open file goes, while the ring is on a row that opens on Enter only.
    let folder = shell.campaign().path;
    let [hawk, owl] = ["Hawk", "Owl"].map(|name| folder.join(format!("Rook Ambry {name}.md")));
    for file in [&hawk, &owl] {
        let name = file.file_stem().unwrap().to_str().unwrap();
        let text = crate::library::note_text(name, "creature", None);
        std::fs::write(file, text).unwrap();
    }
    reload(&mut shell);
    search(&mut shell, "Rook Ambry");
    open_row(&mut shell, "Rook Ambry Hawk");
    shell.press("down");
    assert_eq!(ring(&mut shell).as_deref(), Some("Rook Ambry Junior"));
    std::fs::remove_file(hawk).unwrap();
    reload(&mut shell);
    assert_eq!(open_name(&mut shell).as_deref(), Some("Rook Ambry Owl"));
    assert_eq!(ring(&mut shell).as_deref(), Some("Rook Ambry Junior"));
    std::fs::remove_file(owl).unwrap();
    reload(&mut shell);
    search(&mut shell, "Rook Ambry");
    open_row(&mut shell, "Rook Ambry · NPC · In World");
    assert_eq!(shell.page(), Page::World);
    assert_eq!(shell.read_app(|app| app.world_page.at.note), Some(rook));
    library(&mut shell);
    let conflict = encounter.with_file_name("Sync conflict copy.md");
    std::fs::copy(&encounter, &conflict).unwrap();
    reload(&mut shell);
    let open_one = |shell: &mut Shell| {
        search(shell, run);
        shell.press("enter");
        assert_eq!(shell.page(), Page::Library);
        open_file(shell).expect("one of the two files")
    };
    // Two files have its id, so Splat does not choose one when the open file gets another name.
    let open = open_one(&mut shell);
    let moved = open.with_file_name("Moved by hand.md");
    std::fs::rename(&open, &moved).unwrap();
    reload(&mut shell);
    assert_eq!(open_file(&mut shell), None, "the reader opens no copy");
    std::fs::rename(&moved, &open).unwrap();
    reload(&mut shell);
    let open = open_one(&mut shell);
    let other = [encounter, conflict].into_iter().find(|file| *file != open);
    shell.screen_reader();
    let blocked = shell.accessible("Button", "Open in Encounters");
    assert_eq!(blocked["description"], crate::library::OPEN_NEEDS_ONE_FILE);
    reader_action(&mut shell, "Open in Encounters");
    assert_eq!(shell.page(), Page::Library);
    std::fs::remove_file(other.unwrap()).unwrap();
    reload(&mut shell);
    shell.click("Open in Encounters");
    assert_eq!(shell.page(), Page::Encounters);

    library(&mut shell);
    search(&mut shell, "Cinder Wolf");
    open_row(&mut shell, "Cinder Wolf · ");
    reader_action(&mut shell, "Open in Lookup");
    shell.expect_index();
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Cinder Wolf"));
    search(&mut shell, "Ember Cultist");
    open_row(&mut shell, "Ember Cultist · ");
    shell.expect_library_entry("Ember Cultist");
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Cinder Wolf"));
    shell.capture("library-scope__05-compare-in-lookup__1200x800");

    // A failed read must fit the same place as the creature's picture, above its stats.
    let art = package_folder(&mut shell).join("Art/cinder-wolf.png");
    let original = std::fs::read(&art).unwrap();
    std::fs::write(&art, "Half of a sync").unwrap();
    shell.press("f5");
    shell.settle();
    let frame = shell.expect_unclipped("Cinder Wolf");
    let (words, message) = shell
        .drawn_words()
        .into_iter()
        .find(|(words, _)| words.contains("Cannot read image"))
        .expect("the damaged picture has a visible reason");
    assert!(
        message.top() >= frame.top()
            && message.bottom() <= frame.bottom()
            && message.left() >= frame.left()
            && message.right() <= frame.right(),
        "the error must fit the art box: {words:?} {message:?} in {frame:?}"
    );
    // Show the full stat block too. At 800 px high its last line needs the scroll bar.
    shell.resize(1920., 1080.);
    shell.capture("library-scope__05a-damaged-art__1920x1080");
    shell.resize(1200., 800.);
    let frame = shell.expect_unclipped("Cinder Wolf");
    shell.hint_at(frame.center(), "cinder-wolf.png");
    shell.expect_contains("press F5");
    std::fs::write(&art, original).unwrap();
    shell.press("f5");
    shell.settle();
    let at = shell.expect_unclipped("Cinder Wolf").center();
    let shot = shell.screenshot();
    let scale = shot.width() as f32 / f32::from(shell.size().width);
    let ink = shot.get_pixel(
        (f32::from(at.x) * scale) as u32,
        (f32::from(at.y) * scale) as u32,
    );
    assert!(ink[0] > 160 && ink[2] < 80, "F5 restores the wolf: {ink:?}");

    // With two packages of one name, the closed menu says which one the list shows.
    let first = package_folder(&mut shell);
    let (second, _) = same_name_package(&mut shell);
    shell.click("id:library-scope");
    let empty = second.file_name().unwrap().to_string_lossy();
    shell.expect_unclipped(Query::menu(&format!("Ashen Marches · {empty} (0)")));
    shell.press("escape");
    for package in [second, first] {
        let folder = package.file_name().unwrap().to_string_lossy();
        let label = format!("Ashen Marches · {folder}");
        scope(&mut shell, &label);
        let menu = shell.expect_unclipped("What the Library shows value");
        assert_eq!(shell.expect_unclipped(&label), menu);
    }

    let mut cold = Shell::new("library-first-visit", Seed::Campaign);
    assert!(!cold.read_app(|app| app.library.loaded.is_some()));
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
    cold.click("id:library-new");
    let name = cold.update(|root, _, _| root.app.library.new_entry.name.clone());
    assert_eq!(name, "Smoke Drake", "the entry opened over the form");

    // The first visit after a restart finds the draft that the DM left in the entry.
    open_from_form(&mut cold, "Cinder Wolf");
    cold.press("ctrl-e");
    cold.replace_in("id:library-field-Hit Points", "41");
    open_from_form(&mut cold, "Ember Cultist");
    // The draft that waits keeps the campaign open. The campaign can still have a new name.
    assert!(cold.read_app(|app| app.blocked_switch().is_some()));
    cold.click_through(&["Campaign", "Link and folder"]);
    let campaign = cold.campaign().id;
    cold.click(&format!("id:campaign-rename-{campaign}"));
    cold.type_text("The Ash Road");
    cold.press("enter");
    assert_eq!(cold.campaign().name, "The Ash Road");
    cold.click("World");
    let mut cold = cold.reopen("library-first-visit");
    assert!(!cold.read_app(|app| app.library.loaded.is_some()));
    cold.press("ctrl-k");
    cold.expect_index();
    let wolf = package_folder(&mut cold).join("Creatures/Cinder Wolf.md");
    cold.update(|root, _, _| {
        crate::gui::pages::world::protect(root);
        let texts = &root.app.world_notes;
        assert!(
            texts.waits(campaign, wolf.to_str().unwrap()),
            "the package draft waits"
        );
        assert!(
            !texts.waits(campaign, "Creatures/Cinder Wolf.md"),
            "the campaign file is free"
        );
    });
    cold.type_text("Cinder Wolf");
    cold.click("Open in Library");
    loaded(&mut cold);
    cold.expect_library_entry("Cinder Wolf");
    assert!(cold.library_source_open());
    assert!(cold.library_draft().contains("| Hit Points | 41 |"));
    assert_eq!(cold.read_app(|app| app.library.left_drafts().count()), 0);
}

#[test]
fn the_library_watcher_keeps_a_draft_when_its_folder_changes_campaign() {
    let mut shell = Shell::small("library-other-campaign", Seed::Campaign);
    let file = shell.campaign().path.join("House/Oath.md");
    let original = crate::library::note_text("Oath", "rule", None);
    outside::create(&file, &original).unwrap();
    library(&mut shell);
    reload(&mut shell);
    search(&mut shell, "Oath");
    open_row(&mut shell, "Oath · Rule");
    shell.click_through(&["Markdown", "Markdown editor"]);
    shell.press("ctrl-end");
    shell.insert_text(DRAFT_WORDS);
    let draft = shell.library_draft();
    assert!(draft.contains(DRAFT_WORDS.trim()));
    let game = file.with_file_name("Campaign.md");
    let other = crate::library::note_text("Other", "campaign", Some("other"));
    // A row menu can stay open while a sync changes the file.
    let row = shell.target_starting("Oath · Rule");
    shell.right_click(&row);
    shell.expect_unclipped(Query::menu("Show file"));
    let changed = format!("{original}\nAnother campaign’s oath.\n");
    std::fs::write(&file, &changed).unwrap();
    shell.synced_change_of("House/Campaign.md", other.as_bytes(), |root| {
        let library = &root.app.library;
        library.disk.is_some() || library.failure().is_some()
    });
    shell.expect_no_target("Use disk version", "the file belongs to another campaign");
    shell.click(Query::menu("Show file"));
    assert!(
        shell.read(|root| root.opened_files.is_empty()),
        "an old menu opened the wrong file"
    );
    shell.focus_window_again();
    shell.expect_contains("House/Oath.md belongs to another campaign.");
    shell.expect_unclipped("Markdown editor");
    assert_eq!(shell.library_draft(), draft);
    assert!(shell.library_dirty());
    assert_eq!(read(&file), changed);
    for action in ["Edit in Obsidian", "Show file"] {
        shell.expect_no_target(action, "the reader has no link to another campaign");
    }
    shell.capture("library-other-campaign__draft__960x640");
    shell.click("Markdown editor");
    shell.press("ctrl-end");
    shell.insert_text(" More words.");
    let draft = shell.library_draft();
    assert!(draft.ends_with(" More words."));
    shell.right_click(&row);
    let menu = menu_items(&mut shell, "Copy link");
    assert!(
        !menu
            .iter()
            .any(|it| it == "Show file" || it == "Edit in Obsidian")
    );
    shell.press("escape");

    std::fs::remove_file(&game).unwrap();
    shell.focus_window_again();
    shell.expect_unclipped("Library file comparison");
    shell.click_through(&["Overwrite with my draft", "Replace file"]);
    assert_eq!(read(&file), draft);
    shell.click("Show file");
    assert_eq!(shell.read(|root| root.opened_files.len()), 1);

    // A sync can also move the note and restore another campaign at the old path.
    let moved = shell.campaign().path.join("Elsewhere/Oath.md");
    let new_version = format!("{draft}\nEdited elsewhere.\n");
    shell.click("Markdown editor");
    shell.press("ctrl-end");
    shell.insert_text(" New vow.");
    let draft = shell.library_draft();
    assert!(draft.ends_with(" New vow."));
    outside::create(&moved, &new_version).unwrap();
    std::fs::write(&file, &changed).unwrap();
    std::fs::write(game, other).unwrap();
    shell.focus_window_again();
    let focused_copy = |shell: &mut Shell, step| {
        shell.expect_focus("Copy my draft");
        let picture = shell.capture_pixels(step);
        shell.expect_ring_color(&picture, "Copy my draft", crate::gui::theme::colors().focus);
    };
    focused_copy(&mut shell, "library-other-campaign__returned__960x640");
    // Let Library finish first, then deliver the same change from Lookup.
    let folder = shell.campaign().path;
    shell.update_app(|app| {
        app.lookup.hold_reads = true;
        app.folder_changed(&folder);
    });
    assert!(shell.update_app(|app| app.lookup.wait_for_load()));
    shell.expect_focus("Copy my draft");
    shell.update_app(|app| {
        app.lookup.hold_reads = false;
        app.lookup.files_changed = true;
    });
    focused_copy(&mut shell, "library-other-campaign__rechecked__960x640");
    shell.expect_unclipped("Save my draft to Elsewhere/Oath.md");
    shell.expect_unclipped("Library file comparison");
    shell.expect_unclipped("Use disk version");
    shell.expect_unclipped("Show file");
    assert!(shell.read_app(|app| app.library.failure().is_none()));
    assert_eq!(shell.library_draft(), draft);
    let compared = shell.read_app(|app| app.library.disk.as_ref()?.text().cloned());
    assert_eq!(compared.as_deref(), Some(new_version.as_str()));
    shell.click("Show file");
    let shown = shell.read(|root| root.opened_files.last().cloned());
    assert!(shown.is_some_and(|url| url.ends_with("Elsewhere/Oath.md")));
    let save = "Save my draft to Elsewhere/Oath.md";
    shell.tab_into(save, 40);
    shell.expect_focus(save);
    shell.capture("library-other-campaign__moved__960x640");
    shell.press("enter");
    shell.expect_focus(Query::menu("Cancel"));
    shell.click("Replace file");
    assert_eq!(read(&moved), draft);
    assert_eq!(read(&file), changed);

    // Move it once more. This time Save gets there before the watcher.
    let next = shell.campaign().path.join("Shrine/Oath.md");
    let version = format!("{draft}\nAnother edit.\n");
    shell.click("Markdown editor");
    shell.press("ctrl-end");
    shell.insert_text(" Last vow.");
    let draft = shell.library_draft();
    assert!(draft.ends_with(" Last vow."));
    outside::create(&next, &version).unwrap();
    std::fs::write(&moved, &changed).unwrap();
    std::fs::copy(
        file.with_file_name("Campaign.md"),
        moved.with_file_name("Campaign.md"),
    )
    .unwrap();
    shell.press("ctrl-s");
    shell.settle();
    shell.expect_unclipped("Save my draft to Shrine/Oath.md");
    shell.expect_focus("Copy my draft");
    let compared = shell.read_app(|app| app.library.disk.as_ref()?.text().cloned());
    assert_eq!(compared.as_deref(), Some(version.as_str()));
    assert_eq!(shell.library_draft(), draft);
    assert_eq!(read(&moved), changed);
    assert_eq!(read(&next), version);
    shell.capture("library-other-campaign__save-moved__960x640");
}

#[test]
fn library_file_fault() {
    let mut shell = Shell::small("library-file-fault", Seed::Campaign);
    let path = package_folder(&mut shell).join("Creatures/Cinder Wolf.md");
    let text = std::fs::read(&path).unwrap();
    let mut not_text = text.clone();
    let at = text.windows(4).position(|w| w == b"Bite").unwrap();
    not_text[at] = 0xff;
    std::fs::write(&path, &not_text).unwrap();
    library(&mut shell);
    // The page starts narrow, with a menu for its sections.
    shell.click("Section");
    shell.press("escape");
    shell.resize(1200., 800.);
    shell.settle();
    shell.expect_bounds("Keyboard row", "the open section has the keyboard");
    scope(&mut shell, "Ashen Marches");
    search(&mut shell, "Cinder Wolf");
    let row =
        crate::gui::kit::probe::unique_name(|name| name.starts_with("Creatures/Cinder Wolf.md · "))
            .expect("the unreadable file's row, named by its path");
    shell.click(&row);
    shell.expect_bounds("Try again", "the fault offers Try again");
    shell.expect_no_target("Markdown", "a file that is not text has no Markdown");
    shell.capture("library-file-fault__01-package-file-not-text__1200x800");
    search(&mut shell, "Ash Exposure");
    open_row(&mut shell, "Ash Exposure · ");
    shell.click("Markdown");
    shell.press("ctrl-end");
    shell.type_text(DRAFT_WORDS);
    let kept = shell.library_draft();
    shell.click("id:library-about");
    shell.expect_contains("Homebrew creatures, spells and hazards");
    shell.press("shift-tab tab");
    let open = shell.expect_unclipped("id:library-about");
    let ring = shell.expect_bounds("Keyboard row", "the keyboard is in the sections");
    assert!(open.contains(&ring.center()), "it goes to the open section");
    // The sections become a menu and a list again, and the keyboard goes with them.
    for keys in ["", "enter", "enter escape"] {
        shell.resize(960., 640.);
        shell.settle();
        let menu = shell.expect_bounds("Section", "the narrow page has a menu");
        let at = crate::gui::kit::probe::focused()
            .expect("the menu has the keyboard")
            .0;
        assert!(menu.contains(&at.center()), "{at:?}");
        if !keys.is_empty() {
            shell.press(keys);
        }
        shell.resize(1200., 800.);
        shell.settle();
        let open = shell.expect_unclipped("id:library-about");
        let ring = shell.expect_bounds("Keyboard row", "the keyboard left the menu");
        assert!(open.contains(&ring.center()), "it goes to the open section");
    }
    search(&mut shell, "Cinder Wolf");
    shell.click(&row);
    shell.expect_bounds("Try again", "the fault opens while the draft waits");
    shell.open_draft(ASH_DRAFT);
    assert_eq!(shell.library_draft(), kept);
    // The list went to the rules with the draft.
    shell.click_through(&["Discard", "id:library-section-0-0"]);
    search(&mut shell, "Cinder Wolf");
    shell.click(&row);
    let other = shell.campaign().path.join("Creatures/Cinder Wolf.md");
    outside::create(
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
    shell.expect_unclipped(&issue);
    shell.tab_into(&issue, 5);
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

    // A line of the properties is gone. One press writes it again.
    let whole = String::from_utf8(text).unwrap();
    let torn = whole.replacen("splat_name: Cinder Wolf\n", "", 1);
    assert_ne!(whole, torn);
    std::fs::write(&path, &torn).unwrap();
    reload(&mut shell);
    shell.expect_words("splat_name is missing in the properties. Put the line back.");
    shell.expect_unclipped("Fix in editor");
    shell.capture("library-file-fault__02-lost-line__1200x800");
    shell.click("Add the missing lines");
    loaded(&mut shell);
    assert!(read(&path).contains("splat_name: Cinder Wolf\n"));
    shell.expect_words("Added the missing lines.");
    shell.capture("library-file-fault__03-line-is-back__1200x800");
    shell.click("Undo added lines");
    loaded(&mut shell);
    assert_eq!(read(&path), torn);
}

#[test]
fn library_prose_matches_keep_their_folders() {
    let views = crate::gui::harness::layouts("library-folder-match", Seed::Campaign, |shell| {
        let roots = [shell.campaign().path, package_folder(shell)];
        let folders = ["East", "West"];
        let hound = |name| {
            crate::library::note_text(name, "creature", None)
                + "**Watch.** The hound guards the harbour wall from moonrise until the first light of dawn.\n"
        };
        for root in roots {
            let duplicate = hound("Lost Hound");
            for folder in folders {
                let dir = root.join(folder);
                outside::create(dir.join("Twin Hound.md"), hound("Twin Hound")).unwrap();
                outside::create(dir.join("Lost Hound.md"), &duplicate).unwrap();
            }
        }
        shell.focus_window_again();
        shell.expect_index();
        library(shell);
        shell.screen_reader();
        let check = |shell: &mut Shell, source, capture| {
            scope(shell, source);
            shell.update_and_notify(|root| {
                root.app
                    .library
                    .choose_section(crate::library::Section::Creatures);
            });
            search(shell, "moonrise");
            shell.capture_layout(capture);
            let mut shown = 0;
            for folder in folders {
                let suffix = format!("{folder}/");
                let row = |hound| {
                    names_starting(hound)
                        .into_iter()
                        .find(|name| name.ends_with(&suffix))
                        .expect("the row ends with its own folder")
                };
                let name = row("Twin Hound · ");
                assert!(name.contains("moonrise"), "{name}");
                shell.accessible("ListBoxOption", &name);
                let area = shell.expect_unclipped(&name);
                let text = shell.drawn_in(area);
                assert!(
                    text.contains("moonrise") && text.contains(&suffix),
                    "{text}"
                );
                shown += text.chars().count();
                let warning = row("Lost Hound · ");
                assert!(warning.contains(crate::library::SAME_ENTRY), "{warning}");
                shell.accessible("ListBoxOption", &warning);
                let area = shell.expect_unclipped(&warning);
                let text = shell.drawn_in(area);
                assert!(
                    text.contains(crate::library::SAME_ENTRY) && text.contains(&suffix),
                    "{text}"
                );
                assert!(!text.contains("·…") && !text.contains("· …"), "{text}");
            }
            shown
        };
        let shown = [
            check(
                shell,
                "Made for this campaign",
                "library-folder-match-campaign",
            ),
            check(shell, "Ashen Marches", "library-folder-match-package"),
        ];
        check_package_editions(shell);
        shown
    });
    for source in 0..2 {
        let shown = views.map(|view| view[source]);
        assert!(
            shown.desktop > shown.narrow && shown.full_4k >= shown.desktop,
            "wider rows show more of the passage: {shown:?}"
        );
    }
}

/// The package name alone cannot distinguish two editions, even in different subfolders.
fn check_package_editions(shell: &mut Shell) {
    let entries = [
        ("Aardwolf of the Marches", ""),
        ("Adder", "East/"),
        ("Adder", "West/"),
    ];
    // Two series use the same years. The fifth package has no edition.
    let editions = [
        ("2014", "bestiary-of-the-marches-2014", &entries[..]),
        ("2024", "bestiary-of-the-marches-2024", &entries[..]),
        ("monsters", "monsters", &entries[..]),
        ("2014", "codex-of-the-marshes-2014", &entries[..1]),
        ("2024", "codex-of-the-marshes-2024", &entries[..1]),
    ];
    for (_, folder, creatures) in editions {
        let root = package_folder(shell).with_file_name(folder);
        let id = folder.replace('-', "_");
        let module = crate::library::create_module(&root, "Bestiary", &id).unwrap();
        for &(name, branch) in creatures {
            let path = root.join(branch).join(format!("{name}.md"));
            outside::create(path, crate::library::note_text(name, "creature", None)).unwrap();
        }
        shell.update_app(|app| app.campaigns.register_module(module).unwrap());
    }
    reload(shell);
    shell.click("id:library-search-clear");
    shell.update_and_notify(|root| {
        root.app.library.choose_scope(crate::library::Scope::All);
        root.app
            .library
            .choose_section(crate::library::Section::Creatures);
    });
    // Changing scope can reveal the previously selected Hound below these rows.
    shell.update_and_notify(|root| {
        let scroll = root.pages.library.keys.scroll();
        scroll.scroll_to_item_strict(0, gpui::ScrollStrategy::Top);
    });
    shell.capture_layout("library-folder-match-editions");
    let mut labels = std::collections::HashSet::new();
    for &(name, branch) in &entries {
        if branch == "East/" {
            // The extra packages push the last Adders past the bottom at minimum height.
            shell.update_and_notify(|root| {
                root.pages
                    .library
                    .keys
                    .scroll()
                    .scroll_to_item_strict(editions.len(), gpui::ScrollStrategy::Top);
            });
        }
        for (year, folder, creatures) in editions {
            if !creatures.contains(&(name, branch)) {
                continue;
            }
            let suffix = format!("{folder}/{branch}");
            let rows = names_starting(&format!("{name} · "));
            let row = rows
                .iter()
                .find(|row| row.ends_with(&suffix))
                .unwrap_or_else(|| panic!("missing {name} in {suffix} among {rows:?}"));
            shell.accessible("ListBoxOption", row);
            let area = shell.expect_unclipped(row);
            let drawn = shell.drawn_in(area);
            assert!(
                drawn.contains(&format!("{year}/{branch}")),
                "the edition and branch must stay visible in {row:?}, drew {drawn:?}"
            );
            let clue = shell
                .drawn_words()
                .into_iter()
                .find(|(text, at)| {
                    area.contains(&at.center()) && text.contains(&format!("{year}/{branch}"))
                })
                .expect("drawn package and branch")
                .0;
            assert!(
                labels.insert((name, clue.clone())),
                "repeated {clue:?} for {row:?}"
            );
        }
    }
}

#[test]
fn library_names_the_source_and_folder_of_table_twins() {
    let views = crate::gui::harness::layouts("library-table-twins", Seed::Campaign, |shell| {
        for name in ["Sun", "Fog"] {
            let module =
                crate::library::create_module(&shell.home().join(name), name, &name.to_lowercase())
                    .unwrap();
            for folder in ["East", "West"] {
                let guard = crate::library::note_text("Abe", "creature", None);
                outside::create(module.path.join(folder).join("Abe.md"), guard).unwrap();
            }
            shell.update_app(|app| app.campaigns.register_module(module).unwrap());
        }
        library(shell);
        shell.update_and_notify(|root| {
            root.app.library.choose_scope(crate::library::Scope::All);
            root.app
                .library
                .choose_section(crate::library::Section::Creatures);
        });
        shell.capture_layout("library-table-twins");
        for source in ["Sun", "Fog"] {
            for folder in ["East/", "West/"] {
                let suffix = format!("{source} · {folder}");
                let name = names_starting("Abe · ")
                    .into_iter()
                    .find(|row| row.ends_with(&suffix))
                    .expect("the full row names both");
                let row = shell.expect_unclipped(&name);
                let text = shell.drawn_in(row);
                assert!(
                    text.contains(source) && text.contains(folder),
                    "{name} drew {text}"
                );
            }
        }
        shell.whole_rows("library-row-")
    });
    assert!(
        views.narrow > views.minimum && views.desktop > views.narrow && views.tall > views.desktop,
        "{views:?}"
    );
}

#[test]
fn a_package_distinguishes_its_creatures_before_adding_to_a_draft() {
    let mut shell = Shell::small("library-package-hounds", Seed::Campaign);
    let root = package_folder(&mut shell);
    // Keep the two chosen IDs and keys, with the same name, numbers and different attacks.
    let wolf = root.join("Creatures/Cinder Wolf.md");
    let cultist = root.join("Creatures/Ember Cultist.md");
    let east = read(&wolf).replace("Cinder Wolf", "Twin Hound");
    let east_id = crate::content_workspace::note_id(&east).unwrap();
    let west_id = crate::content_workspace::note_id(&read(&cultist)).unwrap();
    let west = east
        .replace(&east_id.to_string(), &west_id.to_string())
        .replace("creatures/cinder_wolf", "creatures/ember_cultist")
        .replace("Bite.", "Ember Bite.");
    std::fs::remove_file(wolf).unwrap();
    std::fs::remove_file(cultist).unwrap();
    outside::create(root.join("East/Twin Hound.md"), east).unwrap();
    outside::create(root.join("West/Twin Hound.md"), west).unwrap();
    shell.focus_window_again();
    shell.expect_index();
    shell.show_page(Page::Encounters);
    shell.type_in("New encounter", "Deep Ford");
    library(&mut shell);
    shell.screen_reader();
    scope(&mut shell, "Ashen Marches");
    shell.update_and_notify(|root| {
        root.app
            .library
            .choose_section(crate::library::Section::Creatures)
    });
    search(&mut shell, "Twin Hound");
    for table in [false, true] {
        if table {
            shell.resize(1920., 1080.);
            shell.click("id:library-search-clear");
            shell.expect_unclipped("Sort by CR");
        }
        for folder in ["East/", "West/"] {
            let row = names_starting("Twin Hound · ")
                .into_iter()
                .find(|row| row.ends_with(folder))
                .expect("the package row names the folder");
            shell.accessible("ListBoxOption", &row);
            let area = shell.expect_unclipped(&row);
            assert!(shell.drawn_in(area).contains(folder));
        }
        shell.capture_step("library-package-hounds");
    }
    let row = names_starting("Twin Hound · ")
        .into_iter()
        .find(|row| row.ends_with("West/"))
        .unwrap();
    shell.right_click(&row);
    shell.click(Query::menu("Add to Deep Ford"));
    let added = shell.read(|root| {
        root.app
            .encounters
            .roster_lines(&root.ctx, None)
            .last()
            .unwrap()
            .creature
    });
    assert_eq!(added, Some(west_id));
    shell.expect_unclipped("Undo add Twin Hound · West/");
}

#[test]
fn library_to_encounter_copy() {
    let mut shell = Shell::new("library-to-encounter", Seed::Campaign);
    shell.show_page(Page::Encounters);
    shell.type_in("New encounter", "Deep Ford");
    assert_eq!(shell.draft_name().as_deref(), Some("Deep Ford"));
    shell.capture("library-to-encounter__01-draft-open__1200x800");
    library(&mut shell);
    search(&mut shell, "aboleth");
    open_row(&mut shell, "Aboleth · ");
    shell.expect_library_entry("Aboleth");
    shell.capture("library-to-encounter__02-library-entry__1200x800");
    reader_action(&mut shell, "Copy to…");
    assert!(shell.read_app(|app| app.copy_dialog.is_some()));
    wait_for_copy_plan(&mut shell);
    let field = shell.expect_unclipped("Copy name");
    shell.expect_words("Copy “Aboleth” to…");
    shell.type_text("Deep Aboleth");
    assert_eq!(field, shell.expect_unclipped("Copy name"));
    assert_eq!(
        shell.read_app(|app| app.copy_dialog.as_ref().map(|dialog| dialog.name.clone())),
        Some("Deep Aboleth".to_owned()),
        "the name field holds the keyboard, its words selected"
    );
    let keeps_name = |shell: &mut Shell| shown(shell, "Another entry has this name.");
    assert!(!keeps_name(&mut shell));
    shell.press("ctrl-a");
    shell.type_text("Aboleth");
    assert!(keeps_name(&mut shell), "a copy that keeps its name says so");
    assert!(
        shell.has_text(|words| words.contains("links by name then open the copy")
            && words.contains("Links with an id do not change."))
    );
    assert_eq!(field, shell.expect_unclipped("Copy name"));
    shell.click("Copy");
    wait_for_copy(&mut shell);
    let words = "Copied “Aboleth” to The Emberfall Marches/Creatures.";
    assert!(shell.shows_text(words), "the page has the one result");
    expect_editor_keyboard(&mut shell);
    assert_eq!(shell.library_search(), "aboleth", "the search stays");
    shell.expect_unclipped("Show the original");
    shell.capture("library-to-encounter__03-copied__1200x800");
    let copied = shell.campaign().path.join("Creatures/Aboleth.md");
    let copy_text = read(&copied);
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
    let roster =
        |shell: &mut Shell| shell.read_app(|app| app.encounters.roster_names().unwrap().len());
    let before = roster(&mut shell);
    let moved = copied.with_extension("hold");
    std::fs::rename(&copied, &moved).unwrap();
    for missing in [true, false] {
        if !missing {
            std::fs::write(&copied, format!("{copy_text}\nOutside words.")).unwrap();
        }
        reader_action(&mut shell, "Add to Deep Ford");
        shell.expect_words(
            "Could not add “Aboleth”. Check Creatures/Aboleth.md and try again, or reload the Library.",
        );
        assert_eq!(roster(&mut shell), before, "missing: {missing}");
    }
    std::fs::remove_file(&copied).unwrap();
    std::fs::rename(&moved, &copied).unwrap();
    reader_action(&mut shell, "Add to Deep Ford");
    assert_eq!(shell.page(), Page::Library);
    shell.expect_words("Added “Aboleth” from Creatures/Aboleth.md to “Deep Ford”.");
    assert!(
        !shell.has_text(|text| text.starts_with("Could not add")),
        "the refusal ends when the same act goes through"
    );
    shell.expect_unclipped("Open draft");
    shell.capture("library-to-encounter__03a-added-in-library__1200x800");
    shell.click("Recent actions");
    shell.click("Undo copy Aboleth to The Emberfall Marches/Creatures");
    assert!(
        copied.is_file()
            && shell.has_text(|text| text.contains("The open roster uses this creature")),
        "Undo copy keeps the draft’s reference until Undo add"
    );
    shell.click("Undo add Aboleth");
    assert_eq!(roster(&mut shell), before);
    library(&mut shell);
    assert!(copied.is_file());
    shell.expect_no_target("Open draft", "leaving Library ends the addition notice");
    shell.click("Undo copy Aboleth to The Emberfall Marches/Creatures");
    loaded(&mut shell);
    assert!(!copied.exists(), "Undo removed {}", copied.display());
    let open = shell.read_app(|app| app.library.reading().map(|open| open.file.0));
    assert_eq!(
        open,
        Some(crate::library::OwnerKey::Builtin),
        "the original"
    );

    search(&mut shell, "aboleth");
    open_row(&mut shell, "Aboleth · ");
    reader_action(&mut shell, "Copy to…");
    wait_for_copy_plan(&mut shell);
    shell.click("Copy");
    wait_for_copy(&mut shell);
    reader_action(&mut shell, "Add to Deep Ford");
    shell.click("Open draft");
    shell.expect_focus("Find a creature or party member");
    shell.click_through(&["Save encounter", "id:encounter-back"]);
    assert!(shell.read_app(|app| app.encounters.draft_name().is_none()));
    library(&mut shell);
    shell.click_through(&[
        "Recent actions",
        "Undo copy Aboleth to The Emberfall Marches/Creatures",
    ]);
    assert!(
        copied.is_file()
            && shell.has_text(|text| text.contains("The saved roster") && text.contains("Deep Ford.md")),
        "Undo copy must keep the creature used by the saved encounter"
    );
}

#[test]
fn remove_package_in_use() {
    let mut shell = Shell::new("remove-package-in-use", Seed::Campaign);
    let remove = "Remove Ashen Marches from Splat";
    // Another file with the name of an encounter names the creature with no id, and a new encounter
    // is not saved.
    let ambush = shell.campaign().path.join("Encounters/Bridge Ambush.md");
    let twin = ambush.with_file_name("Night").join("Bridge Ambush.md");
    let text = read(&ambush);
    let id = crate::content_workspace::note_id(&text)
        .unwrap()
        .to_string();
    let wolf = text.lines().find(|line| line.contains("actor_wolf_1"));
    let (_, wolf) = wolf.unwrap().split_once("[[").unwrap();
    let wolf = wolf.split_once("]]").unwrap().0;
    let text = text
        .replace(&id, &uuid::Uuid::from_u128(1).to_string())
        .replace(wolf, "Cinder Wolf");
    // No row of the copy has an id from the package.
    let rows = text.split_inclusive('\n');
    let text: String = rows.filter(|row| !row.contains("actor_cultist")).collect();
    assert!(text.contains("[[Cinder Wolf]]"), "{text}");
    outside::create(&twin, text).unwrap();
    // An encounter that shares a name and loses nothing, and a group whose creature cannot join a
    // fight yet.
    let note = |id: u128, kind: &str, name: &str, body: &str| {
        let id = uuid::Uuid::from_u128(id);
        format!(
            "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: {kind}\nsplat_name: {name}\n---\n\n{body}"
        )
    };
    let wisp = package_folder(&mut shell).join("Creatures/Ash Wisp.md");
    std::fs::write(wisp, note(2, "creature", "Ash Wisp", "A wisp.\n")).unwrap();
    let quiet = note(3, "encounter", "Shrine of Cinders", "Nobody is here.\n");
    std::fs::write(twin.with_file_name("Shrine of Cinders.md"), quiet).unwrap();
    let wisps = format!(
        "## Members\n\n| Count | Creature | Name | Changes | Note |\n| --- | --- | --- | --- | --- |\n| 2 | [[{}]] | | | |\n",
        uuid::Uuid::from_u128(2)
    );
    let wisps = note(4, "encounter_group", "Wisps", &wisps);
    std::fs::write(twin.with_file_name("Wisps.md"), wisps).unwrap();
    shell.show_page(Page::Encounters);
    shell.update_app(|app| app.check_files());
    shell.settle();
    assert!(shell.poll_until(100, |shell| shell.read_app(|app| !app.encounters.busy())));
    shell.type_in("New encounter", "Deep Ford");
    shell.type_in("Find a creature or party member", "Cinder Wolf");
    assert!(shell.poll_until(100, |shell| shell.has_target("Add Cinder Wolf")));
    shell.click("Add Cinder Wolf");
    library(&mut shell);
    manage_packages(&mut shell);
    shell.click("Show the entries of Ashen Marches");
    let shown = shell.read_app(|app| (app.library.form, app.library.view.scope));
    assert!(matches!(
        shown,
        (
            crate::library::Form::Closed,
            crate::library::Scope::Package(_)
        )
    ));
    manage_packages(&mut shell);
    // The words below name three of them.
    let losing = shell.read_app(|app| {
        let package = app.campaigns.modules()[0].id;
        app.encounters.with_creatures_of(package)
    });
    let encounters = [
        "Bridge Ambush · Encounters",
        "Bridge Ambush · Night",
        "Deep Ford",
        "Shrine of Cinders · Encounters",
    ];
    assert_eq!(
        losing,
        [encounters.map(String::from).to_vec(), vec!["Wisps".into()]]
    );
    shell.click(remove);
    loaded(&mut shell);
    assert!(shell.read_app(|app| app.campaigns.modules().is_empty()));
    assert!(
        shell.has_text(|text| text
            .starts_with("Removed “Ashen Marches” from Splat. Its files stay in ")
            && text.contains("The Emberfall Marches chose it")
            && text.contains(
                "4 encounters lose creatures: Bridge Ambush · Encounters, Bridge Ambush · Night, Deep Ford and 1 more."
            )
            && text.contains("1 group loses creatures: Wisps.")),
        "the result names the package, its folder and who used it: {:?}",
        shell.read_app(|app| app
            .library
            .acts
            .newest_first()
            .next()
            .map(|act| act.words.clone()))
    );
    shell.expect_unclipped("Show all names");
    shell.expect_unclipped("Undo remove Ashen Marches");
    shell.capture("remove-package-in-use__02-package-unregistered-with-undo__1200x800");
    // The list scrolls its last row clear of the result, and nothing moves when the result goes.
    let bar = shell.expect_unclipped("Window results");
    let end = gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-1e6)));
    shell.scroll(gpui::point(px(450.), px(400.)), end, Default::default());
    let name = shell.read_app(|app| {
        let library = &app.library;
        let last = library.found().unwrap().len() - 1;
        library
            .entry_row(last, None, &[])
            .expect("the last entry")
            .name
    });
    let subject = shell.target_starting(&format!("{name} · "));
    let menu = format!("More actions for {subject}");
    let last = shell.expect_unclipped(&menu);
    assert!(last.bottom() <= bar.top(), "{bar:?} over {last:?}");
    shell.capture("remove-package-in-use__03-last-row-clear__1200x800");
    shell.wait(std::time::Duration::from_secs(9));
    shell.expect_no_target("Window results", "its time is over");
    assert_eq!(shell.expect_unclipped(&menu), last);

    // Tab reaches the first drawn entry even when no one has chosen a row.
    let first = top_row(&mut shell);
    let (row, clip) = Query::from(&first).control();
    assert!(
        row.top() < clip.top() && row.bottom() > clip.top(),
        "{row:?} in {clip:?}"
    );
    assert_eq!(ring(&mut shell), None);
    let reading = open_name(&mut shell);
    let mark = shell.tab_to_active_row("id:library-search");
    let shown = shell.expect_unclipped(&first);
    assert!(mark.contains(&shown.center()));
    assert_eq!(open_name(&mut shell), reading);
    shell.capture("remove-package-in-use__05-tab-into-list__1200x800");

    shell.click("id:library-package-name");
    shell.click("Recent actions");
    shell.tab_into("Show all names", 80);
    shell.press("enter");
    shell.expect_focus("id:library-removal-close");
    shell.expect_unclipped(Query::under("library-removal", "Undo remove Ashen Marches"));
    shell.expect_words("The Emberfall Marches");
    for name in encounters {
        shell.expect_words(name);
    }
    shell.expect_words("Wisps");
    assert!(!shell.shows_text("Shrine of Cinders · Night"));
    shell.capture("remove-package-in-use__all-names__1200x800");
    shell.press("escape");
    shell.expect_focus("Show all names");
    shell.click("Undo remove Ashen Marches");
    loaded(&mut shell);
    assert_eq!(shell.read_app(|app| app.campaigns.modules().len()), 1);
    shell.expect_no_target("Undo remove Ashen Marches", "the Undo ran once");
    shell.expect_no_target("Show all names", "the list belongs to the removal");

    // The Campaign page follows the removal and its Undo.
    shell.click("Campaign");
    shell.expect_unclipped("Use Ashen Marches");
    library(&mut shell);
    shell.click(remove);
    loaded(&mut shell);
    shell.click("Campaign");
    shell.expect_no_target("Use Ashen Marches", "the package left Splat");
    shell.expect_contains("Ashen Marches is not in your packages.");
    shell.capture("remove-package-in-use__04-campaign-without-the-package__1200x800");
    shell.press("ctrl-z ctrl-z");
    shell.settle();
    shell.expect_unclipped("Use Ashen Marches");
}

#[test]
fn remove_package_names_layout() {
    let long = "Ambush · East bank of the River of Ashes between the two ruined keeps of High Fell";
    let groups = || (1..=100).map(|n| format!("Watch {n}")).collect::<Vec<_>>();
    let rows = crate::gui::harness::layout(
        "remove-package-names",
        Seed::Campaign,
        |shell| {
            library(shell);
            shell.update_and_notify(|root| {
                let app = &mut root.app;
                let module = app.campaigns.modules()[0].clone();
                let losing = [vec![long.into()], groups()];
                app.library.unregister(&module, losing, &mut app.campaigns);
            });
            loaded(shell);
            shell.expect_unclipped("Show all names");
            shell.expect_unclipped("Undo remove Ashen Marches");
            shell.capture_layout("remove-package-summary");
            shell.click("Show all names");
        },
        |shell| {
            shell.expect_words(long);
            shell.expect_words("Watch 1");
            let undo = || Query::under("library-removal", "Undo remove Ashen Marches");
            shell.expect_unclipped(undo());
            shell.expect_unclipped("id:library-removal-close");
            shell.expect_unclipped("Next");
            let shown =
                |shell: &mut Shell| shell.visible_words().filter(|s| s.starts_with("Watch "));
            let rows = shown(shell).count();
            shell.click("Next");
            shell.expect_words(&format!("Watch {}", rows + 1));
            shell.click("Previous");
            shell.expect_words("Watch 1");
            if shell.size().width == px(1200.) {
                let mut all = shown(shell).collect::<Vec<_>>();
                while all.len() < 100 {
                    shell.click("Next");
                    let before = all.len();
                    all.extend(shown(shell));
                    assert!(all.len() > before);
                }
                assert_eq!(all, groups());
                shell.click("id:library-removal-close");
                // A later, unrelated Undo must survive Undo of the removal.
                manage_packages(shell);
                shell.type_in("id:library-package-name", "Winter");
                shell.click_through(&["Discard new package", "Recent actions", "Show all names"]);
                shell.expect_words("Watch 1");
                shell.click(undo());
                loaded(shell);
                assert_eq!(shell.read_app(|app| app.campaigns.modules().len()), 1);
                shell.click("Recent actions");
                shell.expect_no_target("Show all names", "that removal was undone");
                shell.click("Undo discard of New package");
                assert_eq!(
                    shell.read_app(|app| app.library.package.creation.name.clone()),
                    "Winter"
                );
            }
            rows
        },
    );
    assert!(rows.minimum < rows.compact && rows.compact < rows.desktop);
    assert!(rows.desktop < rows.tall);
    assert_eq!(rows.narrow, rows.desktop, "one reading width");
    assert_eq!(rows.tall, rows.full_4k);
}

/// While `Searching…` shows, Enter is for the words, and a row that the DM chose is for itself.
fn presses_while_a_search_runs(shell: &mut Shell) {
    fn ask(shell: &mut Shell, old: &str, new: &str) -> Vec<String> {
        shell.replace_in("id:library-search", old);
        shell.update_and_notify(|root| root.app.library.hold_search(true));
        let rows = shell.read_app(|app| {
            let library = &app.library;
            let name = |row| Some(library.entry_row(row, None, &[])?.name);
            (0..3).map_while(name).collect()
        });
        shell.replace_in("id:library-search", new);
        shell.expect_words("Searching…");
        rows
    }
    let answer = |shell: &mut Shell| {
        shell.update_and_notify(|root| root.app.library.hold_search(false));
        assert!(!shell.shows_text("Searching…"));
    };
    // The entry, and whether the DM chose it: such an entry stays when other words follow.
    let open = |shell: &mut Shell| {
        let library = |app: &crate::Splat| {
            Some((
                app.library.open_name()?.to_owned(),
                app.library.place()?.preview,
            ))
        };
        let (name, preview) = shell.read_app(library).expect("an open entry");
        (name, !preview)
    };
    let fireball = || ("Fireball".to_owned(), true);

    // With or without a click first, the new answer moves the chosen file
    // during the pause. The reader must not open another best match instead.
    let current = |shell: &mut Shell| {
        shell.read_app(|app| {
            app.library
                .note_file(app.library.selected().unwrap())
                .unwrap()
        })
    };
    for click in [false, true] {
        ask(shell, "wolf", "w");
        let (row, chosen, file) = shell.read_app(|app| {
            let lib = &app.library;
            let rows = lib.rows().unwrap();
            let first = lib.found().unwrap().note(0).unwrap();
            let second = lib.found().unwrap().note(1).unwrap();
            (first, rows.id(1).unwrap(), lib.note_file(second).unwrap())
        });
        if click {
            shell.click(&format!("id:library-row-{row}"));
        }
        let before = current(shell);
        shell.press("down");
        answer(shell);
        let moved = shell
            .read_app(|app| app.library.rows().unwrap().row_of(&chosen))
            .unwrap();
        assert_ne!(moved, 1, "the chosen file changed row");
        assert_eq!(
            current(shell),
            before,
            "the answer waits for the pending choice"
        );
        shell.wait(std::time::Duration::from_millis(150));
        assert_eq!(
            current(shell),
            file,
            "the preview follows the chosen file across a late answer"
        );
    }

    ask(shell, "wolf", "fireball");
    shell.press("down");
    answer(shell);
    shell.wait(std::time::Duration::from_millis(150));
    assert_eq!(
        open(shell),
        ("Fireball".into(), false),
        "the chosen row went away"
    );

    let wolves = ask(shell, "wolf", "fireball");
    assert!(
        wolves.len() > 2 && !wolves[0].contains("Fireball"),
        "{wolves:?}"
    );
    let before = open(shell);
    shell.press("enter");
    assert_eq!(open(shell), before, "Enter takes no row of the old words");
    answer(shell);
    assert_eq!(open(shell), fireball(), "Enter opens the best match");
    assert_eq!(shell.library_search(), "fireball");
    shell.press("ctrl-f");
    shell.expect_bounds("Find", "Ctrl+F finds in the entry that Enter opened");
    shell.press("escape");

    ask(shell, "wolf", "fire");
    shell.press("enter");
    shell.type_in("id:library-search", "ball");
    answer(shell);
    let best = ("Fireball".to_owned(), false);
    assert_eq!(open(shell), best, "other words end the wait of Enter");

    let nothing = ask(shell, "zzqx", "fireball");
    assert!(nothing.is_empty(), "{nothing:?}");
    shell.press("enter");
    answer(shell);
    assert_eq!(open(shell), fireball(), "Enter needs no old row");

    let wolves = ask(shell, "wolf", "fireball");
    shell.press("down enter");
    let second = (wolves[1].clone(), true);
    assert_eq!(open(shell), second, "Down chose a row");
    answer(shell);
    assert_eq!(open(shell), second, "the answer leaves it");

    let wolves = ask(shell, "wolf", "fireball");
    let row = shell.read(|root| root.app.library.found().unwrap().note(2).unwrap());
    shell.press("enter");
    shell.click(&format!("id:library-row-{row}"));
    let third = (wolves[2].clone(), true);
    assert_eq!(
        open(shell),
        third,
        "a click opens the row that the DM pressed"
    );
    answer(shell);
    assert_eq!(open(shell), third, "the answer leaves it");
    shell.expect_words(&format!("Outside these results: {}", wolves[2]));

    // Enter ends when the DM sees anything else than at the press.
    ask(shell, "wolf", "fireball");
    shell.press("enter");
    shell.click("id:library-new");
    answer(shell);
    let form = shell.read_app(|app| app.library.form);
    assert_eq!(form, crate::library::Form::Entry, "the new form stays");
    shell.press("escape");
    ask(shell, "wolf", "fireball");
    shell.press("enter");
    shell.click("World");
    answer(shell);
    library(shell);
    assert_eq!(open(shell), best, "Enter ends with the page");
    ask(shell, "wolf", "fireball");
    shell.press("enter");
    let campaigns = shell.read_app(|app| {
        let home = app.campaigns.active_id();
        let mut all = app.campaigns.all().iter().map(|campaign| campaign.id);
        [all.find(|id| Some(*id) != home), home]
    });
    for campaign in campaigns {
        shell.update_and_notify(|root| root.app.campaigns.choose(campaign));
        loaded(shell);
        assert_eq!(shell.library_search(), "fireball");
        answer(shell);
        assert_eq!(open(shell), best, "Enter ends with the campaign");
    }
    // The DM clears the search, so the groups come back. The late answer opens nothing.
    shell.click("id:library-search");
    shell.press("enter");
    assert_eq!(open(shell), fireball(), "the entry of `Recent`");
    ask(shell, "goblin warrior", "fireball");
    let goblin = |chosen| ("Goblin Warrior".to_owned(), chosen);
    shell.press("enter");
    shell.replace_in("id:library-search", "");
    assert_eq!(shell.library_search(), "");
    shell.expect_words("Recent");
    answer(shell);
    assert_eq!(open(shell), goblin(false), "Enter ends with the search");
    shell.press("enter");
    assert_eq!(open(shell), goblin(true), "Enter takes the open entry");
    // A row opens in place of a draft, which waits for its entry.
    search(shell, "ash exposure");
    shell.press("enter");
    shell.click_through(&["Markdown", "Markdown editor"]);
    shell.press("ctrl-end");
    shell.type_text("Unsaved.");
    let wolves = ask(shell, "wolf", "fireball");
    let row = shell.read(|root| root.app.library.found().unwrap().note(2).unwrap());
    shell.press("enter");
    shell.click(&format!("id:library-row-{row}"));
    let wolf = (wolves[2].clone(), true);
    assert_eq!(open(shell), wolf);
    answer(shell);
    assert_eq!(open(shell), wolf, "the wolf stays");
    search(shell, "ash exposure");
    assert_eq!(shell.read_app(|app| app.library.open_file()), None);
    shell.expect_words("Press Enter to open “Ash Exposure”.");
    shell.press("enter");
    assert!(shell.library_draft().contains("Unsaved."));
    shell.update_and_notify(|root| root.app.library.discard());
    // The second time, the closed Lookup still holds the wolf. The DM sees something new again.
    for _ in 0..2 {
        ask(shell, "wolf", "fireball");
        shell.press("enter");
        let at = shell.expect_bounds(&format!("id:library-row-{row}"), "the wolf");
        shell.click_at_with(at.center(), gpui::Modifiers::control());
        assert_eq!(shell.lookup_entry_name().as_ref(), Some(&wolves[2]));
        answer(shell);
        assert_eq!(open(shell), best, "Enter ends when Lookup opens");
        shell.click("Close Lookup");
    }
    shell.click("id:library-search");
    shell.press("escape");
}

#[test]
fn library_keys() {
    use std::time::Duration;
    let pause = Duration::from_millis(150);
    let mut shell = Shell::new("library-keys", Seed::Campaign);
    library(&mut shell);
    assert!(shell.read_root_window(|root, window, _| root.pages.library.keys.focused(window)));
    let name = |shell: &mut Shell, row: usize| {
        shell
            .read_app(move |app| app.library.entry_row(row, None, &[]).map(|row| row.name))
            .expect("the row")
    };
    // The first row of a list of all kinds is a heading.
    let initial = name(&mut shell, 2);
    shell.screen_reader();
    shell.press("home");
    let first = name(&mut shell, 1);
    let [one, two] = [&first, &initial].map(|name| shell.target_starting(&format!("{name} · ")));
    shell.expect_accessible_focus(&one);
    shell.press("down");
    shell.expect_accessible_focus(&two);
    for row in [&one, &two] {
        shell.accessible("Button", &format!("More actions for {row}"));
    }
    shell.press("enter");
    shell.expect_entry_after(&initial, "the loaded list takes keys before a click");
    shell.expect_focus("Read");
    scope(&mut shell, "Ashen Marches");
    let (first, second) = (name(&mut shell, 1), name(&mut shell, 2));
    shell.expect_focus("id:library-scope");
    shell.click("id:library-search");
    shell.press("down down");
    shell.wait(pause);
    shell.expect_entry_after(&second, "the reader followed Down");
    shell.expect_focus("id:library-search");
    shell.expect_accessible_focus("Search the Library");
    shell.press("enter");
    shell.expect_entry_after(&second, "Enter opens the row Down reached");
    shell.expect_focus("id:library-search");
    shell.capture("library-keys__01-down-and-enter__1200x800");
    shell.press("up enter");
    shell.expect_entry_after(&first, "Up goes back a row");
    shell.press("alt-left");
    shell.expect_entry_after(&second, "Alt+Left goes Back");
    shell.press("alt-right");
    shell.expect_entry_after(&first, "Alt+Right goes Forward");
    shell.press("alt-left");
    shell.expect_library_entry(&second);
    shell.type_in("id:library-search", "a");
    let next = name(&mut shell, 1);
    shell.press("down enter");
    shell.expect_entry_after(&next, "Down goes on from the best match");
    for keys in ["end space", "enter", "backspace"] {
        shell.press(keys);
        shell.expect_entry_after(&next, "a space asks nothing new");
    }
    shell.type_text("s");
    assert_eq!(shell.library_search(), "as", "the field kept the keyboard");
    let best = name(&mut shell, 0);
    shell.expect_entry_after(&best, "one more letter opens its best match");
    let package = shell.read_app(|app| app.campaigns.modules()[0].path.clone());
    let better = package.join("As.md");
    std::fs::write(&better, crate::library::note_text("As", "rule", None)).unwrap();
    reload(&mut shell);
    assert_eq!(name(&mut shell, 0), "As");
    shell.expect_entry_after(&best, "a better match from outside leaves the reader");
    std::fs::remove_file(&better).unwrap();
    reload(&mut shell);
    shell.press("backspace");
    let at = shell
        .read_app(|app| app.library.selected())
        .expect("an open entry");
    shell.click(&format!("id:library-row-{at}"));
    shell.press("end space");
    let rows = shell.read(|root| root.app.library.found().map_or(0, |found| found.len()));
    assert!(rows > 2, "the search lists rows: {rows}");
    let last = name(&mut shell, rows - 1);
    shell.expect_entry_after(&last, "End reaches the last row");
    shell.press("home space");
    assert_eq!(open_name(&mut shell), Some(name(&mut shell, 0)));
    let link = shell.read(|root| {
        let library = &root.app.library;
        let file = library.entry_row(0, None, &[]).unwrap().file.unwrap();
        let index = root.ctx.get(crate::requests::LINK_INDEX);
        let index = index.expect("the link index");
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
    assert!(!shell.shows_text("Copied"));
    scope(&mut shell, "Everything on this computer");
    presses_while_a_search_runs(&mut shell);

    // An entry that the list opened keeps the keyboard while the groups show from the first.
    for (way, asked, keys, step) in [
        ("Clear", "Goblin Warrior", "enter", 0),
        ("Clear", "Aboleth", "down enter", 1),
        ("All kinds", "Spells", "enter", 0),
        ("All kinds", "Items", "down enter", 1),
    ] {
        if way == "Clear" {
            search(&mut shell, asked);
            shell.expect_library_entry(asked);
            shell.press("escape");
        } else {
            shell.click_through(&[asked, "id:library-section-0-0"]);
        }
        shell.expect_words("Recent");
        let open = shell.read_app(|app| app.library.selected_row());
        let row = open.expect("the list holds the open entry");
        let next = name(&mut shell, row + step);
        shell.click("id:library-search");
        shell.press(keys);
        shell.expect_entry_after(&next, &format!("{way} of {asked}, then {keys}"));
    }
    shell.click("id:library-search");
    shell.press("down enter");
    let before = open_name(&mut shell).expect("the start of the walk");
    shell.press("pagedown");
    shell.wait(pause);
    let middle = open_name(&mut shell).expect("the first pause");
    assert_ne!(middle, before);
    shell.press("pagedown");
    shell.wait(pause);
    let after = open_name(&mut shell).expect("the last pause");
    assert_ne!(after, middle);
    shell.press("enter alt-left");
    shell.expect_entry_after(&before, "Back crosses both pauses");
    shell.press("alt-right");
    shell.expect_entry_after(&after, "Forward returns to the last pause");
    shell.expect_focus("id:library-search");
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
    assert_ne!(top(&mut shell), place);
    shell.press("alt-left");
    assert_eq!(open_name(&mut shell), left, "Back opens the entry left");
    assert_eq!(top(&mut shell), place);
    scope(&mut shell, "Ashen Marches");
    let third = name(&mut shell, 2);
    shell.update_and_notify(|root| {
        let row = root
            .app
            .library
            .entry_row(2, None, &[])
            .expect("a third row");
        root.app.library.press(row.at);
    });
    shell.expect_library_entry(&third);
    shell.click_through(&["Markdown", "Markdown editor"]);
    shell.press("ctrl-end");
    shell.type_text(DRAFT_WORDS);
    shell.click("Timeline");
    shell.press("alt-left");
    assert_eq!(shell.page(), crate::Page::Library);
    shell.expect_library_entry(&third);
    assert!(shell.read(|root| root.app.library.dirty()));
    let draft = shell.library_draft();
    shell.click("id:library-search");
    shell.press("up");
    shell.wait(pause);
    shell.expect_library_entry(&third);
    shell.expect_words("Kept the entry open because it had unsaved changes.");
    assert_eq!(shell.library_draft(), draft);
    shell.capture("library-keys__02-kept-draft__1200x800");
    shell.click("Markdown editor");
    shell.press("ctrl-n");
    let form = |shell: &mut Shell| shell.read_app(|app| app.library.form);
    assert_eq!(form(&mut shell), crate::library::Form::Entry);
    shell.press("escape");
    assert_eq!(form(&mut shell), crate::library::Form::Closed);
    shell.click("Markdown editor");
    shell.press("ctrl-e");
    assert!(!shell.library_source_open(), "Ctrl+E shows Read");
    shell.press("ctrl-e");
    assert!(shell.library_source_open(), "Ctrl+E returns to Markdown");
    assert_eq!(shell.library_draft(), draft);
    shell.press("alt-right");
    assert_eq!(shell.page(), crate::Page::Timeline);
}

fn library_rules() -> impl Iterator<Item = crate::library::Note> {
    use crate::library::{Note, Owner};
    let text = crate::library::note_text("Rule", "rule", None);
    let rule = splat::content::Entry::parse("Rule.md", &text).unwrap();
    (1..=100_000).map(move |n| {
        let mut entry = rule.clone();
        entry.id = uuid::Uuid::from_u128(n);
        entry.name = format!("Rule {n:06}");
        entry.path = format!("{}.md", entry.name);
        Note::from_entry(entry, "", Owner::Builtin)
    })
}

#[test]
fn the_library_reader_reaches_the_last_of_a_hundred_thousand_entries() {
    use crate::gui::kit::key_list::take_visits;
    use crate::library::{Loaded, Section};
    let mut shell = Shell::new("library-many", Seed::Empty);
    library(&mut shell);
    shell.update_and_notify(|root| {
        let library = &mut root.app.library;
        library.loaded = Some(Loaded::new(library_rules().collect()));
        library.choose_section(Section::Rules);
    });
    shell.settle();
    assert_eq!(
        shell.read_app(|app| app.library.found().unwrap().len()),
        100_000
    );
    take_visits();
    shell.press("end");
    shell.wait(std::time::Duration::from_millis(150));
    shell.expect_library_entry("Rule 100000");
    let visits = take_visits();
    assert!((1..200).contains(&visits), "made {visits} rows");

    shell.click("id:library-search");
    let early = shell.type_before_answer("Rule");
    let latest = shell.type_before_answer(" 100000");
    assert_eq!(early(&mut shell), (false, 0), "dropped query");
    assert!(shell.read_app(|app| app.library.searching_bodies()));
    assert_eq!(latest(&mut shell), (true, 1), "one draw with the answer");
    shell.read_app(|app| {
        assert!(!app.library.searching_bodies());
        assert_eq!(app.library.found().unwrap().entries(), 1);
    });

    // Enter waits for these words. Only the frames the app asks for can open the entry.
    shell.press("ctrl-a");
    let answer = shell.type_before_answer("Rule 000001");
    shell.hurry(|shell| {
        shell.press("enter");
        shell.asked_frames();
        assert!(shell.read_app(|app| app.library.searching_bodies()));
        assert_eq!(open_name(shell).as_deref(), Some("Rule 100000"));
        assert!(answer(shell).0);
        shell.asked_frames();
        assert!(!shell.read_app(|app| app.library.searching_bodies()));
        assert_eq!(ring(shell).as_deref(), Some("Rule 000001"));
        assert_eq!(open_name(shell).as_deref(), Some("Rule 000001"));
        assert!(!shell.read_app(|app| app.library.place().unwrap().preview));
    });
    shell.expect_focus("id:library-search");
    shell.capture("library-many__01-enter-after-search__1200x800");

    shell.press("ctrl-a");
    let hidden = shell.type_before_answer("zzqq");
    shell.update_unsettled(|root, _, cx| root.show_page(Page::Sessions, cx));
    assert_eq!(hidden(&mut shell), (true, 0), "the list is off screen");
    shell.show_page(Page::Library);
    assert_eq!(shell.library_search(), "zzqq");
    shell.read_app(|app| {
        assert!(!app.library.searching_bodies());
        assert_eq!(app.library.found().unwrap().entries(), 0);
    });
}

/// A World note appears in a search, but saving its text leaves All in the same order.
#[test]
fn a_world_edit_keeps_the_grouped_library_rows() {
    use crate::content::work::{EntryWork, entry_work_done};
    use crate::library::{Loaded, Note, Owner, Scope, Section};
    use std::sync::Arc;

    let mut shell = Shell::new("library-save", Seed::Campaign);
    let path = "Lore/Journey.md";
    let host = shell.world_entry(path, "lore", "");
    shell.reload_index(Some(host));
    let campaign = shell.campaign();
    let text = read(campaign.path.join(path));
    let journey = Note::read(Owner::Campaign(campaign), path, text);
    library(&mut shell);
    shell.update_and_notify(|root| {
        let app = &mut root.app;
        app.library.loaded = Some(Loaded::new(library_rules().chain([journey]).collect()));
        app.library.choose_scope(Scope::All);
        app.library.choose_section(Section::All);
    });
    let (before, choices) = shell.read_app(|app| {
        let library = &app.library;
        assert_eq!(library.found().unwrap().entries(), 100_000);
        (
            library.loaded.as_ref().unwrap().index().clone(),
            library.filter_choices(),
        )
    });
    shell.show_page(Page::World);
    shell.update_app(|app| app.world_page.press_note(host));
    shell.click("Text");
    shell.press("ctrl-end");
    shell.insert_text("The ferryman is late.");
    shell.press("ctrl-s");
    shell.click("Search the world");
    shell.expect_index();
    let rows = || entry_work_done()[EntryWork::SearchRow as usize];
    let start = rows();
    shell.show_page(Page::Library);
    let read = rows() - start;
    eprintln!("Library rows on returning to All after a World save at 100,000 entries: {read}");
    shell.read_app(|app| {
        let library = &app.library;
        let loaded = library.loaded.as_ref().unwrap();
        assert_ne!(before.revision(), loaded.index().revision());
        assert!(loaded.notes[100_000].text.contains("The ferryman is late."));
        assert_eq!(library.found().unwrap().entries(), 100_000);
        assert!(read < 128, "made {read} rows on returning to All");
        assert!(Arc::ptr_eq(&choices, &library.filter_choices()));
    });
}

/// A private item's rarity changes the Library row and loot, but no campaign choices.
#[test]
fn saving_an_items_rarity_keeps_the_catalogues() {
    use crate::content::work::{Reads, reads_in};
    use crate::library::{OwnerKey, Scope, Section, load_all};
    use crate::lookup::ContentIndex;
    use splat_campaign::roll_table::TABLE_BODIES;
    use splat_content::content::creature_filter::FACT_NOTES;
    use splat_encounters_ui::loot_editor::{self, Mode, Search};
    use std::{fs, sync::Arc, time::Instant};

    let mut loot_work = Vec::new();
    let mut equipment_work = None;
    let measured = [128, 20_000].map(|count| {
        crate::hermetic::closed::repeatable_uuids(1);
        let name = format!("library-rarity-{count}");
        let (home, fixture) = crate::gui::harness::open_fixture(&name, Seed::Campaign);
        let root = home.path().to_owned();
        let app = fixture.app();
        let campaign = app.campaigns.active_campaign().unwrap();
        for n in 0..count {
            let id = uuid::Uuid::from_u128(0xf0320000000000000000000000000000 + n as u128);
            let path = campaign.path.join(format!("Notes/Keeper {n}.md"));
            let text = format!(
                "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: world\nsplat_name: Keeper {n}\n\
                 splat_type: npc\n---\n\n# Keeper {n}\n\nThe ferry stops here.\n"
            );
            fs::write(path, text).unwrap();
        }
        let stone = "Items/Sunstone.md";
        let id = splat::character::stable_id(stone);
        let owner = OwnerKey::Campaign(campaign.id);
        let item = |facts: &str, other: &str, body: &str| {
            let fields = format!(
                "splat_id: {id}\nsplat_kind: item\nsplat_name: Sunstone\n\
                 splat_item: {{category: wondrous_item, {facts}}}\n{other}"
            );
            splat::content::formats::fixture(stone, &fields, body).unwrap()
        };
        let file = campaign.path.join(stone);
        outside::create(&file, item("rarity: rare", "", "Gold.\n")).unwrap();
        // This setup has a problem until the item can hold things.
        let setup = "Items/Cache.md";
        let fields = format!(
            "splat_id: {}\nsplat_kind: container\nsplat_name: Cache\nsplat_item: {{id: {id}}}\n",
            splat::character::stable_id(setup)
        );
        let text = splat::content::formats::fixture(setup, &fields, "").unwrap();
        outside::create(campaign.path.join(setup), text).unwrap();

        let mut shell = Shell::over(app, home, gpui::size(px(1200.), px(800.)));
        for page in [
            Page::Encounters,
            Page::Library,
            Page::Campaign,
            Page::Library,
        ] {
            shell.show_page(page);
        }
        let place = (Scope::Campaign, Section::Items);
        shell.update_and_notify(|root| {
            root.app.library.choose_scope(place.0);
            root.app.library.choose_section(place.1);
        });
        search(&mut shell, "Sunstone");
        let row = |shell: &mut Shell| shell.target_starting("Sunstone · ");
        assert!(row(&mut shell).contains("Rare"));
        let index = |shell: &mut Shell| shell.read_app(|app| app.lookup.index().unwrap());
        let before = index(&mut shell);
        assert_eq!(before.world_pages().len(), count);
        let original = before.loot_sources();
        let rarity = |loot: &splat_campaign::loot::Sources| {
            let item = loot.items.iter().find(|i| i.name == "Sunstone").unwrap();
            item.facts.values(Facet::Rarity).next().unwrap().to_owned()
        };
        assert_eq!(rarity(&original), "Rare");
        let picker =
            |shell: &mut Shell| shell.read(|root| loot_editor::catalogue(&root.ctx).unwrap());
        let open = picker(&mut shell);
        assert!(Arc::ptr_eq(&open.sources, &original));
        let quick = Search::default();
        let all = Search::default();
        let check_loot = |shell: &mut Shell, expected: &str| {
            let start = (TABLE_BODIES.get(), FACT_NOTES.get());
            let loot = picker(shell);
            let work = (TABLE_BODIES.get() - start.0, FACT_NOTES.get() - start.1);
            eprintln!("LOOT {count} {expected} bodies and item facts on request {work:?}");
            assert!(Arc::ptr_eq(&loot.sources, &index(shell).loot_sources()));
            assert_eq!(rarity(&loot.sources), expected);
            assert_eq!(rarity(&open.sources), "Rare");
            let item = loot.item("Sunstone").unwrap();
            assert_eq!(item.link, open.item("Sunstone").unwrap().link);
            let mut filter = Filter::default();
            filter.toggle(Facet::Rarity, "Rare");
            let typed = quick.find(
                &loot,
                Mode::Quick,
                "rarity:rare sunstone",
                &Filter::default(),
            );
            let filtered = all.find(&loot, Mode::Items, "sunstone", &filter);
            for found in [typed, filtered] {
                assert_eq!(
                    found.items.row_of(&loot, &item.link).is_some(),
                    expected == "Rare"
                );
            }
            let found = Search::default().find(&loot, Mode::Quick, "sunstone", &Filter::default());
            let at = found.items.row_of(&loot, &item.link).unwrap();
            assert_eq!(found.items.get(&loot, at), Some(item));
            work
        };
        let choices = |shell: &mut Shell| {
            shell.read_app(|app| {
                let rows = app.campaign_content.package_rows();
                let row = rows
                    .iter()
                    .find(|row| row.name == crate::fixtures::MODULE)
                    .unwrap();
                (row.ticked, row.required)
            })
        };
        let selected = choices(&mut shell);
        let save = |shell: &mut Shell, text: String| {
            shell.update_app(|app| {
                let library = &mut app.library;
                let at = library.loaded.as_ref().unwrap().file(owner, stone).unwrap();
                library.edit(at);
                library.edit_draft(&text);
            });
            let now = Instant::now();
            let saved = reads_in(&root, || {
                shell.update_and_notify(|root| root.app.library.save());
                shell.settle();
            });
            let elapsed = now.elapsed();
            assert_eq!(read(&file), text);
            assert_eq!(shell.library_text(stone), text);
            let visit = reads_in(&root, || shell.show_page(Page::Campaign));
            eprintln!("RARITY {count} save {elapsed:?} {saved:?} Campaign {visit:?}");
            shell.show_page(Page::Library);
            [saved, visit]
        };
        let prose = save(&mut shell, item("rarity: rare", "", "Silver.\n"));
        loot_work.push(check_loot(&mut shell, "Rare"));
        let reads = save(&mut shell, item("rarity: uncommon", "", "Silver.\n"));
        loot_work.push(check_loot(&mut shell, "Uncommon"));
        assert_eq!(choices(&mut shell), selected);
        let loot = index(&mut shell).loot_sources();
        assert_eq!(rarity(&loot), "Uncommon");
        assert_eq!(rarity(&original), "Rare");
        let check = |shell: &mut Shell, setup_problem, expected_rarity: &str| {
            let visible = row(shell);
            assert!(visible.contains(expected_rarity), "{visible}");
            shell.read_app(|app| {
                let modules = app.campaigns.modules();
                let fresh = load_all(modules, Some(&campaign)).unwrap();
                let loaded = app.library.loaded.as_ref().unwrap();
                let expected = Arc::new(ContentIndex::load(modules, Some(&campaign)).unwrap());
                let index = app.lookup.index().unwrap();
                assert_eq!(index.loot_sources(), expected.loot_sources());
                let issues = loaded.issues(Some(&index));
                let expected_issues = fresh.issues(Some(&expected));
                assert_eq!(issues.rows, expected_issues.rows);
                assert_eq!(issues.files, expected_issues.files);
                assert_eq!(issues.unreadable, expected_issues.unreadable);
                assert_eq!(
                    issues.rows.iter().any(|issue| issue
                        .file
                        .as_ref()
                        .is_some_and(|(who, path)| *who == owner && path == setup)
                        && issue.words.contains("item with containment")),
                    setup_problem
                );
                let at = fresh.file(owner, stone).unwrap();
                let line = fresh.row_line(at, (place, None), Some(&expected));
                assert_eq!(visible, format!("Sunstone · {}", line.whole()));
                let at = loaded.file(owner, stone).unwrap();
                for name in ["Rare", "Uncommon"] {
                    let mut filter = Filter::default();
                    filter.toggle(Facet::Rarity, name);
                    let found = loaded.index().find(place, "Sunstone", &filter);
                    assert_eq!(found.row_of(at).is_some(), name == expected_rarity);
                }
            })
        };
        check(&mut shell, true, "Uncommon");
        if count == 128 {
            let pack = item("rarity: uncommon, containment: {}", "", "Silver.\n");
            let [changed, _] = save(&mut shell, pack.clone());
            assert!(changed.catalogues > 0);
            check(&mut shell, false, "Uncommon");
            let invalid = pack.replace("| Rarity | Uncommon |", "| Rarity | Uncomon |");
            assert_ne!(invalid, pack);
            let [changed, visit] = save(&mut shell, invalid);
            assert!(changed.catalogues > 0 && visit.notes >= count);
            assert!(row(&mut shell).contains("value not read"));
            save(&mut shell, pack);
            check(&mut shell, false, "Uncommon");
            let required = crate::fixtures::module_entry_id("ash_wraith");
            let link = format!("splat_requires: [{required}]\n");
            let [changed, visit] = save(
                &mut shell,
                item("rarity: uncommon, containment: {}", &link, "Silver.\n"),
            );
            assert!(changed.catalogues > 0 && visit.notes >= count);
            let needed = (selected.0 + 1, selected.1 + 1);
            assert_eq!(choices(&mut shell), needed);
            check_loot(&mut shell, "Uncommon");
            let same = save(
                &mut shell,
                item("rarity: rare, containment: {}", &link, "Silver.\n"),
            );
            assert_eq!(choices(&mut shell), needed);
            loot_work.push(check_loot(&mut shell, "Rare"));
            assert_eq!(rarity(&index(&mut shell).loot_sources()), "Rare");
            check(&mut shell, false, "Rare");
            assert_eq!(
                same,
                [Reads::default(); 2],
                "only the rarity changed on an item with a required package entry"
            );

            // Equipment without a rarity can also have an ordinary text edit.
            let armor = |body: &str| {
                let fields = format!(
                    "splat_id: {id}\nsplat_kind: item\nsplat_name: Sunstone\n\
                     splat_item: {{category: armor, armor: {{base_ac: '14'}}}}\n"
                );
                splat::content::formats::fixture(stone, &fields, body).unwrap()
            };
            let [changed, _] = save(&mut shell, armor("Gold.\n"));
            assert!(changed.catalogues > 0);
            let old = picker(&mut shell);
            assert_eq!(
                old.item("Sunstone")
                    .unwrap()
                    .facts
                    .values(Facet::Rarity)
                    .next(),
                None
            );
            let reads = save(&mut shell, armor("Silver.\n"));
            let before = TABLE_BODIES.get();
            let new = picker(&mut shell);
            let bodies = TABLE_BODIES.get() - before;
            equipment_work = Some((reads, bodies));
            let expected = shell.read_app(|app| {
                ContentIndex::load(app.campaigns.modules(), Some(&campaign))
                    .unwrap()
                    .loot_sources()
            });
            assert_eq!(new.sources, expected);
        }
        [prose, reads]
    });
    assert_eq!(
        measured,
        [[[Reads::default(); 2]; 2]; 2],
        "prose and rarity saves, each followed by Campaign"
    );
    assert_eq!(loot_work.len(), 5);
    assert!(
        loot_work
            .iter()
            .all(|&(bodies, facts)| bodies == 0 && facts <= 1),
        "one Library item must not rebuild loot: {loot_work:?}"
    );
    assert_eq!(
        equipment_work,
        Some(([Reads::default(); 2], 0)),
        "armor prose"
    );
}

/// The items of the open menu with `one` in it, in their order. The items of a menu have one width.
fn menu_items(shell: &mut Shell, one: &str) -> Vec<String> {
    let one = shell.expect_bounds(Query::menu(one), "the open menu");
    let mut items = Vec::new();
    crate::gui::kit::probe::for_each_target(|name, at| {
        let item = at.left() == one.left() && at.size.width == one.size.width;
        if item && !name.starts_with("id:") {
            items.push((f32::from(at.top()), name.to_owned()));
        }
    });
    items.sort_by(|(a, _), (b, _)| a.total_cmp(b));
    // An item with another accessible name has its label last.
    items.dedup_by(|(top, name), kept| {
        let same = *top == kept.0;
        if same {
            std::mem::swap(name, &mut kept.1);
        }
        same
    });
    items.into_iter().map(|(_, name)| name).collect()
}

/// The `acts` that the reader has, in their order: its tools, then its menu.
fn reader_acts(shell: &mut Shell, acts: &[&str]) -> Vec<String> {
    let tools = acts
        .iter()
        .filter_map(|act| Some((shell.bounds(act)?.left(), *act)));
    let mut tools: Vec<_> = tools.collect();
    tools.sort_by(|(a, _), (b, _)| a.partial_cmp(b).unwrap());
    let mut all: Vec<_> = tools.iter().map(|(_, act)| (*act).to_owned()).collect();
    if let Some(rest) = acts.iter().find(|act| !all.iter().any(|tool| tool == *act)) {
        shell.click("id:library-more");
        all.extend(menu_items(shell, rest));
        shell.press("escape");
    }
    all
}

const SAVE_FIRST: &str = "Save or discard the changes to this entry first.";

/// The acts of an entry in their order, with a mark on each one that waits. A name or a path finds it.
fn acts_of(shell: &mut Shell, name: &str) -> String {
    let mark = |why: &str| match why {
        SAVE_FIRST => "save",
        "Another file has this entry’s id. Make one of them a separate entry first." => {
            "two files"
        }
        "Copy it to this campaign first. An NPC note links to a creature the campaign owns." => {
            "copy"
        }
        "Open a campaign first. An NPC note belongs to a campaign." => "campaign",
        "Add a campaign or a package to copy entries into." => "nowhere",
        "Already in the roster." => "there",
        "More than one file has this entry." => "one of two",
        _ => panic!("{name}: {why}"),
    };
    shell.read(|root| {
        let notes = &root.app.library.loaded.as_ref().expect("the notes").notes;
        let named = |note: &crate::library::Note| note.name() == name || note.path == name;
        let at = notes.iter().position(named).expect(name);
        let offers = super::acts::offers(root, at).into_iter();
        let acts = offers.map(|offer| match &offer.blocked {
            Some(why) => format!("{} ({})", offer.label, mark(why)),
            None => offer.label.to_string(),
        });
        acts.collect::<Vec<_>>().join(" · ")
    })
}

#[test]
fn the_acts_of_an_entry_follow_its_owner_and_its_state() {
    const BUILT_IN: &str = "Aboleth";
    const NOT_CHOSEN: &str = "Ash Wraith";
    const OWN: &str = "Captain Varra";
    const ENCOUNTER: &str = crate::fixtures::RUN;
    #[track_caller]
    fn expect(shell: &mut Shell, state: &str, acts: [&str; 4]) {
        for (name, acts) in [BUILT_IN, NOT_CHOSEN, OWN, ENCOUNTER].into_iter().zip(acts) {
            assert_eq!(acts_of(shell, name), acts, "{state}: {name}");
        }
    }
    let mut shell = Shell::sized("library-act-states", Seed::Campaign, 960., 640.);
    library(&mut shell);
    let built_in =
        "Start fight · Add to encounter… · Pin… · Copy to… · Make NPC note (copy) · Open in Lookup";
    let not_chosen = "Edit · Pin… · Copy to… · Make NPC note (copy) · \
                      Choose for this campaign · Open in Lookup · Delete entry";
    let encounter = "Pin… · Open in Encounters · Copy to… · Open in Lookup · Delete entry";
    expect(
        &mut shell,
        "saved",
        [
            built_in,
            not_chosen,
            "Edit · Start fight · Add to encounter… · Pin… · Copy to… · Make NPC note · Open in Lookup · \
             Rename… · Delete entry",
            encounter,
        ],
    );

    let from_menu = |shell: &mut Shell, name: &str, act: &str| {
        search(shell, name);
        let row = shell.target_starting(&format!("{name} · "));
        shell.right_click(&row);
        shell.click(Query::menu(act));
    };
    from_menu(&mut shell, OWN, "Edit");
    let draft = format!("{}\nThe ford is closed.", shell.library_draft());
    shell.update_and_notify(|root| root.app.library.edit_draft(&draft));
    expect(
        &mut shell,
        "a draft of the campaign creature",
        [
            built_in,
            not_chosen,
            "Edit · Start fight (save) · Add to encounter… (save) · Pin… · Copy to… (save) · Make NPC note (save) · \
             Open in Lookup · Rename… (save) · Delete entry (save)",
            encounter,
        ],
    );
    assert_eq!(
        acts_of(&mut shell, "Brannoch Vale"),
        "Edit · Pin… · Copy to… · Make NPC note · Open in Lookup · Rename… · Delete entry",
        "a campaign creature beside the draft"
    );
    shell.click("Discard");

    shell.show_page(Page::Encounters);
    shell.type_in("New encounter", "Deep Ford");
    library(&mut shell);
    expect(
        &mut shell,
        "an open encounter",
        [
            &format!("Add to Deep Ford · {built_in}"),
            not_chosen,
            "Edit · Add to Deep Ford · Start fight · Add to encounter… · Pin… · Copy to… · Make NPC note · \
             Open in Lookup · Rename… · Delete entry",
            encounter,
        ],
    );
    // A member of the party is in the roster one time, on the side of the party.
    const MEMBER: &str = "Brannoch Vale";
    let member = |add: &str| {
        format!(
            "Edit · {add} · Pin… · Copy to… · Make NPC note · Open in Lookup · \
             Rename… · Delete entry"
        )
    };
    let there = member("Add to Deep Ford (there)");
    assert_eq!(acts_of(&mut shell, MEMBER), there);
    shell.show_page(Page::Encounters);
    shell.click_through(&["id:participant-party", "Remove Brannoch Vale from roster"]);
    library(&mut shell);
    assert_eq!(acts_of(&mut shell, MEMBER), member("Add to Deep Ford"));
    from_menu(&mut shell, MEMBER, "Add to Deep Ford");
    let last = shell.read_app(|app| {
        let draft = app.encounters.open.draft.as_ref().expect("Deep Ford");
        draft.rows.last().map(|row| row.side.clone())
    });
    assert_eq!(last.as_deref(), Some("party"));
    assert_eq!(acts_of(&mut shell, MEMBER), there);
    search(&mut shell, OWN);

    let row = shell.target_starting("Captain Varra · ");
    shell.right_click(&row);
    for act in [
        "Edit",
        "Copy link",
        "Edit in Obsidian",
        "Show file",
        "Rename…",
        "Delete entry",
    ] {
        shell.expect_unclipped(Query::menu(act));
    }
    shell.capture("library-acts__02-row-menu__960x640");
    shell.press("escape");

    let campaign = shell.campaign().path;
    let copy = campaign.join("Varra again.md");
    std::fs::copy(campaign.join("Notes/Captain Varra.md"), &copy).unwrap();
    std::fs::write(campaign.join("Unreadable.md"), [0xff, 0xfe, 0]).unwrap();
    std::fs::write(campaign.join("Torn.md"), "---\nsplat_id: [\n---\n").unwrap();
    reload(&mut shell);
    expect(
        &mut shell,
        "two files with the id of the campaign creature",
        [
            &format!("Add to Deep Ford · {built_in}"),
            not_chosen,
            "Edit · Pin… (two files) · Copy to… · Make NPC note (two files) · \
             Open in Lookup (two files) · Rename… (two files) · Delete entry",
            encounter,
        ],
    );
    assert_eq!(acts_of(&mut shell, "Unreadable.md"), "");
    assert_eq!(acts_of(&mut shell, "Torn.md"), "Edit");
    std::fs::remove_file(copy).unwrap();

    // A copy by hand of a creature of a package, with other HP. The two files have one id.
    let packaged = package_folder(&mut shell).join("Creatures/Cinder Wolf.md");
    let wolf = read(&packaged);
    let by_hand = campaign.join("By hand/Cinder Wolf.md");
    std::fs::create_dir(by_hand.parent().unwrap()).unwrap();
    let other = wolf.replace("22 (4d8 + 4)", "90 (12d8 + 36)");
    assert_ne!(other, wolf);
    std::fs::write(&by_hand, other).unwrap();
    reload(&mut shell);
    for (path, acts) in [
        (
            "Creatures/Cinder Wolf.md",
            "Edit · Pin… (two files) · Copy to… · Make NPC note (copy) · \
             Open in Lookup (two files) · Delete entry",
        ),
        (
            "By hand/Cinder Wolf.md",
            "Edit · Pin… (two files) · Copy to… · Make NPC note (two files) · \
             Open in Lookup (two files) · Rename… (two files) · Delete entry",
        ),
    ] {
        assert_eq!(acts_of(&mut shell, path), acts, "{path}");
    }
    let drags = |shell: &mut Shell, name: &str| {
        search(shell, name);
        scope(shell, "Made for this campaign");
        open_row(shell, &format!("{name} · "));
        shell.drag_starts("Pin…")
    };
    shell.resize(1920., 1080.);
    assert!(!drags(&mut shell, "Cinder Wolf"));

    // The file of the package comes while a draft holds the list. Only Lookup has read it.
    let id = splat::content::Entry::parse("Wolf.md", &wolf).unwrap().id;
    std::fs::remove_file(&packaged).unwrap();
    reload(&mut shell);
    assert!(!drags(&mut shell, "Cinder Wolf"), "Lookup has the old file");
    shell.reload_index(Some(id));
    assert!(drags(&mut shell, "Cinder Wolf"));
    shell.click("Markdown");
    let draft = format!("{}\nIt guards the ford.", shell.library_draft());
    shell.update_and_notify(|root| root.app.library.edit_draft(&draft));
    shell.synced_change_of(packaged.to_str().unwrap(), wolf.as_bytes(), |root| {
        let index = root.app.lookup.index().expect("the index");
        let file = index.position(id).and_then(|at| index.entry_file(at));
        file.is_some_and(|file| file.folder != crate::lookup::Folder::Campaign)
    });
    assert_eq!(
        acts_of(&mut shell, "By hand/Cinder Wolf.md"),
        "Edit · Pin… (two files) · Copy to… (save) · Make NPC note (two files) · \
         Open in Lookup (two files) · Rename… (two files) · Delete entry (save)"
    );
    assert!(!shell.drag_starts("Pin…"));

    // Lookup has the two files of a member of the party, and the file of the row is the last one.
    let own = "Characters/D&D Beyond/Brannoch Vale.md";
    let text = read(campaign.join(own));
    let id = splat::content::Entry::parse("Vale.md", &text).unwrap().id;
    let text = text.replace("splat_name: Brannoch Vale", "splat_name: A copy");
    shell.synced_change_of("A copy.md", text.as_bytes(), |root| {
        let index = root.app.lookup.index().expect("the index");
        let files = index.files_with_id(id).iter();
        let files = files.map(|at| index.items[*at].entry.path.as_str());
        files.eq(["A copy.md", own])
    });
    assert_eq!(
        acts_of(&mut shell, MEMBER),
        "Edit · Pin… (two files) · Copy to… · Make NPC note (two files) · \
         Open in Lookup (two files) · Rename… (two files) · Delete entry"
    );
    shell.click("Discard");
    std::fs::remove_file(campaign.join("A copy.md")).unwrap();
    std::fs::remove_file(by_hand).unwrap();
    reload(&mut shell);
    shell.reload_index(Some(id));
    assert!(drags(&mut shell, MEMBER));
    shell.resize(960., 640.);

    // An act of a row takes the creature of the row, not the open one.
    search(&mut shell, "Vale");
    open_row(&mut shell, "Brannoch Vale · ");
    shell.click("id:library-search-clear");
    let row = shell.target_starting("Captain Varra · ");
    shell.right_click(&row);
    shell.click(Query::menu("Start fight"));
    assert_eq!(shell.page(), Page::Run);
    let enemies = shell.read_run(|run| {
        let enemies = run.rows().iter().filter(|one| one.side != "party");
        let names = enemies.map(|one| one.definition.name.clone());
        names.collect::<Vec<_>>()
    });
    assert_eq!(enemies, [OWN]);
    library(&mut shell);
    expect(
        &mut shell,
        "a fight",
        [
            "Add to fight · Add to encounter… · Pin… · Copy to… · Make NPC note (copy) · Open in Lookup",
            not_chosen,
            "Edit · Add to fight · Add to encounter… · Pin… · Copy to… · Make NPC note · Open in Lookup · \
             Rename… · Delete entry",
            encounter,
        ],
    );
    // No link can name a file that Splat cannot read. Ctrl+C says so, as the menu does.
    shell.update_and_notify(|root| {
        root.app
            .library
            .choose_section(crate::library::Section::Unreadable)
    });
    open_row(&mut shell, "Torn.md · ");
    shell.press("ctrl-c");
    shell.expect_words("This entry has no unique link.");

    let mut empty = Shell::new("library-acts-empty", Seed::Empty);
    library(&mut empty);
    let acts = "Open in Lookup · Copy to… (nowhere) · Make NPC note (campaign)";
    assert_eq!(acts_of(&mut empty, BUILT_IN), acts);
}

#[test]
fn a_row_and_the_reader_have_one_list_of_acts() {
    const LONG: &str = "The long crossing at the ford of the Ashen Marches";
    let mut shell = Shell::new("library-acts", Seed::Campaign);
    library(&mut shell);
    let cases: [(&str, &[&str]); 2] = [
        (
            "Aboleth",
            &[
                "Start fight",
                "Add to encounter…",
                "Copy to…",
                "Make NPC note",
                "Pin to DM screen…",
                "Open in Lookup",
            ],
        ),
        (
            "Captain Varra",
            &[
                "Edit",
                "Start fight",
                "Add to encounter…",
                "Copy to…",
                "Make NPC note",
                "Pin to DM screen…",
                "Open in Lookup",
                "Rename…",
                "Delete entry",
            ],
        ),
    ];
    for (name, acts) in cases {
        search(&mut shell, name);
        let row = crate::gui::kit::probe::unique_name(|row| row.starts_with(&format!("{name} · ")));
        let row = row.expect("the row");
        shell.click(&row);
        for by_key in [false, true] {
            match by_key {
                false => shell.right_click(&row),
                true => shell.press("shift-f10"),
            }
            let mut items = menu_items(&mut shell, "Copy link");
            let at = items.iter().position(|item| item == "Copy link").unwrap();
            if name == "Aboleth" {
                items.remove(at);
            } else {
                assert!(at + 3 <= items.len(), "{items:?}");
                assert_eq!(
                    &items[at..at + 3],
                    ["Copy link", "Edit in Obsidian", "Show file"]
                );
                items.drain(at..at + 3);
            }
            assert_eq!(items, acts, "{name}");
            shell.press("escape");
        }
        // The reader has the short words, and its `Pin…` stands with the tools that always show.
        let at = |act| acts.iter().position(|it| *it == act).expect(act);
        let (pin, copy) = (at("Pin to DM screen…"), at("Copy to…"));
        let mut acts = acts.to_vec();
        acts.remove(pin);
        acts.insert(copy, "Pin…");
        assert_eq!(reader_acts(&mut shell, &acts), acts, "{name}");
    }
    // An encounter opens on its page, so its row has no editor.
    search(&mut shell, crate::fixtures::RUN);
    let row = shell.target_starting(&format!("{} · ", crate::fixtures::RUN));
    shell.right_click(&row);
    let acts = [
        "Open in Encounters",
        "Copy to…",
        "Pin to DM screen…",
        "Open in Lookup",
        "Copy link",
        "Edit in Obsidian",
        "Show file",
        "Delete entry",
    ];
    assert_eq!(menu_items(&mut shell, "Copy link"), acts);
    shell.press("escape");

    // An act on a row that is not open.
    scope(&mut shell, "Made for this campaign");
    shell.click("id:library-search-clear");
    let row = |shell: &mut Shell, name: &str| shell.target_starting(&format!("{name} · "));
    open_row(&mut shell, "Brannoch Vale · ");
    let varra = row(&mut shell, "Captain Varra");
    shell.right_click(&varra);
    shell.capture("library-acts__01-row-menu__1200x800");
    shell.click(Query::menu("Copy to…"));
    let source = shell.read_app(|app| {
        app.copy_dialog
            .as_ref()
            .map(|d| d.source.entry.name.clone())
    });
    assert_eq!(source.as_deref(), Some("Captain Varra"));
    shell.press("escape");
    shell.expect_library_entry("Brannoch Vale");
    shell.right_click(&varra);
    shell.click(Query::menu("Edit"));
    shell.expect_library_entry("Captain Varra");
    assert!(shell.library_source_open());
    let draft = format!("{}\nThe ford is closed.", shell.library_draft());
    shell.update_and_notify(|root| root.app.library.edit_draft(&draft));
    // An act on another entry works beside the draft.
    let brannoch = row(&mut shell, "Brannoch Vale");
    shell.right_click(&brannoch);
    shell.click(Query::menu("Copy to…"));
    assert!(shell.read_app(|app| app.copy_dialog.is_some()));
    shell.press("escape");
    shell.expect_library_entry("Captain Varra");
    shell.right_click(&brannoch);
    shell.click(Query::menu("Edit"));
    shell.expect_library_entry("Brannoch Vale");
    shell.capture("library-acts__03-draft-waits__1200x800");
    let marks = crate::gui::kit::probe::find_all("Unsaved");
    assert_eq!(marks.len(), 1, "the row of the draft that waits");
    let varra = row(&mut shell, "Captain Varra");
    shell.click(&varra);
    assert_eq!(shell.library_draft(), draft);
    // The reader and the row say why an act waits.
    shell.screen_reader();
    let varra = row(&mut shell, "Captain Varra");
    for (act, name, why) in [
        (
            "Start fight",
            "Start a fight with Captain Varra",
            SAVE_FIRST,
        ),
        ("Copy to…", "Copy to…", SAVE_FIRST),
        ("Make NPC note", "Make NPC note", SAVE_FIRST),
    ] {
        if shell.has_target(act) {
            assert_eq!(shell.accessible("Button", name)["description"], why);
        } else {
            shell.click("id:library-more");
            shell.accessible("MenuItem", &format!("{name}. {why}"));
            shell.press("escape");
        }
        shell.right_click(&varra);
        shell.accessible("MenuItem", &format!("{act}. {why}"));
        shell.press("escape");
    }
    shell.click("Discard");

    // Each way to delete opens the next row, with the keyboard in the list.
    let names = |shell: &mut Shell| {
        shell.read_app(|app| {
            let found = app.library.found().expect("the rows");
            let notes = &app.library.loaded.as_ref().expect("the notes").notes;
            let names = found
                .notes()
                .into_iter()
                .map(|at| notes[at].name().to_owned());
            names.collect::<Vec<_>>()
        })
    };
    let has_keyboard = |shell: &mut Shell, name: &str| {
        shell.expect_library_entry(name);
        let rows = shell.read_root_window(|root, window, _| {
            let (keys, library) = (&root.pages.library.keys, &root.app.library);
            let count = library.found().map_or(0, |found| found.len());
            keys.focused(window)
                .then(|| (keys.active(count), library.selected_row()))
        });
        let (active, open) = rows.expect("the list has the keyboard");
        assert!(open.is_some());
        assert_eq!(active, open);
    };
    let undo_entry = |shell: &mut Shell, name: &str| {
        let path = shell.read_app(|app| {
            let loaded = app.library.loaded.as_ref().unwrap();
            loaded
                .notes
                .iter()
                .find(|note| note.name() == name && note.owner.source() == "Campaign")
                .unwrap()
                .path
                .clone()
        });
        format!("Undo delete {name} · Campaign/{path}")
    };
    let undo_vale = undo_entry(&mut shell, "Brannoch Vale");
    let listed = names(&mut shell);
    for from_row in [true, false] {
        let names = names(&mut shell);
        let at = names.iter().position(|name| name == "Brannoch Vale");
        let next = names[at.expect("Brannoch Vale") + 1].clone();
        match from_row {
            true => {
                shell.right_click(&brannoch);
                expect_delete_color(&mut shell);
                shell.click(Query::menu("Delete entry"));
            }
            false => reader_action(&mut shell, "Delete entry"),
        }
        loaded(&mut shell);
        has_keyboard(&mut shell, &next);
        shell.press("down up");
        shell.expect_unclipped("Keyboard row");
        shell.press("space");
        has_keyboard(&mut shell, &next);
        shell.press("enter");
        shell.expect_library_entry(&next);
        shell.expect_focus("Read");
        assert!(names_starting("Brannoch Vale · ").is_empty());
        if from_row {
            shell.press("alt-left");
            shell.expect_library_entry("Captain Varra");
        }
        shell.click(&undo_vale);
        loaded(&mut shell);
        shell.expect_library_entry("Brannoch Vale");
    }

    // The last row gives the keyboard to the row before it, and the only row to the search.
    let all = names(&mut shell);
    assert_eq!(all, listed, "Undo leaves the list at all kinds");
    let [.., before, last] = &all[..] else {
        panic!("two rows: {all:?}")
    };
    shell.tab_to_active_row("id:library-search");
    shell.press("end space");
    has_keyboard(&mut shell, last);
    let undo_last = undo_entry(&mut shell, last);
    reader_action(&mut shell, "Delete entry");
    loaded(&mut shell);
    has_keyboard(&mut shell, before);
    shell.click(&undo_last);
    loaded(&mut shell);
    search(&mut shell, "Brannoch Vale");
    assert_eq!(names(&mut shell), ["Brannoch Vale"]);
    let only = row(&mut shell, "Brannoch Vale");
    shell.right_click(&only);
    shell.click(Query::menu("Delete entry"));
    loaded(&mut shell);
    assert_eq!(names(&mut shell).len(), 0);
    shell.type_text("x");
    assert_eq!(shell.library_search(), "Brannoch Valex");
    shell.click(&undo_vale);
    loaded(&mut shell);

    // A menu that is open while the file changes acts on no other entry.
    let (target, path) = shell.read(|root| {
        let notes = &root.app.library.loaded.as_ref().expect("the notes").notes;
        let note = notes.iter().find(|note| note.name() == "Brannoch Vale");
        let note = note.expect("Brannoch Vale");
        (super::acts::target(note), note.path.clone())
    });
    let file = shell.campaign().path.join(path);
    let text = read(&file);
    let id = splat::content::Entry::parse("Vale.md", &text).unwrap().id;
    let other = crate::hermetic::new_uuid().to_string();
    let other = text.replace(&id.to_string(), &other);
    shell.click("id:library-more");
    let delete = shell.expect_unclipped("Delete entry").center();
    shell.synced_change_of(file.to_str().unwrap(), other.as_bytes(), |root| {
        let notes = &root.app.library.loaded.as_ref().expect("the notes").notes;
        notes.iter().any(|note| *note.text == *other)
    });
    shell.expect_library_entry("Brannoch Vale");
    shell.click_at(delete);
    assert_eq!(read(&file), other);
    shell.update(|root, window, cx| {
        super::acts::run(root, &target, super::acts::Act::Delete, window, cx);
    });
    shell.expect_contains("This entry changed. Open its menu again.");
    assert!(file.exists());

    // Without a Trash, the question belongs to this version of the file.
    use splat_campaign::file_batch::trash::{TestTrash, set_test_trash};
    set_test_trash(TestTrash::default());
    reader_action(&mut shell, "Delete entry");
    assert!(
        file.exists(),
        "Delete must wait for confirmation on a disk without Trash"
    );
    shell.expect_focus("Keep the file");
    shell.press("enter");
    assert_eq!(read(&file), other);
    reader_action(&mut shell, "Delete entry");
    let changed = format!("{other}\nThe innkeeper has a key.\n");
    shell.synced_change_of(file.to_str().unwrap(), changed.as_bytes(), |root| {
        root.app
            .library
            .open_note()
            .is_some_and(|note| *note.text == *changed)
    });
    shell.click("Delete for good");
    assert_eq!(read(&file), changed, "the new words were never approved");
    reader_action(&mut shell, "Delete entry");
    set_mode(&file, 0o444);
    shell.click("Delete for good");
    assert!(file.exists() && shown(&mut shell, "This file is read only."));
    set_mode(&file, 0o644);
    reader_action(&mut shell, "Delete entry");
    shell.click("Delete for good");
    assert!(!file.exists());
    shell.click(&undo_vale);
    assert_eq!(read(&file), changed);
    set_test_trash(TestTrash {
        data: Some(shell.home().join(".data")),
        top: None,
    });

    // A long tool goes into the menu of the reader with all the tools after it.
    shell.show_page(Page::Encounters);
    shell.type_in("New encounter", "Ford");
    library(&mut shell);
    search(&mut shell, "Captain Varra");
    let varra = row(&mut shell, "Captain Varra");
    shell.click(&varra);
    shell.click_through(&["Increase How many to fight"; 2]);
    shell.update_and_notify(|root| root.app.encounters.rename(LONG));
    let acts = [
        "Edit",
        &format!("Add to {LONG} · 3 creatures"),
        "Start fight · 3 creatures",
        "Add to encounter… · 3 creatures",
        "Pin…",
        "Copy to…",
        "Make NPC note",
        "Open in Lookup",
        "Rename…",
        "Delete entry",
    ];
    assert_eq!(reader_acts(&mut shell, &acts), acts);
    shell.expect_unclipped("How many to fight");
    shell.right_click(&varra);
    for action in &acts[1..4] {
        shell.expect_unclipped(Query::menu(action));
    }
    shell.press("escape");

    // The Library offers the same reason as the start of a fight from a note.
    shell.click_through(&[
        "Campaign",
        "Rules and runs",
        "Roll NPC initiative",
        "Individually",
        "Save run settings",
    ]);
    let rule = shell.campaign().path.join("Rules/Encounter Initiative.md");
    let right = read(&rule);
    let wrong = right.replace("grouping: individual", "grouping: later");
    assert_ne!(wrong, right);
    outside::write(&rule, &wrong).unwrap();
    shell.focus_window_again();
    shell.resize(960., 640.);
    library(&mut shell);
    search(&mut shell, "Captain Varra");
    let varra = row(&mut shell, "Captain Varra");
    shell.right_click(&varra);
    shell.expect_contains("Rules/Encounter Initiative.md");
    shell.expect_contains("later");
    shell.capture("library-acts__04-initiative-rule__960x640");
}

#[test]
fn all_kinds_come_in_groups() {
    use crate::library::MADE_HERE;
    let mut shell = Shell::new("library-groups", Seed::Campaign);
    library(&mut shell);
    // The headings with the names of their rows.
    let groups = |shell: &mut Shell| {
        shell.read_app(|app| {
            let found = app.library.found().expect("the rows");
            let mut groups: Vec<(&str, Vec<String>)> = Vec::new();
            for row in 0..found.len() {
                match found.heading(row) {
                    Some(words) => groups.push((words, Vec::new())),
                    None => {
                        let entry = app.library.entry_row(row, None, &[]).expect("the entry");
                        groups
                            .last_mut()
                            .expect("a heading first")
                            .1
                            .push(entry.name);
                    }
                }
            }
            groups
        })
    };
    let headings = |shell: &mut Shell| {
        shell.read_app(|app| {
            let found = app.library.found().expect("the rows");
            let rows = 0..found.len();
            rows.filter_map(|row| found.heading(row))
                .collect::<Vec<_>>()
        })
    };
    let first = groups(&mut shell);
    assert_eq!(first[0].0, MADE_HERE);
    assert_eq!(first[1].0, "Creatures");
    let own = &first[0].1;
    assert!(
        own.contains(&"Captain Varra".to_owned())
            && !own.contains(&crate::fixtures::RUN.to_owned())
    );
    // A row leaves out what its heading says.
    let line = |shell: &mut Shell, name: &str| {
        let name = format!("{name} · ");
        let words = shell.target_starting(&name);
        words[name.len()..].to_owned()
    };
    let varra = "Creature · AC 16 · Max HP 52 · Humanoid · Medium";
    assert_eq!(line(&mut shell, "Captain Varra"), varra);

    // The arrow keys pass a heading.
    shell.click("id:library-search");
    shell.press("down home enter");
    shell.expect_library_entry(&own[0]);
    shell.press(&vec!["down"; own.len()].join(" "));
    shell.press("enter");
    let creature = first[1].1[0].clone();
    shell.expect_library_entry(&creature);
    assert!(line(&mut shell, &creature).starts_with("CR 10 · "));
    assert_eq!(
        groups(&mut shell),
        first,
        "the rows stay while the DM opens them"
    );

    // The next time the DM asks for the list, it starts with what they opened.
    shell.click_through(&["Items", "id:library-section-0-0"]);
    let recent = vec![creature.clone(), own[0].clone()];
    assert_eq!(groups(&mut shell)[0], ("Recent", recent.clone()));
    shell.capture("library-groups__recent__1200x800");
    open_row(&mut shell, &format!("{} · ", own[1]));
    reload(&mut shell);
    assert_eq!(groups(&mut shell)[0].1, recent);
    // A match that opened by itself counts when the DM reads it.
    let mut recent = [own[1..2].to_vec(), recent].concat();
    for reads in [false, true] {
        search(&mut shell, "Goblin Warrior");
        shell.expect_library_entry("Goblin Warrior");
        assert_eq!(headings(&mut shell), [""; 0]);
        if reads {
            let words = shell.expect_text("Speed".into()).center();
            shell.click_at(words);
            recent.insert(0, "Goblin Warrior".to_owned());
        }
        shell.click("id:library-search-clear");
        assert_eq!(groups(&mut shell)[0].1, recent, "read: {reads}");
    }
    let mut steps = 0;
    while groups(&mut shell) != first {
        steps += 1;
        assert!(steps < 12, "Back returns to the groups as they were");
        shell.press("alt-left");
    }
    shell.expect_library_entry(&creature);
    for _ in 0..steps {
        shell.press("alt-right");
    }
    assert_eq!(groups(&mut shell)[0].1, recent);
    scope(&mut shell, "Ashen Marches");
    let package = groups(&mut shell);
    assert!(!package[0].1.is_empty());
    let other = |(words, _): &(&str, _)| ["Recent", MADE_HERE].contains(words);
    assert!(!package.iter().any(other), "{package:?}");

    // The last row of a group takes its heading along. The entry that opens then is not recent.
    scope(&mut shell, MADE_HERE);
    let before = groups(&mut shell);
    let alone = before.iter().position(|(_, rows)| rows.len() == 1);
    let alone = alone.expect("a kind with one entry");
    let (heading, name) = (before[alone].0, before[alone].1[0].clone());
    let left = shell.update_app(move |app| {
        let library = &mut app.library;
        let rows = 0..library.found().expect("the rows").len();
        let row = rows.clone().find_map(|row| {
            let entry = library.entry_row(row, None, &[])?;
            (entry.name == name).then_some(entry.at)
        });
        library.delete(row.expect("the row")).expect("the delete");
        let found = library.found().expect("the rows");
        let headings = rows.filter_map(|row| found.heading(row));
        headings.collect::<Vec<_>>()
    });
    assert_eq!(left.len(), before.len() - 1);
    assert!(!left.contains(&heading), "{left:?}");
    loaded(&mut shell);
    assert_eq!(headings(&mut shell), left);
    shell.click_through(&["Items", "id:library-section-0-0"]);
    assert_eq!(groups(&mut shell)[0], before[0]);
    scope(&mut shell, "This campaign can use");
    shell.click_through(&["id:active-campaign", "Hollow Keep"]);
    library(&mut shell);
    assert_eq!(
        headings(&mut shell)[0],
        "Creatures",
        "another campaign starts with no Recent"
    );
}

#[test]
fn a_new_entry_starts_from_its_section() {
    let mut shell = Shell::new("library-new", Seed::Campaign);
    library(&mut shell);
    let form = |shell: &mut Shell| {
        shell.read_app(|app| {
            (
                app.library.new_entry.kind.clone(),
                app.library.new_entry.folder.clone(),
            )
        })
    };
    shell.click_through(&["Spells", "id:library-new"]);
    assert_eq!(form(&mut shell), ("spell".to_owned(), "Spells".to_owned()));
    shell.press("escape");
    shell.click_through(&["Character options", "id:library-new"]);
    assert_eq!(form(&mut shell), ("feat".to_owned(), "Feats".to_owned()));
    shell.type_text("Lamp bearer");
    shell.click("Kind of entry");
    shell.capture("library-new__00-kinds__1200x800");
    shell.press("escape");
    // The closed menu has the keyboard: letters choose there too.
    for (letters, kind) in [("spel", "spell"), ("f", "feat")] {
        for letter in letters.chars() {
            shell.press(&letter.to_string());
        }
        assert_eq!(form(&mut shell).0, kind);
    }
    // A letter finds a package by its name, and the campaign by its own.
    shell.click("Destination");
    shell.press("escape");
    let place = |shell: &mut Shell| shell.read_app(|app| app.library.new_entry.destination);
    shell.press("a");
    assert!(matches!(
        place(&mut shell),
        Some(crate::library::OwnerKey::Package(_))
    ));
    // A space goes on with the name of the package. Alone it opens the menu.
    let package = place(&mut shell);
    shell.press("s h e n space m");
    let open = |shell: &mut Shell| shell.read_window(crate::gui::kit::menu::any_open);
    assert!(!open(&mut shell), "the space is a letter");
    assert_eq!(place(&mut shell), package);
    shell.press("c a m p");
    assert!(matches!(
        place(&mut shell),
        Some(crate::library::OwnerKey::Campaign(_))
    ));
    shell.press("space");
    assert!(open(&mut shell), "a space alone opens the menu");
    shell.press("escape");
    shell.press("ctrl-s");
    loaded(&mut shell);
    shell.expect_library_entry("Lamp bearer");
    let feat = read(shell.campaign().path.join("Feats/Lamp bearer.md"));
    let feat = splat::content::Entry::parse("Feats/Lamp bearer.md", &feat).unwrap();
    assert_eq!((&*feat.kind, feat.category()), ("rule", "feat"));
    shell.target_starting("Lamp bearer · Feat");
    shell.click_through(&["Items", "id:library-new"]);
    assert_eq!(form(&mut shell), ("item".to_owned(), "Items".to_owned()));
    shell.type_text("Grey/cloak");
    shell.expect_contains("Use a name without path separators or line breaks.");
    shell.click("id:library-search");
    shell.press("down");
    shell.wait(std::time::Duration::from_millis(150));
    shell.expect_contains("Use a name without path separators or line breaks.");
    shell.click("id:library-new-name");
    shell.press("ctrl-a");
    shell.type_text("Grey cloak");
    shell.press("enter");
    loaded(&mut shell);
    shell.expect_library_entry("Grey cloak");
    assert!(shell.library_source_open());
    let section = shell.read_app(|app| app.library.view.section);
    assert_eq!(
        section,
        crate::library::Section::Items,
        "the list stays at its kind"
    );
    let file = shell.campaign().path.join("Items/Grey cloak.md");
    let made = read(&file);

    // A note that Splat does not list holds its path too.
    let plain = file.with_file_name("Grey hood.md");
    let words = "# Grey hood\n\nFor the ferryman.\n";
    std::fs::write(&plain, words).unwrap();
    reload(&mut shell);
    shell.tab_to_active_row("id:library-search");
    shell.press("home enter");
    let other = open_name(&mut shell);
    assert_ne!(other.as_deref(), Some("Grey cloak"));
    shell.click("id:library-new");
    shell.type_text("Grey hood");
    shell.expect_contains("Items/Grey hood.md is already there.");
    shell.expect_no_target("Open it", "the Library has no entry for it");
    shell.press("enter ctrl-s");
    assert!(shell.read_app(|app| app.library.form == crate::library::Form::Entry));
    assert_eq!(read(&plain), words);
    shell.press("ctrl-a");
    shell.type_text("Grey cloak");
    shell.expect_contains("Items/Grey cloak.md is already there.");
    shell.expect_unclipped("Open it");
    shell.capture("library-new__01-taken-name__1200x800");
    shell.press("enter");
    assert!(shell.read_app(|app| app.library.form == crate::library::Form::Entry));
    let reasons = |text: &str| text == "Items/Grey cloak.md is already there.";
    let reasons = shell
        .texts()
        .iter()
        .filter(|(text, _)| reasons(text))
        .count();
    assert_eq!(reasons, 1, "the form alone says why it waits");
    assert_eq!(read(&file), made);
    assert_eq!(open_name(&mut shell), other);
    shell.click("Folder");
    shell.press("tab tab enter");
    shell.expect_library_entry("Grey cloak");
    let row = shell.target_starting("Grey cloak · ");
    let row = shell.expect_unclipped(row.as_str());
    let keyboard = shell.expect_unclipped("Keyboard row");
    assert!(
        row.contains(&keyboard.center()),
        "the opened row has the keyboard"
    );
    assert!(
        shell.read_app(|app| app.library.entry_draft()),
        "the form waits as a draft"
    );
    // No row can take the keyboard, so it goes to the search.
    search(&mut shell, "no such words");
    shell.click("id:library-new");
    shell.click("Folder");
    shell.press("tab tab enter");
    shell.expect_library_entry("Grey cloak");
    shell.press("end");
    shell.type_text("!");
    assert_eq!(shell.library_search(), "no such words!");
}

/// Each kind has its own order, and a new order starts at its first row.
#[test]
fn library_order() {
    let mut shell = Shell::new("library-order", Seed::Empty);
    library(&mut shell);
    let at = |shell: &mut Shell, row: usize| {
        let row = shell.read_app(|app| app.library.entry_row(row, None, &[]));
        let row = row.expect("the row");
        (format!("id:library-row-{}", row.at), Some(row.name))
    };
    shell.click("Creatures");
    let (row, _) = at(&mut shell, 0);
    shell.click(&row);
    shell.press("end enter");
    let last = open_name(&mut shell);
    shell.click("Sort by CR");
    assert_eq!(open_name(&mut shell), last, "the reader keeps its entry");
    let (row, name) = at(&mut shell, 0);
    assert_eq!(top_row(&mut shell), row);
    // Tab passes the headings after CR, the overflow menu if present, then enters the list.
    let tabs = names_starting("Sort by ").len() + usize::from(shell.has_target("More sorts"));
    shell.press(&vec!["tab"; tabs].join(" "));
    let ring = shell.expect_unclipped("Keyboard row");
    assert!(ring.contains(&shell.expect_unclipped(&row).center()));
    shell.press("enter");
    assert_eq!(open_name(&mut shell), name, "Enter acts on the row in view");
    scroll_over(&mut shell, "Entries", px(-900.0));
    assert_ne!(top_row(&mut shell), row);
    for _ in 0..2 {
        shell.click("Reverse the order of CR");
        let (row, _) = at(&mut shell, 0);
        assert_eq!(top_row(&mut shell), row);
    }

    // Back gives a kind the order that it had, and leaves the order of another kind.
    let (row, _) = at(&mut shell, 1);
    shell.click(&row);
    shell.click("Sort by Max HP");
    let (row, _) = at(&mut shell, 0);
    shell.click(&row);
    shell.click_through(&["Spells", "Sort by Level"]);
    shell.press("alt-left");
    shell.expect_target("Reverse the order of Max HP", "the order of the place");
    shell.press("alt-left alt-left");
    assert_eq!(open_name(&mut shell), name);
    shell.expect_target("Reverse the order of CR", "the order of a place before");
    shell.click("Spells");
    shell.expect_target("Reverse the order of Level", "the order of the spells");
}

#[test]
fn library_find() {
    let mut shell = Shell::sized("library-find", Seed::Empty, 960.0, 1080.0);
    library(&mut shell);
    search(&mut shell, "fireball");
    shell.press("escape enter ctrl-f");
    shell.expect_bounds("Find", "Enter goes to the open entry after Clear");
    shell.press("escape");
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
    let before = shell.read(|root| root.pages.library.scroll.bounds());
    shell.press("ctrl-f");
    shell.expect_bounds("Find", "Ctrl+F after a press in the entry opens its bar");
    assert_eq!(
        shell.read(|root| root.pages.library.scroll.bounds()),
        before
    );
    shell.type_text("THE");
    let count = |shell: &mut Shell| {
        let bounds = shell.bounds("Find count")?;
        shell
            .unique_text(|_, at| bounds.contains(&at.center()))
            .map(|(words, _)| words)
    };
    let first = count(&mut shell).expect("the count");
    assert!(first.starts_with("1 of "));
    shell.expect_unclipped("Current match");
    shell.press("enter");
    let second = count(&mut shell).expect("the count");
    assert!(second.starts_with("2 of "));
    shell.capture("library-find__01-entry__960x1080");
    shell.press("escape");
    shell.expect_no_target("Find", "Escape closes the bar");
    assert_eq!(
        shell.read(|root| root.pages.library.scroll.bounds()),
        before
    );
    open_row(&mut shell, "Fireball · ");
    shell.press("ctrl-f");
    shell.expect_no_target("Find", "the entry's bar stays closed");
    shell.type_text("ash");
    assert_eq!(shell.library_search(), "ash");
}

fn open_found(shell: &mut Shell, name: &str) {
    shell.replace_in("id:library-search", name);
    open_row(shell, &format!("{name} · "));
    shell.expect_library_entry(name);
}

/// Check the painted source, both before and while the row shows its menu.
fn row_source(shell: &mut Shell, title: &str, source: &str) -> (gpui::Pixels, bool) {
    let name = shell.target_starting(&format!("{title} · "));
    let row = shell.expect_unclipped(&name);
    let clear = |shell: &mut Shell, edge| {
        shell.drawn_words().iter().any(|(words, at)| {
            row.contains(&at.center()) && words.ends_with(source) && at.right() <= edge
        })
    };
    let before = clear(shell, row.right());
    crate::gui::pages::reader::tests::rest_pointer(shell, row.center());
    let menu = shell.expect_unclipped(&format!("More actions for {name}"));
    (row.size.width, before && clear(shell, menu.left()))
}

#[test]
fn stat_formats() {
    let mut shell = Shell::small("stat-formats", Seed::Formats);
    library(&mut shell);
    open_found(&mut shell, "Slate Wolf");
    shell.capture("stat-formats__01-schema-2-creature-library__960x640");
    let source = |shell: &mut Shell| row_source(shell, "Slate Wolf", "Campaign");
    let mut widths = vec![source(&mut shell)];
    for (width, height) in [
        (960., 1080.),
        (1920., 1080.),
        (1920., 2160.),
        (3840., 2160.),
    ] {
        shell.resize(width, height);
        widths.push(source(&mut shell));
        shell.capture_step("stat-formats__01-schema-2-creature-library");
    }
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
    shell.expect_bounds("Bite", "Bite rolls");
    assert!(shell.has_target("File and source"));
    shell.capture("stat-formats__01-schema-2-creature-library__1200x800");
    widths.push(source(&mut shell));
    assert!(
        widths.iter().all(|(_, clear)| *clear),
        "the menu must clear Campaign at all sizes: {widths:?}"
    );
    assert!(
        widths[2].0 > widths[5].0,
        "more room for the facts at desktop width: {widths:?}"
    );
    shell.click(&modifier);
    let rolled = |shell: &mut Shell| {
        let line = shell.expect_unclipped("Roll result");
        let named = |words: &str, at: gpui::Bounds<_>| {
            words.starts_with("Slate Wolf · ") && line.contains(&at.center())
        };
        shell.unique_text(named).expect("whose roll it is").0
    };
    assert_eq!(rolled(&mut shell), "Slate Wolf · Dexterity check");
    shell.click("Bite");
    assert_eq!(
        rolled(&mut shell),
        "Slate Wolf · Bite",
        "one place for each roll"
    );
    open_found(&mut shell, "Flagged Wolf");
    shell.capture("stat-formats__02-flagged-hp-cell__1200x800");
    let fixes = names_starting("Fix line ");
    let fix = fixes.first().expect("repair the flagged HP cell");
    shell.click(fix);
    shell.expect_focus("id:library-field-Hit Points");
    // A DM who works in the Markdown goes to the line there.
    shell.click_through(&["Markdown", "Read", fix]);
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

/// When the list takes the keyboard its active row comes into view, whatever moved it away.
#[test]
fn the_active_row_shows_when_the_keyboard_comes() {
    let mut shell = Shell::sized("library-active-row", Seed::Campaign, 1920., 1080.);
    let root = shell.campaign().path;
    for n in 1..=60 {
        let name = format!("Ash Warden {n:02}");
        let text = crate::library::note_text(&name, "creature", None);
        std::fs::write(root.join(format!("{name}.md")), text).unwrap();
    }
    library(&mut shell);
    scope(&mut shell, "Made for this campaign");
    shell.click("Creatures");
    let row_of = |shell: &mut Shell, name: &str| {
        let row = shell.read_app(|app| {
            let rows = 0..app.library.found().unwrap().len();
            let mut rows = rows.filter_map(|row| app.library.entry_row(row, None, &[]));
            rows.find(|row| row.name == name).expect("the row").at
        });
        format!("id:library-row-{row}")
    };
    let open = |shell: &mut Shell, name: &str| {
        let row = row_of(shell, name);
        shell.click(&row);
        assert_eq!(open_name(shell).as_deref(), Some(name));
    };
    type Way<'a> = (&'a str, &'a str, &'a dyn Fn(&mut Shell));
    let ways: [Way; 4] = [
        ("the wheel", "Ash Warden 03", &|shell| {
            scroll_over(shell, "Entries", px(-300.));
        }),
        ("a narrower pane", "Ash Warden 22", &|shell| {
            let splitter = shell.expect_bounds("Resize Library entries column", "the splitter");
            let from = splitter.center();
            let left = shell.expect_bounds("Entries", "the list").left();
            shell.drag(from, gpui::point(left + px(320.), from.y));
        }),
        ("a save", "Ash Warden 04", &|shell| {
            shell.click_through(&["Markdown", "Markdown editor"]);
            let text = shell.library_draft();
            let raised = text.replace("1 (XP 200; PB +2)", "30 (XP 155,000; PB +9)");
            assert_ne!(raised, text);
            shell.press("ctrl-a");
            shell.insert_text(&raised);
            shell.press("ctrl-s");
            loaded(shell);
            assert!(!shell.library_dirty());
        }),
        ("Back", "Ash Warden 05", &|shell| {
            scroll_over(shell, "Entries", px(-150.));
            open(shell, "Ash Warden 40");
            scroll_over(shell, "Entries", px(-150.));
            shell.press("alt-left");
        }),
    ];
    shell.click("Sort by CR");
    shell.screen_reader();
    for (way, name, act) in ways {
        shell.update(|root, _, cx| {
            use crate::gui::kit::edge;
            edge::set_column_width(edge::ENTRIES.key(), None, cx);
            let scroll = root.pages.library.keys.scroll();
            scroll.scroll_to_item_strict(0, gpui::ScrollStrategy::Top);
            cx.notify();
        });
        open(&mut shell, name);
        act(&mut shell);
        assert_eq!(open_name(&mut shell).as_deref(), Some(name), "{way}");
        let row = row_of(&mut shell, name);
        assert_eq!(shell.bounds(&row).is_some(), way == "Back", "{way}");
        let ring = shell.tab_to_active_row("id:library-search");
        let spoken = shell.target_starting(&format!("{name} · "));
        shell.expect_accessible_focus(&spoken);
        let shown = shell.expect_unclipped(row.as_str());
        assert!(
            ring.contains(&shown.center()),
            "{way}: the ring is on {name}"
        );
        shell.press("delete");
        loaded(&mut shell);
        shell.expect_contains(&format!("Deleted “{name}” from Campaign/{name}.md."));
        shell.click(&format!("Undo delete {name} · Campaign/{name}.md"));
        loaded(&mut shell);
    }

    // A sync takes the open file away: the next row has the ring and the reader.
    scroll_over(&mut shell, "Entries", px(5000.));
    open(&mut shell, "Ash Warden 05");
    std::fs::remove_file(root.join("Ash Warden 05.md")).unwrap();
    reload(&mut shell);
    assert_eq!(ring(&mut shell).as_deref(), Some("Ash Warden 06"));
    assert_eq!(open_name(&mut shell).as_deref(), Some("Ash Warden 06"));
    let active = row_of(&mut shell, "Ash Warden 06");
    let before = shell.expect_unclipped(&active);
    let mark = shell.tab_to_active_row("id:library-search");
    assert!(mark.contains(&before.center()));
    assert_eq!(shell.expect_unclipped(&active), before);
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
    let rows = shell.read(|root| root.app.library.found().map_or(0, |found| found.len()));
    let title = ["Matches", "Results"]
        .into_iter()
        .find(|title| shell.has_text(|text| text == *title));
    (title, rows)
}

/// Opens a fact of the Filter menu, whose name can also be a heading of the list.
fn open_fact(shell: &mut Shell, name: &str) {
    let menu = gpui::ElementId::from((gpui::ElementId::from("library-filter"), "menu"));
    shell.click(Query::under(menu, name));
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
    open_fact(&mut shell, "Type");
    let help = shell.expect_text("Counts include all entries in the selected sources.".into());
    let first = shell.expect_unclipped("Filter Type: Aberration");
    assert!(help.bottom() <= first.top(), "scope before choices");
    shell.click("Filter Type: Aberration");
    shell.capture("creature-filter__00-menu-open__1200x800");
    shell.click("Filter creatures");
    shell.expect_no_target("Filter Type: Aberration", "the menu closed");
    assert!(shell.has_target("Remove filter Habitat: Underdark"));
    assert!(shell.has_target("Remove filter Type: Aberration"));
    shell.expect_bounds("Clear filters", "two values chosen");
    assert_eq!(list_heading(&mut shell), (Some("Matches"), 9));
    shell.capture("creature-filter__01-underdark-aberrations__1200x800");

    open_row(
        &mut shell,
        "Aboleth · CR 10 · AC 17 · Max HP 150 · Aberration",
    );
    let before = shell.read_app(|app| app.library.view.filter());
    shell.press("ctrl-k");
    shell.expect_index();
    shell.type_text("Wolf");
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Wolf"));
    shell.click("Open in Library");
    assert!(!shell.lookup_open());
    shell.expect_library_entry("Wolf");
    assert_eq!(shell.read_app(|app| app.library.view.filter()), before);
    assert_eq!(list_heading(&mut shell), (Some("Matches"), 9));
    assert!(shell.has_target("Remove filter Type: Aberration"));
    shell.expect_words("Outside these results: Wolf");
    shell.capture("creature-filter__01b-open-wolf__1200x800");
    reload(&mut shell);
    shell.expect_entry_after("Wolf", "a reload keeps the linked exception");
    shell.press("alt-left");
    shell.expect_library_entry("Aboleth");
    assert!(shell.lookup_open(), "Back shows Lookup again");
    shell.click("Close Lookup");
    assert_eq!(shell.read_app(|app| app.library.view.filter()), before);
    shell.press("alt-right");
    shell.expect_library_entry("Wolf");
    assert_eq!(shell.read_app(|app| app.library.view.filter()), before);
    shell.press("alt-left");
    assert_eq!(list_heading(&mut shell), (Some("Matches"), 9));

    shell.click("Remove filter Type: Aberration");
    assert!(!shell.has_target("Remove filter Type: Aberration"));
    shell.expect_no_target("Clear filters", "one value chosen");
    let underdark = list_heading(&mut shell).1;
    assert!(underdark > 9);
    shell.click("Remove filter Habitat: Underdark");
    assert_eq!(list_heading(&mut shell), (None, 336));

    shell.click_through(&["Filter creatures", "Filter CR 17"]);
    assert!(shell.has_target("Remove filter CR 17"));
    assert_eq!(list_heading(&mut shell), (Some("Matches"), 4));
    shell.capture("creature-filter__04-one-rating__1200x800");
    shell.resize(960.0, 640.0);
    let menu = crate::gui::kit::probe::layout::menu_bounds().expect("the open menu");
    let button = shell.expect_bounds("Filter creatures", "beside its menu");
    assert!(
        menu.top() >= button.bottom() && menu.bottom() <= px(640.0),
        "{menu:?}"
    );
    shell.capture("creature-filter__04-one-rating__960x640");
    shell.resize(1200.0, 800.0);
    shell.click("Filter CR 17");
    assert!(!shell.has_target("Remove filter CR 17"));
    shell.click_through(&["Filter CR 20", "Filter CR 17"]);
    assert!(shell.has_target("Remove filter CR 17 to 20"));
    shell.click("Challenge (1)");
    open_fact(&mut shell, "Type");
    shell.click_through(&["Filter Type: Dragon", "Filter creatures"]);
    assert!(shell.has_target("Remove filter Type: Dragon"));

    shell.click("Spells");
    assert_eq!(list_heading(&mut shell).0, None);
    assert!(!shell.has_target("Remove filter Type: Dragon"));
    shell.click("Filter spells");
    shell.expect_no_target("Habitat", "the menu has only spell facts");
    shell.expect_no_target("Rarity", "the menu has only spell facts");
    open_fact(&mut shell, "Level");
    shell.click_through(&["Filter Level: 3", "Level (1)", "Class"]);
    shell.click("Filter Class: Ranger");
    shell.capture("creature-filter__03-spells__1200x800");
    let help = "Counts include all entries in the selected sources.";
    shell.expect_words(help);
    shell.click("Class (1)");
    assert!(!shell.shows_text(help), "no count shows");
    open_fact(&mut shell, "Concentration");
    shell.click("Filter Concentration: Yes");
    assert_eq!(list_heading(&mut shell).1, 3);
    shell.click_through(&["Filter spells", "Remove filter Concentration: Yes"]);
    shell.click_through(&["Remove filter Class: Ranger", "Items", "Filter items"]);
    shell.click_through(&["Kind", "Filter Kind: Magic item", "Kind (1)"]);
    assert_eq!(list_heading(&mut shell), (Some("Matches"), 258));
    open_fact(&mut shell, "Type");
    shell.click_through(&["Filter Type: Wondrous Item", "Type (1)"]);
    open_fact(&mut shell, "Attunement");
    shell.click_through(&["Filter Attunement: No", "Filter items"]);
    assert_eq!(list_heading(&mut shell), (Some("Matches"), 66));
    shell.capture("creature-filter__05-items__1200x800");
    // The source of a sword has no word about attunement.
    shell.click_through(&["Remove filter Type: Wondrous Item", "Filter items"]);
    open_fact(&mut shell, "Kind (1)");
    shell.click_through(&["Filter Kind: Magic item", "Filter Kind: Equipment"]);
    shell.click("Filter items");
    assert_eq!(list_heading(&mut shell), (Some("Matches"), 157));
    shell.click_through(&["Clear filters", "Filter items"]);
    open_fact(&mut shell, "Rarity");
    shell.click_through(&["Filter Rarity: Legendary", "Filter items"]);
    shell.click("Creatures");
    assert!(shell.has_target("Remove filter Type: Dragon"));
    assert!(!shell.has_target("Remove filter Level: 3"));
    shell.click("Clear filters");
    assert!(shell.read_app(|app| app.library.view.filter().is_empty()));
    assert_eq!(list_heading(&mut shell), (None, 336));

    shell.type_in("id:library-search", "immune:fire cr:17+");
    assert!(shell.has_target("Filter entries"));
    assert!(!shell.has_target("Remove filter Rarity: Legendary"));
    assert_eq!(list_heading(&mut shell), (Some("Results"), 8));
    shell.capture("creature-filter__02-search-terms__1200x800");
    shell.press("escape");
    assert_eq!(list_heading(&mut shell), (None, 336), "Escape gets out");

    shell.click("Items");
    assert!(shell.has_target("Remove filter Rarity: Legendary"));
    search(&mut shell, "zzqq");
    let line = "No entries match “zzqq” and these filters";
    assert!(shell.has_text(|text| text.starts_with(line)));
    shell.click("Clear the search");
    assert_eq!(shell.library_search(), "");
    assert!(shell.has_target("Remove filter Rarity: Legendary"));
    search(&mut shell, "sword");
    assert!(shell.has_target("Remove filter Rarity: Legendary"));
    shell.press("escape");
    // The search reads the facts that the reader shows, and no word of the file's own fields.
    shell.click("Remove filter Rarity: Legendary");
    for (words, shown) in [
        ("stealth_disadvantage false", false),
        ("14 + dex (max 2)", true),
    ] {
        search(&mut shell, words);
        let (_, count) = list_heading(&mut shell);
        assert_eq!(count > 0, shown, "{words}: {count}");
    }
    shell.press("escape");
    shell.click("Spells");
    assert!(shell.has_target("Remove filter Level: 3"));
    assert!(!shell.has_target("Remove filter Class: Ranger"));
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
            "Spell Progression · Rule",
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
            list_left
        );
        shell.expect_bounds(
            "Edit in Obsidian",
            &format!("{name}: the campaign's own entry is open"),
        );
        assert_eq!(
            shell.has_target("More columns: scroll sideways or use Shift+wheel."),
            scrolls
        );
        if !scrolls {
            let tables = crate::gui::kit::probe::find_all(crate::gui::kit::markdown::TABLE);
            let measure = crate::gui::theme::READER_MEASURE;
            assert_eq!(tables.len(), 2, "{name}: wide and short tables in view");
            assert!(tables[0].size.width > measure && tables[1].size.width <= measure);
        }
        shell.capture(&name);
        if w == 960. && h == 640. {
            shell.click("Markdown");
            let row = TABLE.lines().nth(2).unwrap();
            let long = shell
                .library_draft()
                .replace(row, &format!("{row}\n").repeat(40));
            shell.click("Markdown editor");
            shell.press("ctrl-a");
            shell.insert_text(&long);
            shell.click("Read");
            let column = shell.read(|root| root.pages.library.scroll.clone());
            crate::gui::pages::reader::tests::drag_table(&mut shell, &column, "9th");
            shell.capture_step("library-table-last-column");
        }
    }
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
    let acts = "Edit · Use whole package now";
    assert_eq!(acts_of(&mut shell, "Ashen Marches"), acts);
    shell.capture("package-about__01-package-about__1200x800");
    search(&mut shell, "cindr wolf");
    shell.expect_entry_after(
        "Cinder Wolf",
        "new words close About, also for a close name",
    );
    shell.press("escape");
    shell.click("About Ashen Marches");
    shell.expect_contains("also the ones that you add later.");
    shell.click("Use whole package now");
    loaded(&mut shell);
    shell.expect_contains("Whole package");
    shell.expect_no_target(
        "Use whole package now",
        "the whole package is already chosen",
    );
    shell.capture("package-about__02-package-every-entry-used__1200x800");
    shell.click("Undo package choice · Every entry in Ashen Marches");
    loaded(&mut shell);
    assert!(!shell.has_target("Undo package choice · Every entry in Ashen Marches"));
    let folder = package_folder(&mut shell);
    shell.click("Markdown");
    let original = shell.library_draft();
    let renamed = crate::content_workspace::patch_fields(
        &original,
        &[("splat_name", Some("Emberfall Watch".into()))],
    )
    .unwrap();
    let edited = format!("{renamed}\nA package for the watch at Emberfall.\n");
    shell.update_app(move |app| app.library.edit_draft(&edited));
    shell.click("id:library-save");
    loaded(&mut shell);
    assert!(crate::gui::kit::probe::find_all("Unsaved").is_empty());
    shell.click("Read");
    let path = folder.join("Package.md");
    let manifest = read(&path);
    assert!(
        manifest.contains("splat_name: Emberfall Watch")
            && manifest.contains("A package for the watch at Emberfall."),
        "the About is saved"
    );
    assert!(!shell.library_dirty());
    shell.capture("package-about__04-package-about-edited__1200x800");
    shell.click("Campaign");
    shell.expect_campaign_content();
    let broken = manifest.replace("splat_kind: package", "splat_kind: [");
    std::fs::write(&path, &broken).unwrap();
    assert_eq!(shell.reload_from_disk(), Shell::RELOADED);
    shell.click("Campaign");
    shell.expect_campaign_content();
    shell.expect_contains("Emberfall Watch: Package.md cannot be read");
    let open = "Open Emberfall Watch in Library";
    shell.click(open);
    loaded(&mut shell);
    shell.click("Replace with a basic Package.md");
    loaded(&mut shell);
    shell.expect_target("Undo write Package.md", "missing action");
    assert_ne!(read(&path), broken);
    assert_eq!(
        crate::library::local_module(&folder).unwrap().name,
        "Emberfall Watch"
    );
    shell.expect_contains("Package.md was written again.");
    shell.click("Campaign");
    shell.expect_campaign_content();
    assert!(!shell.has_target(open));
    assert_eq!(shell.reload_from_disk(), Shell::RELOADED);
    shell.press("alt-left alt-left");
    shell.click_through(&["Recent actions", "Undo write Package.md"]);
    loaded(&mut shell);
    assert_eq!(read(&path), broken);
}

#[test]
fn package_rename() {
    let mut shell = Shell::new("package-rename", Seed::Campaign);
    let package = package_folder(&mut shell);
    let (entries, _) = splat::content::read_directory(&package).unwrap();
    let target = entries.iter().find(|e| e.name == "Ashfall").unwrap();
    let path = package.join("Rules/Ash Exposure.md");
    let original = read(&path) + "\nSee [[Cinder Wolf]].\n";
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
        &read(&old_path),
        &[("splat_name", Some("Watch Ashfall".into()))],
    )
    .unwrap();
    std::fs::write(
        package.join("Spells/Watch Ashfall.md"),
        renamed + "\nSee [[Cinder Wolf]].\n",
    )
    .unwrap();
    std::fs::remove_file(old_path).unwrap();
    reload(&mut shell);
    shell.click("Read the watch spell");
    shell.expect_library_entry("Watch Ashfall");
    let (fix, spell) = ("Use Watch Ashfall", package.join("Spells/Watch Ashfall.md"));
    shell.expect_unclipped(fix);
    let row = names_starting("Watch Ashfall · ").remove(0);
    assert!(row.contains("First heading differs · Concentration"));
    shell.capture("package-rename__02-linked-entry-renamed-on-disk__1200x800");
    shell.click(fix);
    loaded(&mut shell);
    assert!(read(&spell).contains("# Watch Ashfall") && !shell.has_target(fix));
    shell.capture("package-rename__03-renamed-entry-heading-fixed__1200x800");
    shell.click("Undo heading change");
    loaded(&mut shell);
    assert!(read(&spell).contains("# Ashfall") && shell.has_target(fix));
    shell.click_starting("All kinds ");
    search(&mut shell, "Cinder Wolf");
    open_row(&mut shell, "Cinder Wolf · ");
    shell.click("Markdown");
    let draft = shell.library_draft();
    let typed = format!("{draft}\nHit Points 24 (4d8 + 4)\n");
    let edited = typed.clone();
    shell.update_app(move |app| app.library.edit_draft(&edited));
    let differs = "Hit Points line says 24; stat block says 22. The fight uses 22.";
    assert!(reader_shows(&mut shell, differs));
    shell.capture("package-rename__04-stat-differs__1200x800");
    shell.click("Use 24");
    let fixed = shell.library_draft();
    assert!(fixed.contains("| Hit Points | 24 (4d8 + 4) |") && fixed != typed);
    let result = "Cinder Wolf · The stat block now says Hit Points 24.";
    shell.expect_unclipped(Query::under("window-results", result));
    shell.capture("package-rename__04-stat-fix-undo-message__1200x800");
    shell.click("Undo stat change in Cinder Wolf");
    assert_eq!(shell.library_draft(), typed);
    let renamed =
        crate::content_workspace::patch_fields(&draft, &[("splat_name", Some("Ash Wolf".into()))])
            .unwrap()
            .replace("# Cinder Wolf", "# Ash Wolf");
    shell.update_app(move |app| app.library.edit_draft(&renamed));
    shell.click("id:library-save");
    loaded(&mut shell);
    shell.wait(std::time::Duration::from_secs(9));
    shell.expect_target("Update links", "the question waits for an answer");
    let ash_exposure = read(&path);
    let offer = "Change links from “Cinder Wolf” to “Ash Wolf”.";
    assert!(reader_shows(&mut shell, offer) && shell.has_target("Update links"));
    assert_eq!(read(&path), ash_exposure);
    shell.capture("package-rename__05-renamed-creature-offers-link-update__1200x800");
    // A sync changes the second note after Splat offered the update.
    let synced = read(&spell) + "\nOutside words.\n";
    std::fs::write(&spell, &synced).unwrap();
    shell.click("Update links");
    loaded(&mut shell);
    assert_eq!(read(&spell), synced);
    assert!(read(&path).contains("[[Ash Wolf]]"));
    shell.expect_unclipped(Query::under(
        "window-results",
        "Links in 1 note now say “Ash Wolf”.",
    ));
    shell.expect_target("Undo link update to Ash Wolf", "the links changed");
    shell.expect_no_target("Update links", "the result replaces the offer");
    assert!(!reader_shows(&mut shell, offer));
    shell.capture("package-rename__06-renamed-creature-links-updated__1200x800");
    shell.wait(std::time::Duration::from_secs(9));
    shell.expect_no_target("Window results", "the success has gone");
    let kept = "Kept Spells/Watch Ashfall.md";
    assert!(
        reader_shows(&mut shell, kept),
        "the warning still names the file"
    );
    shell.click("Dismiss this message");
    assert!(!shown(&mut shell, kept));
    shell.click_through(&["Recent actions", "Undo link update to Ash Wolf"]);
    loaded(&mut shell);
    assert_eq!(read(&path), ash_exposure);
    assert_eq!(read(&spell), synced);
    let moved = package.with_file_name("watch-package");
    std::fs::rename(&package, &moved).unwrap();
    shell.click_through(&["Campaign", "id:campaign-tabs-Packages"]);
    shell.expect_campaign_content();
    shell.focus_window_again();
    shell.expect_campaign_content();
    let warning = "Ashen Marches moved from modules/ashen-marches/ to modules/watch-package/.";
    shell.expect_contains(warning);
    shell.expect_target("Use this folder", "the folder moved");
    shell.expect_target("Find the folder…", "the folder moved");
    assert!(!shown(&mut shell, "Splat cannot find Ashen Marches"));
    shell.capture("package-rename__08-package-folder-moved-on-disk__1200x800");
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
    shell.expect_contains(
        "The folder wrong-package/ holds a different package. Choose the folder that holds Ashen Marches.",
    );
    shell.capture("package-rename__09-package-wrong-folder-picked__1200x800");
    crate::hermetic::closed::next_folder(moved.clone());
    shell.click("Find the folder…");
    shell.expect_campaign_content();
    let undo = "Undo recover Ashen Marches in modules/watch-package/";
    shell.expect_contains("Recovered “Ashen Marches” in modules/watch-package/.");
    shell.expect_target(undo, "the package moved");
    assert_eq!(package_folder(&mut shell), moved);
    let other = crate::library::create_module(&package, "Northern Watch", "north").unwrap();
    let old_file = package.join("Package.md");
    let before = read(&old_file);
    shell.click(undo);
    shell.expect_contains("Northern Watch");
    shell.expect_contains("watch-package");
    shell.expect_unclipped(undo);
    assert_eq!(package_folder(&mut shell), moved);
    assert_eq!(read(&old_file), before);
    // A missing old location is safe to restore after the DM moves the other package.
    std::fs::rename(&other.path, package.with_file_name("north")).unwrap();
    shell.click(undo);
    shell.expect_campaign_content();
    assert_eq!(package_folder(&mut shell), package);
}

/// A closed Library row must follow World file commands even before the next disk scan.
#[test]
fn library_search_follows_world_file_commands() {
    let mut shell = Shell::new("library-world-files", Seed::World);
    let campaign = shell.campaign();
    let owner = crate::library::OwnerKey::Campaign(campaign.id);
    let rook = shell.world_entry("NPCs/Rook Ambry.md", "npc", "");
    for (path, name, link) in [
        ("North.md", "Crossing", ""),
        ("South.md", "Crossing", ""),
        ("Routes.md", "Routes", "[[Crossing|Choose crossing]]"),
    ] {
        let rule = crate::library::note_text(name, "rule", None);
        std::fs::write(campaign.path.join(path), format!("{rule}\n{link}\n")).unwrap();
    }
    let guide = "NPCs/Odo.md";
    let odo = shell.flat_note(guide, "splat_type: npc\nsplat_status: alive", "Waits.\n");
    std::fs::rename(
        campaign.path.join("NPCs/Rook Ambry.md"),
        campaign.path.join("NPCs/Rook Vale.md"),
    )
    .unwrap();
    shell.reload_index(Some(rook));
    library(&mut shell);
    let check = |shell: &mut Shell, name: &str, absent: &str| {
        shell.expect_index();
        let path = format!("NPCs/{name}.md");
        let other = format!("NPCs/{absent}.md");
        let saved = read(campaign.path.join(&path));
        assert!(!campaign.path.join(&other).exists());
        library(shell);
        search(shell, name);
        shell.target_starting(&format!("{name} · NPC · "));
        assert_eq!(shell.library_text(&path), saved);
        shell.read_app(|app| {
            let loaded = app.library.loaded.as_ref().unwrap();
            assert_eq!(loaded.file(owner, &other), None, "Library kept {other}");
        });
        shell.click("World");
    };

    shell.click_through(&["World", "New ▾", "NPC…"]);
    shell.type_text("Watchkeeper");
    shell.click("Create NPC");
    check(&mut shell, "Watchkeeper", "Mara Dawn");
    shell.click_through(&["id:world-file-more", "Rename…"]);
    shell.replace_in("New name", "Mara Dawn");
    shell.click("Rename and keep alias");
    check(&mut shell, "Mara Dawn", "Watchkeeper");
    shell.press("ctrl-z");
    check(&mut shell, "Watchkeeper", "Mara Dawn");
    shell.press("ctrl-shift-z");
    check(&mut shell, "Mara Dawn", "Watchkeeper");

    shell.update_app(|app| app.world_page.press_note(rook));
    shell.click("Rename the file to Rook Ambry.md");
    check(&mut shell, "Rook Ambry", "Rook Vale");

    // Undo the World move while Library is visible. Let Library finish first.
    library(&mut shell);
    let before = shell.index_generation();
    shell.update_app(|app| {
        app.lookup.hold_reads = true;
        app.encounters.hold_reads = true;
    });
    shell.press("ctrl-z ctrl-z");
    assert!(shell.update_app(|app| app.lookup.wait_for_load()));
    let restored = "NPCs/Rook Vale.md";
    let saved = read(campaign.path.join(restored));
    assert_eq!(shell.library_text(restored), saved);
    search(&mut shell, "Routes");
    open_row(&mut shell, "Routes · ");
    shell.click(Query::link("Choose crossing"));
    let choices = |shell: &mut Shell| {
        shell.read_app(|app| app.library.link_choices.as_ref().map(|c| c.rows.len()))
    };
    assert_eq!(choices(&mut shell), Some(2));
    let extra = crate::content::work::reads_in(&campaign.path, || {
        shell.update_app(|app| app.lookup.hold_reads = false);
    });
    shell.expect_index();
    assert_ne!(shell.index_generation(), before);
    shell.update_app(|app| app.encounters.hold_reads = false);
    assert_eq!(shell.library_text(restored), saved);
    assert_eq!(
        (extra.folders, choices(&mut shell)),
        (0, Some(2)),
        "Library already read the move: {extra:?}"
    );
    shell.capture("file-updates__choices-after-undo__1200x800");
    shell.press("escape");

    // With no more changes, F5 can finish in either order. The reader stays on Routes.
    let rows = |shell: &mut Shell| {
        shell.read_app(|app| app.library.link_choices.as_ref().map(|c| c.rows.clone()))
    };
    let reread = |shell: &mut Shell, lookup_first: bool| {
        let old = shell.index_generation();
        if lookup_first {
            // Library takes its reply only when it is visible.
            shell.show_page(Page::Settings);
        } else {
            shell.update_app(|app| app.lookup.hold_reads = true);
        }
        shell.press("f5");
        if lookup_first {
            shell.expect_index();
            assert_ne!(shell.index_generation(), old);
            assert!(
                rows(shell).is_some(),
                "Library has not taken the new index yet"
            );
            shell.show_page(Page::Library);
        } else {
            loaded(shell);
            assert!(shell.update_app(|app| app.lookup.wait_for_load()));
            assert_eq!(shell.index_generation(), old);
            assert!(rows(shell).is_some(), "Library finished before Lookup");
            shell.update_app(|app| app.lookup.hold_reads = false);
        }
        shell.settle();
        shell.expect_index();
        loaded(shell);
        assert_ne!(shell.index_generation(), old);
        shell.expect_library_entry("Routes");
    };
    let matches = |shell: &mut Shell| {
        shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            let to = app.library.note_destination("Crossing", &index);
            let crate::lookup::card::Destination::Several { files, .. } = to else {
                panic!("the rules have the same name");
            };
            files
        })
    };
    let file = campaign.path.join(guide);
    let original = read(&file);
    for (lookup_first, path, name) in [
        (false, "NPCs/Crossing.md", "Ada"),
        (true, "Lore/Crossing.md", "Bram"),
    ] {
        // The first save changes the body. The second one saves the same words again.
        let saved = format!("{original}\nAt the ford.\n");
        let old = shell.index_generation();
        outside::write(&file, &saved).unwrap();
        shell.focus_window_again();
        assert_eq!(shell.library_text(guide), saved);
        assert_ne!(shell.index_generation(), old);
        shell.click(Query::link("Choose crossing"));
        let before = rows(&mut shell).unwrap();
        assert_eq!(before.len(), if lookup_first { 3 } else { 2 });
        reread(&mut shell, lookup_first);
        assert_eq!(
            rows(&mut shell).as_ref(),
            Some(&before),
            "one updated World row, Lookup first = {lookup_first}"
        );
        shell.press("escape");

        // The new file also matches by file name. Lookup appends it on the change,
        // then sorts by title on F5. Keep the rows in the order the DM saw.
        let id = shell.flat_note(path, "splat_type: npc", "At the crossing.\n");
        let added = campaign.path.join(path);
        outside::write(&added, read(&added).replace("Crossing", name)).unwrap();
        shell.focus_window_again();
        assert_eq!(shell.library_text(path), read(&added));
        let order = matches(&mut shell);
        assert_eq!(order.last().unwrap().id(), id);
        shell.click(Query::link("Choose crossing"));
        let before = rows(&mut shell).unwrap();
        assert_eq!(before.len(), order.len());
        assert_eq!(before.last().unwrap().1.id, id);
        reread(&mut shell, lookup_first);
        let mut sorted = matches(&mut shell);
        assert_ne!(sorted, order, "the full read reordered the matches");
        sorted.sort_by_key(|file| file.id());
        let mut previous = order;
        previous.sort_by_key(|file| file.id());
        assert_eq!(sorted, previous);
        assert_eq!(
            rows(&mut shell).as_ref(),
            Some(&before),
            "same files in a new order, Lookup first = {lookup_first}"
        );
        if lookup_first {
            shell.capture("file-updates__order-after-refresh__1200x800");
            shell.expect_unclipped("Bram · Campaign");
        }
        shell.press("escape");
    }

    // An unrelated parse error can stay. The same message with different
    // words, or a file whose words cannot be read, cannot confirm the choice.
    let torn = campaign.path.join("Lore/Torn.md");
    let damaged = b"---\nsplat_id: [\n---\n".as_slice();
    let changed = b"---\nsplat_id: [\n---\nNew words.\n".as_slice();
    let unreadable = [0xff, 0xfe].as_slice();
    let refresh_problem = |shell: &mut Shell| {
        let generation = shell.index_generation();
        shell.press("f5");
        shell.expect_index();
        loaded(shell);
        assert_ne!(shell.index_generation(), generation);
        shell.expect_library_entry("Routes");
        shell.read_app(|app| {
            let loaded = app.library.loaded.as_ref().unwrap();
            let note = &loaded.notes[loaded.file(owner, "Lore/Torn.md").unwrap()];
            (note.error.clone().unwrap(), note.fault.is_some())
        })
    };
    let old = read(&file);
    for (initial, later, keep) in [
        (damaged, damaged, true),
        (damaged, changed, false),
        (unreadable, unreadable, false),
    ] {
        std::fs::write(&torn, initial).unwrap();
        let (error, fault) = refresh_problem(&mut shell);
        assert_eq!(fault, initial == unreadable);
        let prior = read(&file);
        shell.click("World");
        shell.update_app(|app| app.world_page.press_note(odo));
        shell.click("Text");
        shell.press("ctrl-end");
        shell.insert_text(" Near the gate.");
        shell.press("ctrl-s");
        shell.click("Search the world");
        shell.expect_index();
        library(&mut shell);
        let saved = read(&file);
        assert_ne!(saved, prior);
        assert_eq!(shell.library_text(guide), saved);
        shell.click(Query::link("Choose crossing"));
        let before = rows(&mut shell).unwrap();
        assert_eq!(before.len(), 4);
        if initial != later {
            std::fs::write(&torn, later).unwrap();
        }
        assert_eq!(refresh_problem(&mut shell), (error, fault));
        assert_eq!(
            rows(&mut shell),
            keep.then_some(before),
            "F5 must keep the choice only for the same readable Torn.md"
        );
        if keep {
            shell.expect_unclipped("Bram · Campaign");
            shell.capture("file-updates__choice-with-a-parse-error__1200x800");
            shell.press("escape");
        }
    }
    std::fs::remove_file(&torn).unwrap();
    outside::write(&file, &old).unwrap();
    shell.press("f5");

    // A save of the same bytes while the choice is open leaves it where it was.
    shell.click(Query::link("Choose crossing"));
    let before = rows(&mut shell).unwrap();
    let latest = read(&file);
    outside::write(&file, &latest).unwrap();
    shell.focus_window_again();
    assert_eq!(rows(&mut shell).as_ref(), Some(&before), "same bytes");
    let changed = format!("{latest}\nAnother boat arrives.\n");
    outside::write(&file, &changed).unwrap();
    shell.focus_window_again();
    assert_eq!(shell.library_text(guide), changed);
    assert!(rows(&mut shell).is_none(), "new words after the choice");

    // Reloading the version before the edit must not confirm the choice on the new words.
    shell.click(Query::link("Choose crossing"));
    assert!(rows(&mut shell).is_some(), "choice on the latest World row");
    outside::write(&file, &latest).unwrap();
    reload(&mut shell);
    assert_eq!(shell.library_text(guide), latest);
    assert!(
        rows(&mut shell).is_none(),
        "World row reverted before the full read"
    );

    // The World file agrees but another note has changed since the press.
    outside::write(&file, &original).unwrap();
    shell.focus_window_again();
    assert_eq!(shell.library_text(guide), original);
    shell.click(Query::link("Choose crossing"));
    assert!(
        rows(&mut shell).is_some(),
        "choice on the restored World row"
    );
    let unrelated = campaign.path.join(restored);
    let more = format!("{}\nAt the landing.\n", read(&unrelated));
    outside::write(&unrelated, &more).unwrap();
    reload(&mut shell);
    assert_eq!(shell.library_text(restored), more);
    assert!(
        rows(&mut shell).is_none(),
        "another file changed after the press"
    );
    shell.focus_window_again();

    // A refused command reads the sync edit before the next focus check.
    let refuse = |shell: &mut Shell, status: &str, command: &str| {
        let before = read(&file);
        let synced = original.replace("alive", status);
        assert_eq!(shell.library_text(guide), before);
        assert_ne!(before, synced);
        shell.click("World");
        shell.update_app(|app| app.world_page.press_note(odo));
        outside::write(&file, &synced).unwrap();
        shell.advance_clock(std::time::Duration::from_secs(6));
        shell.settle();
        shell.choose_menu("More actions for Odo", command);
        if command == "Rename…" {
            shell.replace_in("New name", "Oswin");
            shell.press("enter");
            assert!(!campaign.path.join("NPCs/Oswin.md").exists());
        }
        shell.expect_contains("NPCs/Odo.md changed or moved.");
        if command == "Rename…" {
            shell.press("escape");
        }
        shell.expect_index();
        shell.read_app(|app| {
            let index = app.lookup.index().unwrap();
            let entry = &index.items[index.position(odo).unwrap()].entry;
            assert_eq!(crate::world::status(entry), status);
        });
        library(shell);
        assert_eq!(read(&file), synced);
        synced
    };
    library(&mut shell);
    let dead = refuse(&mut shell, "dead", "Rename…");
    assert_eq!(shell.library_text(guide), dead, "closed Library row");
    shell.focus_window_again();
    search(&mut shell, "Odo");
    let row = shell.target_starting("Odo · NPC · ");
    assert!(row.contains("Dead"), "{row}");
    shell.capture("file-updates__closed__1200x800");

    // Start each case with the current file in the editor.
    let open = |shell: &mut Shell| {
        reload(shell);
        shell.update_app(|app| app.library.edit_copy(odo, Some(campaign.id)));
        assert_eq!(shell.library_draft(), read(&file));
    };
    open(&mut shell);
    let missing = refuse(&mut shell, "missing", "Delete note");
    assert_eq!(shell.library_text(guide), missing, "open Library row");
    assert_eq!(shell.library_draft(), missing, "clean Library editor");

    open(&mut shell);
    let draft = missing + "My words.\n";
    shell.update_app(|app| app.library.edit_draft(&draft));
    assert!(shell.library_dirty());
    let alive = refuse(&mut shell, "alive", "Rename…");
    assert_eq!(shell.library_draft(), draft);
    shell.read_app(|app| {
        let disk = app.library.disk.as_ref().and_then(|change| change.text());
        assert_eq!(disk.map(|text| text.as_ref()), Some(alive.as_str()));
    });
}

/// The file moves with the name, the links follow, and Undo gives every file its words back.
#[test]
fn an_entry_of_the_campaign_gets_a_new_name() {
    let mut shell = Shell::new("library-rename-entry", Seed::Campaign);
    let root = shell.campaign().path;
    let rule = root.join("Ford Watch.md");
    let mut words = crate::library::note_text("Ford Watch", "rule", None);
    words.push_str("\n[[Captain Varra]] keeps the ford.\n");
    splat_campaign::file_batch::outside::write(&rule, &words).unwrap();
    let (old, new) = (
        root.join("Notes/Captain Varra.md"),
        root.join("Notes/Marshal Varra.md"),
    );
    let before = read(&old);
    let id = splat::content::Entry::parse("Varra.md", &before)
        .unwrap()
        .id;
    library(&mut shell);
    reload(&mut shell);
    shell.reload_index(Some(id));

    // The words of a draft that waits hold the name.
    search(&mut shell, "Ford Watch");
    open_row(&mut shell, "Ford Watch · ");
    let draft = format!("{words}\nAsk [[Captain Varra]].\n");
    shell.update_and_notify(|root| root.app.library.edit_draft(&draft));
    search(&mut shell, "Captain Varra");
    open_row(&mut shell, "Captain Varra · ");
    shell.tab_to_active_row("id:library-search");
    shell.press("f2");
    shell.replace_in("New name", "Marshal Varra");
    shell.click("Rename");
    assert!(old.exists() && !new.exists());
    shell.expect_contains("Save or discard them first.");
    shell.press("escape");
    search(&mut shell, "Ford Watch");
    open_row(&mut shell, "Ford Watch · ");
    assert_eq!(shell.library_draft(), draft);
    shell.click("Discard");

    search(&mut shell, "Captain Varra");
    open_row(&mut shell, "Captain Varra · ");
    shell.press("tab f2");
    shell.expect_unclipped("New name");
    shell.press("escape");
    // Escape goes back to the row that Enter opened.
    shell.tab_to_active_row("id:library-search");
    shell.press("enter");
    shell.expect_focus("Read");
    shell.press("escape");
    shell.expect_unclipped("Keyboard row");
    // Splat gives some files another name than their entry. Then F2 goes to the name in Edit.
    let moved = root.join("Notes/Varra.md");
    let rename = |shell: &mut Shell, from: &std::path::Path, to: &std::path::Path| {
        std::fs::rename(from, to).unwrap();
        reload(shell);
        shell.reload_index(Some(id));
    };
    rename(&mut shell, &old, &moved);
    shell.tab_to_active_row("id:library-search");
    shell.press("f2");
    shell.expect_no_target("New name", "the file keeps its name");
    shell.expect_focus("id:library-field-Name");
    shell.click("Read");
    rename(&mut shell, &moved, &old);
    reader_action(&mut shell, "Rename…");
    shell.expect_contains("Type a new name.");
    shell.replace_in("New name", "Marshal Varra");
    shell.expect_contains("Notes/Marshal Varra.md");
    shell.capture("library-rename__01-dialog__1200x800");
    shell.click("Rename");
    loaded(&mut shell);
    assert!(!old.exists());
    let entry = splat::content::Entry::parse("Varra.md", &read(&new)).unwrap();
    assert_eq!((entry.id, entry.name.as_str()), (id, "Marshal Varra"));
    assert_eq!(read(&rule), words.replace("Captain", "Marshal"));
    shell.expect_library_entry("Marshal Varra");
    shell.capture("library-rename__02-result__1200x800");
    shell.click("Undo rename Marshal Varra");
    loaded(&mut shell);
    assert!(!new.exists());
    assert_eq!((read(&old), &read(&rule)), (before, &words));
    shell.expect_library_entry("Captain Varra");
    shell.press("ctrl-shift-z");
    loaded(&mut shell);
    assert!(!old.exists() && new.exists(), "Redo gives the new name");
    assert_eq!(read(&rule), words.replace("Captain", "Marshal"));
    shell.expect_library_entry("Marshal Varra");
}

#[test]
fn package_delete_entry() {
    let mut shell = Shell::new("package-delete-entry", Seed::Campaign);
    let package = package_folder(&mut shell);
    let rules = package.join("Rules/Ash Exposure.md");
    let text = read(&rules);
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
        let page = &root.app.encounters;
        let rows = page.roster_lines(&root.ctx, None).into_iter();
        let rows = rows.filter(|row| row.name.contains("Cinder Wolf"));
        let rows: Vec<_> = rows.map(|row| row.gone.is_some()).collect();
        let (_, words) = page.difficulty().unwrap().of_roster().unwrap();
        (rows, words)
    });
    assert_eq!(rows, [true; 2]);
    assert_eq!(difficulty, "XP 200 · 2 creatures have unknown XP");
    shell.capture("package-delete-entry__02-deleted-package-entry-in-encounter__1200x800");
    let run = |shell: &mut Shell| shell.read_app(|app| app.encounters.run().map(|run| run.id));
    let before = run(&mut shell);
    shell.click("Start another fight");
    assert_eq!(run(&mut shell), before);
    let next_act =
        "Choose replacements for the 2 Cinder Wolf rows before you save or start a fight.";
    assert!(shell.texts().iter().any(|(text, _)| text == next_act));
    shell.expect_unclipped("id:review-encounter-choice");
    shell.capture("package-delete-entry__03-deleted-package-blocks-new-fight__1200x800");
    library(&mut shell);
    search(&mut shell, "Ash Exposure");
    open_row(&mut shell, "Ash Exposure · ");
    let names = shell.texts().into_iter();
    let mut names = names.filter(|(text, _)| text == "Cinder Wolf");
    assert!(
        names.any(|(_, at)| shell.has_missing_mark(at)),
        "the reader puts dots under the words of the link to the deleted creature"
    );
    shell.capture("package-delete-entry__04-deleted-package-entry-reader-link__1200x800");
    let append = |shell: &mut Shell, words: &'static str| {
        shell.update_app(move |app| {
            let draft = format!("{}{words}", app.library.draft_text());
            app.library.edit_draft(&draft);
        });
    };
    shell.click("Markdown");
    append(&mut shell, "The draft survives a deleted file.\n");
    std::fs::remove_file(&rules).unwrap();
    shell.focus_window_again();
    loaded(&mut shell);
    shell.expect_target("Save my draft again", "the file is gone");
    shell.expect_target("Close entry and lose draft", "the file is gone");
    shell.click("Save my draft again");
    loaded(&mut shell);
    assert!(read(&rules).contains("The draft survives a deleted file."));
    assert!(!shell.library_dirty());
}

fn duplicate_wolf(package: &std::path::Path) -> String {
    let before = read(package.join("Creatures/Cinder Wolf.md"));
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
            shell.click("Markdown");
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
            assert_eq!(shell.drawn_in(first), "Separate");
            assert_eq!(shell.drawn_in(second), "Separate");
            shell.expect_words("Creatures/Cinder Wolf copy.md");
            let help = shell
                .text_bounds(|s| s == "Bridge Ambush keeps Cinder Wolf.md.")
                .unwrap();
            assert!(
                editor.bottom() <= first.top()
                    && first.bottom() <= help.top()
                    && help.bottom() <= second.top()
            );
            let manifest = package_folder(shell).join("Package.md");
            let damaged = "---\nsplat_kind: package\nlicense: [CC\n---\nOur own words.\n";
            std::fs::write(manifest, damaged).unwrap();
            reload(shell);
            scope(shell, "Ashen Marches");
            if shell.has_target("Section") {
                let about = format!("{} About Ashen Marches", crate::gui::icons::ERROR);
                shell.click("Section");
                shell.click(Query::menu(&about));
            } else {
                shell.click("id:library-about");
            }
            shell.expect_unclipped("Replace with a basic Package.md");
            shell.expect_contains("It removes “license”.");
            let name = shell.target_starting("Cinder Wolf · ");
            let row = shell.expect_unclipped(&name);
            crate::gui::pages::reader::tests::rest_pointer(shell, row.center());
            let menu = shell.expect_unclipped(&format!("More actions for {name}"));
            let (shown, bounds) = shell
                .drawn_words()
                .into_iter()
                .find(|(words, at)| row.contains(&at.center()) && words.starts_with("Same entry"))
                .expect("the duplicate warning and the facts that fit");
            assert!(bounds.right() <= menu.left(), "menu covers {shown}");
            let complete = shown.trim_end_matches('…');
            let facts =
                "Same entry in two files · Creature · CR 1 · AC 13 · Max HP 22 · Beast · Medium";
            let rest = facts
                .strip_prefix(complete)
                .expect("the same facts in order");
            assert!(rest.is_empty() || rest.starts_with(" · "), "{shown}");
            shell.capture_layout("package-about__05-manifest-cannot-be-read");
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
    assert!(wider && taller);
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
            >= 2
    );
    shell.capture("package-duplicate-id__01-duplicate-package-library-list__1200x800");
    shell.update_app(|app| app.check_files());
    shell.expect_index();
    loaded(&mut shell);
    open_row(&mut shell, "Cinder Wolf · ");
    shell.click("Markdown");
    assert!(shell.library_source_open());
    shell.capture("package-duplicate-id__02-duplicate-original-editor__1200x800");
    let original = package.join("Creatures/Cinder Wolf.md");
    let copy = package.join("Creatures/Cinder Wolf copy.md");
    let original_id = crate::content_workspace::note_id(&before);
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
    assert_eq!(rows, vec![crate::library::SAME_ENTRY; 2]);
    assert!(!shell.has_text(|text| text.contains("These two files claim to be the same entry")));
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
        reader_shows(&mut shell, "These two files claim to be the same entry.")
            && shell.bounds(separate_copy).is_some()
            && shell.bounds(separate_original).is_some(),
        "the copy's reader lays out the duplicate warning and both choices: {:?}",
        names_starting("Make")
    );
    shell.capture("package-duplicate-id__04-duplicate-copy-reader__1200x800");
    shell.click(separate_copy);
    loaded(&mut shell);
    shell.expect_target("Undo separate entry", "missing action");
    shell.expect_unclipped(Query::under(
        "window-results",
        "Cinder Wolf copy.md is now a separate entry.",
    ));
    let note_id = |path: &std::path::Path| crate::content_workspace::note_id(&read(path));
    assert_eq!(note_id(&original), original_id);
    assert_ne!(note_id(&copy), original_id);
    shell.capture("package-duplicate-id__05-duplicate-copy-new-identity__1200x800");
    let more = shell.expect_bounds("id:library-more", "the actions that do not fit");
    let read = shell.expect_bounds("Read", "the mode");
    assert!((more.center().y - read.center().y).abs() < gpui::px(2.));
    open_paused_encounter(&mut shell);
    assert!(marked(&mut shell).is_empty());
    let hp = shell.update(|root, _, _| {
        let rows = root
            .app
            .encounters
            .roster_lines(&root.ctx, None)
            .into_iter();
        rows.filter(|row| row.name.contains("Cinder Wolf"))
            .map(|row| row.facts.into_iter().map(|fact| fact.0).collect())
            .collect::<Vec<String>>()
    });
    assert!(hp.len() == 2 && hp.iter().all(|row| row.contains("HP\u{a0}22")));
    shell.capture("package-duplicate-id__07-repaired-encounter-keeps-original-wolves__1200x800");
}

fn open_paused_encounter(shell: &mut Shell) {
    shell.click("id:nav-Encounters");
    assert!(
        shell.read_app(|app| !app.lookup.busy()
            && app.encounters.is_read()
            && !app.encounters.busy()),
        "the campaign and its encounters are read"
    );
    if shell.encounter_editor_open() {
        shell.click("id:encounter-back");
    }
    let edit = crate::gui::kit::probe::unique_name(|name| {
        name.starts_with("id:edit:") && name.contains("Encounter Runs")
    })
    .expect("the paused run's Edit");
    shell.click(&edit);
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
    let path = package_folder(&mut shell).join("Creatures/Cinder Wolf.md");
    let before = read(&path);
    let changed = before
        .replace("max_hp: {value: 22}", "max_hp: {value: 28}")
        .replace(
            "hit_points_text: '22 (4d8 + 4)'",
            "hit_points_text: '28 (4d8 + 10)'",
        )
        .replace("HP 22 (4d8 + 4)", "HP 28 (4d8 + 10)")
        .replace("Bite.", "Cinder Bite.");
    std::fs::write(&path, &changed).unwrap();
    shell.focus_window_again();
    loaded(&mut shell);
    assert!(reader_shows(&mut shell, "Cinder Bite"));
    // The line says what was rolled, by its own name.
    shell.expect_unclipped(&original);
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
    scope(&mut shell, "Ashen Marches");
    let valid = read(&path);
    // Leave a caret in the valid entry, then give another file the editor.
    shell.click("Markdown");
    shell.press("ctrl-end");
    assert_eq!(caret(&mut shell), valid.len());
    shell.click("Read");
    search(&mut shell, "Ashfall");
    shell.expect_library_entry("Ashfall");
    shell.click_through(&["Markdown", "Read"]);
    search(&mut shell, "Cinder Wolf");
    open_row(&mut shell, "Cinder Wolf · ");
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
    let fault = broken.find("splat_kind: [").unwrap();
    let editor = shell.expect_bounds("Markdown editor", "the editor");
    let save = shell.expect_bounds("id:library-save", "the Save button");
    let problem = shell
        .text_bounds(|line| line.contains("Line 4 opens a list"))
        .expect("the YAML correction");
    assert!(save.bottom() <= problem.top() && problem.bottom() <= editor.top());
    let place = shell.update(move |root, _, cx| {
        let (_, handle) = root.pages.library.editor.as_ref().expect("the editor");
        handle.bounds_at(fault, cx)
    });
    assert!(place.is_some_and(|place| editor.contains(&place.center())));
    shell.capture("package-file-changed__07-package-yaml-repair-editor__1200x800");
    assert!(
        reader_shows(&mut shell, "splat_kind: rule"),
        "the first correction gives a valid kind"
    );
    assert!(!reader_shows(&mut shell, "Add ] at its end."));
    shell.type_text("repair ");
    let unsent = broken.replacen("splat_kind: [", "repair splat_kind: [", 1);
    assert_eq!(shell.library_draft(), unsent);
    shell.press("ctrl-a");
    shell.insert_text(&valid);
    shell.press("ctrl-home");
    assert_eq!(caret(&mut shell), 0);
    assert!(
        !reader_shows(&mut shell, "Line 4 opens a list")
            && reader_shows(&mut shell, "Ashen Marches · Cannot be read"),
        "no line fault; the owner line still says the file cannot be read"
    );
    assert_eq!(read(&path), broken);
    shell.capture("package-file-changed__16-repair-draft-parses__1200x800");
    shell.click("id:library-save");
    loaded(&mut shell);
    assert_eq!(caret(&mut shell), 0, "Save keeps the repair caret");
    shell.click("Markdown editor");
    shell.press("ctrl-z");
    assert_eq!(shell.library_draft(), unsent);
    assert_eq!(read(&path), valid);
    shell.press("ctrl-shift-z");
    assert_eq!(shell.library_draft(), valid);
    shell.click("Read");
    assert_eq!(read(&path), valid);
    assert!(
        reader_shows(&mut shell, "Cinder Bite")
            && reader_shows(&mut shell, "Ashen Marches · Chosen for this campaign"),
        "the repaired entry is read"
    );
    shell.capture("package-file-changed__09-package-yaml-repaired__1200x800");
    std::fs::write(&path, &broken).unwrap();
    shell.focus_window_again();
    open_paused_encounter(&mut shell);
    assert!(shown(&mut shell, "Cinder Wolf.md cannot be read (line 4)"));
    assert!(!shell.has_target("Replacement creature"));
    shell.capture("package-file-changed__10-invalid-package-in-encounter__1200x800");
    shell.click("id:roster-repair:actor_wolf_1");
    loaded(&mut shell);
    assert!(shell.library_source_open());
    assert!(reader_shows(&mut shell, "Line 4 opens a list"));
    shell.capture("package-file-changed__12-invalid-package-opened-for-repair__1200x800");
}

#[test]
fn library_navigation() {
    let mut shell = Shell::new("library-navigation", Seed::Campaign);
    let path = package_folder(&mut shell).join("Rules/Ash Exposure.md");
    let text = read(&path);
    let target_path = "Notes/Captain Varra.md";
    let target_text = read(shell.campaign().path.join(target_path));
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
        read(&spell)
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
    outside::create(&copy_path, copy).unwrap();
    let text = read(&path);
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
    let private = "Inspect Campaign · Spells/Ashfall.md";
    let book = "Inspect Package · Ashen Marches · Spells/Ashfall.md";
    shell.expect_unclipped(Query::link(private));
    shell.expect_unclipped(Query::link(book));
    shell.capture_step("library-navigation__duplicate-link");
    let (offset, room) = shell.read(|root| {
        let scroll = &root.pages.library.scroll;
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
        shell.read(|root| root.pages.library.scroll.offset().y),
        offset
    );
    shell.click(Query::link(private));
    assert_eq!(
        shell.read_app(|app| app.library.open_file()),
        Some(copy_path.clone())
    );
    shell.expect_contains("These two files claim to be the same entry.");
    shell.press("alt-left");
    shell.expect_library_entry("Ash Exposure");
    open_row(&mut shell, "Ashfall · ");
    shell.expect_library_entry("Ashfall");
    let position = |shell: &mut Shell| shell.read(|root| root.pages.library.scroll.offset().y);
    shell.click("Markdown");
    shell.press("ctrl-end");
    let end = caret(&mut shell);
    shell.click("Read");
    let before = position(&mut shell);
    let own = shell.expect_bounds(
        Query::link("Down to the embers"),
        "the link to the spell's own heading",
    );
    shell.click_at(own.center());
    let down = shell.read(|root| root.pages.library.scroll.offset().y);
    assert_eq!(
        (open_name(&mut shell).as_deref(), down < gpui::px(-200.0)),
        (Some("Ashfall"), true),
        "a link to its own heading jumps in a file whose id and path a copy has: {down:?}"
    );
    // Reading on changes this visit, so one Back must still cross the link.
    let body = shell.read(|root| root.pages.library.scroll.bounds().center());
    let lines = gpui::ScrollDelta::Lines(gpui::point(0., -2.));
    shell.scroll(body, lines, Default::default());
    assert!(position(&mut shell) < down);
    shell.click("Markdown");
    shell.press("ctrl-home");
    let start = caret(&mut shell);
    assert!(start < end);
    shell.click("Read");
    let down = position(&mut shell);
    assert!(down < before);
    for (step, offset, at) in [("alt-left", before, end), ("alt-right", down, start)] {
        shell.press(step);
        shell.expect_entry_after("Ashfall", "a jump within a file is a visit");
        assert_eq!(position(&mut shell), offset, "{step}");
        shell.click("Markdown");
        assert_eq!(caret(&mut shell), at, "{step}");
        shell.click("Read");
    }
    // Moving inside the open file keeps its unsaved words and its typing Undo.
    shell.click("Markdown");
    shell.press("ctrl-end");
    shell.insert_text("A watch at dusk.");
    let edited = shell.library_draft();
    assert!(edited.ends_with("A watch at dusk."));
    shell.click("Read");
    shell.press("alt-left");
    assert_eq!(position(&mut shell), before, "Back with an unsaved edit");
    shell.press("alt-right");
    assert_eq!(position(&mut shell), down, "Forward with an unsaved edit");
    shell.click("Markdown");
    assert_eq!(shell.library_draft(), edited);
    assert_eq!(caret(&mut shell), edited.len());
    shell.press("ctrl-z");
    assert_eq!(shell.library_draft(), spell_text);
    shell.click("Read");
    open_row(&mut shell, "Ash Exposure · ");
    let top = |shell: &mut Shell| {
        shell.update(|root, _, _| root.pages.library.scroll.set_offset(Default::default()));
    };
    top(&mut shell);
    std::fs::remove_file(&copy_path).unwrap();
    reload(&mut shell);
    let heading_shown = |shell: &mut Shell, heading: &str| {
        let column = shell.read(|root| root.pages.library.scroll.bounds());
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
            shell.read(|root| root.pages.library.scroll.offset().y) < gpui::px(-200.0)
                && heading_shown(&mut shell, heading),
            "a link that opens its entry jumps to the heading {heading}"
        );
        shell.press("alt-left");
        assert_eq!(position(&mut shell), gpui::px(0.), "Back restores the rule");
        shell.press("alt-left");
        shell.expect_library_entry("Ashfall");
        assert_eq!(
            position(&mut shell),
            down,
            "the first visit keeps its own scroll"
        );
        shell.press("alt-right alt-right");
        shell.expect_library_entry("Ashfall");
        assert!(
            heading_shown(&mut shell, heading),
            "Forward restores {heading}"
        );
        shell.press("alt-left");
        top(&mut shell);
        shell.expect_library_entry("Ash Exposure");
    }
    shell.press("alt-right");
    shell.expect_library_entry("Ashfall");
    open_row(&mut shell, "Ash Exposure · ");
    shell.screen_reader();
    shell.right_click("Go back");
    shell.capture_step("library-navigation__02-visits-to-the-spell");
    for heading in ["Recovery", "Embers"] {
        let source = format!("{heading} · Ashen Marches · Spells");
        shell.expect_words(&source);
        shell.accessible("MenuItem", &format!("Ashfall · Library. {source}"));
    }
    shell.press("escape");
    shell.resize(960., 640.);
    shell.right_click("Go back");
    shell.capture_step("library-navigation__02-visits-to-the-spell");
    for heading in ["Recovery", "Embers"] {
        let source = format!("{heading} · Ashen Marches · Spells");
        assert!(shell.drawn_words().iter().any(|(line, _)| line == &source));
    }
    shell.press("escape");
    shell.resize(1200., 800.);
    search(&mut shell, "ash exposure");
    shell.click(Query::link("Watch by id"));
    shell.expect_library_entry("Ashfall");
    assert_eq!(
        shell.library_search(),
        "ash exposure",
        "a link keeps the search"
    );
    shell.expect_words("Outside these results: Ashfall");
    search(&mut shell, "");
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
    let north = "Guide · Package · Book · north/Guide.md";
    let south = "Guide · Package · Book · south/Guide.md";
    assert!(shell.has_target(north), "the north file is distinct");
    shell.press("escape");
    assert!(!shell.has_target(north), "Escape closes the choices");
    ask(&mut shell);
    shell.click_through(&["Markdown", "Read"]);
    assert!(!shell.has_target(north), "editing closes the choices");
    ask(&mut shell);
    open_row(&mut shell, "Ash Exposure · ");
    assert!(!shell.has_target(north));
    open_row(&mut shell, "Routes · ");
    // Library has read an edit. The same change is still on its way from Lookup.
    let folder = package_folder(&mut shell);
    let routes = folder.join("Routes.md");
    let first = std::fs::read_to_string(&routes).unwrap() + "\nBy land.\n";
    std::fs::write(&routes, &first).unwrap();
    shell.update_app(|app| {
        app.lookup.hold_reads = true;
        app.folder_changed(&folder);
    });
    assert!(shell.update_app(|app| app.lookup.wait_for_load()));
    shell.expect_words("By land.");
    ask(&mut shell);
    assert!(shell.has_target(north) && shell.has_target(south));
    shell.update_app(|app| app.lookup.hold_reads = false);
    assert!(
        shell.has_target(north) && shell.has_target(south),
        "the same choices stay open"
    );
    shell.click(south);
    assert!(heading_shown(&mut shell, "Travel"));
    shell.press("alt-left");
    shell.expect_entry_after("Routes", "Back restores the link source");
    let edit = |shell: &mut Shell, words: &str| {
        std::fs::write(&routes, read(&routes) + words).unwrap();
        shell.update_app(|app| {
            app.lookup.hold_reads = true;
            app.folder_changed(&folder);
        });
        assert!(shell.update_app(|app| app.lookup.wait_for_load()));
    };
    // A broken picture index does not change which Guide a link can open.
    let art = folder.join("Art Index.md");
    let pictures = read(&art);
    let has_issue = |shell: &mut Shell, message: &str| {
        shell.read_app(|app| {
            app.library
                .loaded
                .as_ref()
                .unwrap()
                .issues(app.lookup.index().as_ref())
                .rows
                .iter()
                .any(|issue| issue.words.contains(message))
        })
    };
    let art_error = |shell: &mut Shell| has_issue(shell, "Art Index.md: no JSON block");
    std::fs::write(&art, "No pictures yet.").unwrap();
    // Encounters normally gets its first notice from Lookup. Let it read
    // the change now so the folder count below measures only repeat reads.
    let edit_with_campaign = |shell: &mut Shell, words| {
        edit(shell, words);
        shell.update_app(|app| app.encounters.refresh_content(&app.campaigns, None));
        assert!(shell.read_app(|app| app.encounters.is_read() && !app.encounters.busy()));
    };
    edit_with_campaign(&mut shell, "\nBy cart.\n");
    shell.expect_words("By cart.");
    assert!(art_error(&mut shell));
    ask(&mut shell);
    assert!(shell.has_target(north) && shell.has_target(south));
    let generation = shell.index_generation();
    let reads = crate::content::work::reads_in(&folder, || {
        shell.update_app(|app| app.lookup.hold_reads = false);
    });
    shell.expect_index();
    assert_ne!(shell.index_generation(), generation);
    assert!(art_error(&mut shell));
    assert_eq!(
        (
            reads.folders,
            shell.has_target(north),
            shell.has_target(south)
        ),
        (0, true, true),
        "package notes already read despite the art error: {reads:?}"
    );
    shell.press("escape");
    std::fs::write(&art, pictures).unwrap();
    // Lookup alone notices the next change.
    std::fs::write(&routes, first + "\nBy sea.\n").unwrap();
    shell.reload_index(None);
    shell.expect_words("By sea.");
    assert!(!art_error(&mut shell));
    shell.click(Query::link("Storm at the ford"));
    assert_eq!(
        shell
            .read_app(|app| app.timeline_page.selected.clone())
            .as_deref(),
        Some("t-storm"),
        "the event link selects its event"
    );
    shell.press("alt-left");
    shell.click(Query::link("Lost event"));
    assert!(shell.read_app(|app| app.page == Page::Library));
    ask(&mut shell);
    shell.click(south);
    let travel = position(&mut shell);
    assert!(travel < px(-200.) && heading_shown(&mut shell, "Travel"));
    for campaign in [crate::fixtures::QUIET_CAMPAIGN, crate::fixtures::CAMPAIGN] {
        shell.click("id:active-campaign");
        shell.click(Query::menu(campaign));
        assert_eq!(shell.campaign().name, campaign);
    }
    shell.expect_library_entry("Guide");
    assert_eq!(
        position(&mut shell),
        travel,
        "the last passage in this campaign"
    );
    assert!(heading_shown(&mut shell, "Travel"));
    shell.capture("library-navigation__02-after-campaign-switch__1200x800");

    // The same packages also work with no campaign open.
    let campaign = shell.campaign().id;
    shell.update_app(|app| app.campaigns.choose(None));
    assert!(shell.read_app(|app| app.campaigns.active_id().is_none()));
    search(&mut shell, "Routes");
    open_row(&mut shell, "Routes · ");
    edit(&mut shell, "\nBy rail.\n");
    shell.expect_words("By rail.");
    ask(&mut shell);
    assert!(shell.has_target(north) && shell.has_target(south));
    let before = shell.index_generation();
    let first = crate::content::work::reads_in(&folder, || {
        shell.update_app(|app| app.lookup.hold_reads = false);
    });
    shell.expect_index();
    assert_ne!(shell.index_generation(), before);
    let kept = shell.has_target(north) && shell.has_target(south);
    shell.capture("library-navigation__03-without-campaign__1200x800");
    shell.press("escape");

    // Leave the Library reply waiting until after Lookup reports the edit.
    let queued = |shell: &mut Shell, words| {
        shell.show_page(Page::Settings);
        let before = shell.index_generation();
        edit(shell, words);
        shell.update(|root, _, _| {
            let app = &mut root.app;
            app.library.reload(&root.ctx, &app.campaigns);
            app.library.wait_for_load();
            app.lookup.hold_reads = false;
        });
        shell.expect_index();
        assert_ne!(shell.index_generation(), before);
        assert!(shell.read_app(|app| app.library.loading()));
    };
    queued(&mut shell, "\nBy air.\n");
    let pending = crate::content::work::reads_in(&folder, || shell.show_page(Page::Library));
    shell.expect_words("By air.");
    // A second edit makes the queued answer too old.
    queued(&mut shell, "\nBy road.\n");
    std::fs::write(&routes, read(&routes) + "\nBy boat.\n").unwrap();
    shell.reload_index(None);
    shell.show_page(Page::Library);
    shell.expect_words("By boat.");
    assert_eq!(
        (first.folders, pending.folders, kept),
        (0, 0, true),
        "same package choices: {first:?}, {pending:?}"
    );

    // One package is offline while the DM edits a different one.
    let hill = shell.home().join("Hill");
    let away = shell.home().join("Away");
    let module = crate::library::create_module(&hill, "Hill country", "hill").unwrap();
    shell.update_app(|app| app.campaigns.register_module(module).unwrap());
    let missing = |shell: &mut Shell| has_issue(shell, "Hill country:");
    assert!(!missing(&mut shell));
    std::fs::rename(&hill, &away).unwrap();
    queued(&mut shell, "\nBy sledge.\n");
    let waiting = crate::content::work::reads_in(&folder, || shell.show_page(Page::Library));
    shell.expect_words("By sledge.");
    assert!(missing(&mut shell));
    std::fs::rename(&away, &hill).unwrap();
    shell.reload_index(None);
    assert!(!missing(&mut shell), "the package returned");

    shell.update_app(|app| app.campaigns.choose(Some(campaign)));
    assert_eq!(shell.campaign().id, campaign);
    shell.show_page(Page::Library);
    search(&mut shell, "Routes");
    open_row(&mut shell, "Routes · ");
    std::fs::rename(&hill, &away).unwrap();
    edit_with_campaign(&mut shell, "\nOn foot.\n");
    shell.expect_words("On foot.");
    assert!(missing(&mut shell));
    ask(&mut shell);
    assert!(shell.has_target(north) && shell.has_target(south));
    let before = shell.index_generation();
    let current = crate::content::work::reads_in(&folder, || {
        shell.update_app(|app| app.lookup.hold_reads = false);
    });
    shell.expect_index();
    assert_ne!(shell.index_generation(), before);
    assert!(missing(&mut shell));
    assert_eq!(
        (
            waiting.folders,
            current.folders,
            shell.has_target(north),
            shell.has_target(south)
        ),
        (0, 0, true, true),
        "same missing package: {waiting:?}, {current:?}"
    );

    // Library already has a third Guide when the link opens against the old index.
    // The full notice confirms that read. It changes what the link can mean.
    shell.press("escape");
    let root = shell.campaign().path;
    let extra = root.join("Guide.md");
    let guide = || crate::library::note_text("Guide", "rule", None);
    std::fs::write(&extra, guide()).unwrap();
    shell.update_app(|app| {
        app.lookup.hold_reads = true;
        app.folder_changed(&root);
    });
    assert!(shell.update_app(|app| app.lookup.wait_for_load()));
    assert_eq!(shell.library_text("Guide.md"), read(&extra));
    let third = "Guide · Campaign";
    ask(&mut shell);
    assert!(shell.has_target(north) && shell.has_target(south) && !shell.has_target(third));
    shell.update_app(|app| app.lookup.hold_reads = false);
    let closed = |shell: &mut Shell| shell.read_app(|app| app.library.link_choices.is_none());
    assert!(closed(&mut shell), "Lookup added a third match");
    ask(&mut shell);
    assert!(shell.has_target(north) && shell.has_target(south) && shell.has_target(third));

    // A different ID at the same path, a missing match and a new link in the same reader.
    let replacement = guide();
    let id = |text: &str| crate::content_workspace::note_id(text).unwrap();
    assert_ne!(id(&read(&extra)), id(&replacement));
    std::fs::write(&extra, replacement).unwrap();
    shell.reload_index(None);
    assert!(closed(&mut shell), "the new Guide has another ID");
    ask(&mut shell);
    assert!(shell.has_target(third));
    std::fs::remove_file(&extra).unwrap();
    shell.reload_index(None);
    assert!(closed(&mut shell), "the third match went away");
    ask(&mut shell);
    assert!(shell.has_target(north) && shell.has_target(south) && !shell.has_target(third));
    let original = read(&routes);
    let changed = original.replace("Guide#Travel", "Guide");
    assert_ne!(changed, original);
    std::fs::write(&routes, &changed).unwrap();
    reload(&mut shell);
    assert_eq!(shell.library_draft(), changed);
    assert!(closed(&mut shell), "the link no longer asks for Travel");
    // The same destinations can belong to a different link. Only the last press
    // asks for the Travel heading.
    std::fs::write(&routes, format!("{original}\n[[Guide|Choose book]]\n")).unwrap();
    reload(&mut shell);
    ask(&mut shell);
    assert!(shell.has_target(north) && shell.has_target(south));
    shell.update_app(|app| app.campaigns.choose(None));
    assert!(closed(&mut shell), "the choice belonged to the campaign");
    shell.update_app(|app| app.campaigns.choose(Some(campaign)));
    shell.show_page(Page::Library);
    search(&mut shell, "Routes");
    open_row(&mut shell, "Routes · ");

    // Undo a World move with Library visible. The missing folder requires
    // verification even when Library has already read both paths.
    let old = "Rook Vale.md";
    let new = "Rook Ambry.md";
    let rook = shell.world_entry(new, "npc", "");
    std::fs::rename(root.join(new), root.join(old)).unwrap();
    shell.reload_index(Some(rook));
    for waiting in [true, false] {
        shell.click("World");
        shell.update_app(|app| app.world_page.press_note(rook));
        shell.click("Rename the file to Rook Ambry.md");
        library(&mut shell);
        shell.expect_library_entry("Routes");
        let before = shell.index_generation();
        shell.update_app(|app| {
            app.lookup.hold_reads = true;
            app.encounters.hold_reads = true;
        });
        shell.press("ctrl-z ctrl-z");
        assert!(shell.update_app(|app| app.lookup.wait_for_load()));
        assert_eq!(shell.library_text(old), read(root.join(old)));
        assert!(missing(&mut shell));
        shell.click(Query::link("Choose book"));
        assert!(shell.has_target(north) && shell.has_target(south));
        ask(&mut shell);
        assert!(shell.has_target(north) && shell.has_target(south));
        // Leave a completed reply for Lookup to check, or let it check the installed one.
        let checked = crate::content::work::reads_in(&folder, || {
            shell.update(|root, _, _| {
                let app = &mut root.app;
                if waiting {
                    app.library.reload(&root.ctx, &app.campaigns);
                    app.library.wait_for_load();
                }
                app.lookup.hold_reads = false;
            });
        });
        shell.expect_index();
        assert_ne!(shell.index_generation(), before);
        assert!(shell.read_app(|app| app.lookup.index().unwrap().at_file(rook, old).is_some()));
        shell.update_app(|app| app.encounters.hold_reads = false);
        assert!(missing(&mut shell));
        assert_eq!(
            (
                checked.folders,
                shell.has_target(north),
                shell.has_target(south)
            ),
            (1 + usize::from(waiting), true, true),
            "verify the World move and keep both choices, waiting={waiting}: {checked:?}"
        );
        if waiting {
            shell.press("escape");
            reload(&mut shell);
            assert!(closed(&mut shell), "a cancelled choice stays closed");
        }
    }
    shell.capture("library-navigation__04-verified-move__1200x800");
    shell.expect_unclipped(north);
    shell.expect_unclipped(south);
    assert_eq!(
        {
            shell.click(north);
            shell.read_app(|app| app.library.open_file())
        },
        Some(shell.home().join("north/Guide.md"))
    );
    assert!(heading_shown(&mut shell, "Travel"));
}

#[test]
fn lookup_links_open_each_library_heading_at_its_own_place() {
    let mut shell = Shell::new("library-lookup-heading", Seed::Campaign);
    shell.show_page(Page::Timeline);
    let path = package_folder(&mut shell).join("Spells/Ashfall.md");
    let filler = "The watch keeps the road clear of ash.\n\n".repeat(40);
    let spell = format!(
        "{}\n\n{filler}## Embers\n\nThe embers glow.\n\n{filler}## Recovery\n\nThe ash settles.\n",
        read(&path)
    );
    std::fs::write(path, spell).unwrap();
    let source = shell.flat_note(
        "NPCs/Ash Warden.md",
        "splat_type: npc",
        "[[Ashfall#Embers|Check embers]]\n\n[[Ashfall#Recovery|Check recovery]]",
    );
    shell.reload_index(Some(source));
    assert!(shell.read_app(|app| app.library.loaded.is_none()));
    let position = |shell: &mut Shell| shell.read(|root| root.pages.library.scroll.offset().y);
    let [embers, recovery] =
        [("Check embers", "Embers"), ("Check recovery", "Recovery")].map(|(link, heading)| {
            crate::gui::pages::lookup::tests::read(&mut shell, "Ash Warden");
            shell.click(Query::link(link));
            shell.expect_entry("Ashfall", "the link opens the package spell");
            shell.expect_words(heading);
            shell.click("id:lookup-open");
            loaded(&mut shell);
            assert!(!shell.lookup_open());
            shell.expect_library_entry("Ashfall");
            shell.expect_words(heading);
            position(&mut shell)
        });
    assert!(recovery < embers && embers < px(-200.));
    shell.click("id:nav-back");
    shell.click("Close Lookup");
    shell.expect_words("Embers");
    assert_eq!(position(&mut shell), embers);
    shell.click("id:nav-forward");
    shell.expect_words("Recovery");
    assert_eq!(position(&mut shell), recovery);
}

#[test]
fn library_link_choices_keep_the_passage() {
    let views = crate::gui::harness::layouts("library-deep-link", Seed::World, |shell| {
        let root = shell.campaign().path;
        for side in ["North", "South"] {
            let rule = crate::library::note_text("Crossing", "rule", None);
            std::fs::write(root.join(format!("{side}.md")), rule).unwrap();
        }
        let guide = crate::library::note_text("Routes", "rule", None);
        // Keep the link deep in the first column when the rule splits in two or three.
        let road = "The road winds up the hill.\n\n";
        let before = road.repeat(120);
        let after = road.repeat(300);
        let text = format!("{guide}\n{before}[[Crossing|Choose crossing]]\n\n{after}");
        std::fs::write(root.join("Routes.md"), text).unwrap();
        shell.reload_index(None);
        library(shell);
        search(shell, "Routes");
        open_row(shell, "Routes · ");
        crate::gui::pages::reader::tests::tab_to(shell, "Choose crossing");
        let position = |shell: &mut Shell| shell.read(|root| root.pages.library.scroll.offset().y);
        let passage = position(shell);
        assert!(
            passage < px(-500.),
            "the link is deep in the rule at {:?}: {passage:?}",
            shell.size()
        );
        shell.press("enter");
        let first =
            shell.read_app(|app| app.library.link_choices.as_ref().unwrap().rows[0].0.clone());
        shell.expect_focus(Query::link(&first));
        for side in ["North", "South"] {
            shell.expect_unclipped(Query::link(&format!("Crossing · Campaign · {side}.md")));
        }
        assert_eq!(position(shell), passage);
        shell.capture_layout("library-deep-link");
        let room = shell.read(|root| root.pages.library.scroll.bounds().size);
        shell.press("escape");
        shell.expect_target("Focus: Choose crossing", "Escape returns to the link");
        assert_eq!(position(shell), passage);
        shell.press("enter enter");
        shell.expect_library_entry("Crossing");
        shell.press("alt-left");
        shell.expect_library_entry("Routes");
        assert_eq!(position(shell), passage, "Back returns to the passage");
        room
    });
    assert!(
        views.narrow.height > views.minimum.height
            && views.desktop.height > views.compact.height
            && views.tall.height > views.desktop.height
            && views.desktop.width > views.narrow.width,
        "{views:?}"
    );
}

#[test]
fn back_from_a_keyboard_link_in_a_library_preview() {
    let mut shell = Shell::new("library-preview-link", Seed::Campaign);
    let path = package_folder(&mut shell).join("Rules/Ash Exposure.md");
    let text = read(&path);
    let filler = "The watch keeps the road clear of ash.\n\n".repeat(40);
    std::fs::write(
        path,
        format!("{text}\n\n[[#Embers|Down to the embers]]\n\n{filler}## Embers\n\nStay clear.\n"),
    )
    .unwrap();
    library(&mut shell);
    search(&mut shell, "Ashfall");
    shell.press("enter");
    shell.expect_library_entry("Ashfall");
    search(&mut shell, "Ash Exposure");
    shell.expect_library_entry("Ash Exposure");
    assert!(shell.read_app(|app| app.library.place().unwrap().preview));
    crate::gui::pages::reader::tests::tab_to(&mut shell, "Down to the embers");
    let position = |shell: &mut Shell| shell.read(|root| root.pages.library.scroll.offset().y);
    let top = position(&mut shell);
    shell.press("enter");
    let embers = position(&mut shell);
    assert!(embers < top - px(200.));
    shell.press("alt-left");
    shell.expect_entry_after("Ash Exposure", "Back returns to the keyboard link");
    assert_eq!(position(&mut shell), top);
    shell.capture("library-preview-link__01-back-to-source__1200x800");
    shell.press("alt-right");
    assert_eq!(position(&mut shell), embers);
    shell.press("alt-left alt-left");
    shell.expect_library_entry("Ashfall");
}

#[test]
fn share_to_package() {
    let mut shell = Shell::new("share-to-package", Seed::Campaign);
    let varra_id = share_orders(&mut shell, false);
    shell.expect_target("Copy 2 entries", "the dependency is copied with it");
    shell.expect_contains("a link by name asks which one to open.");
    shell.capture("share-to-package__01-private-dependency-shared-together__1200x800");
    // The copy goes on from the words that the original has now.
    shell.press("escape");
    let orders = shell.campaign().path.join("Watch Orders.md");
    std::fs::write(&orders, read(&orders) + "\nKeep the gate.\n").unwrap();
    reload(&mut shell);
    // Another id in Campaign.md stops the copy until the DM tries again.
    let file = shell.campaign_file();
    let (campaign, id) = (read(&file), shell.campaign().id.to_string());
    let other = campaign.replace(&id, &uuid::Uuid::new_v4().to_string());
    std::fs::write(&file, other).unwrap();
    reader_action(&mut shell, "Copy to…");
    wait_for_copy_dialog(&mut shell);
    shell.expect_contains("has a different ID from");
    std::fs::write(&file, campaign).unwrap();
    shell.click("id:copy-retry");
    wait_for_copy_plan(&mut shell);
    shell.expect_focus("Copy name");
    shell.replace_in("Folder", "Watch/Captains");
    wait_for_copy_plan(&mut shell);
    shell.click("Review files and fields");
    let copied_id = shell.read_app(|app| {
        let plan = app.copy_dialog.as_ref().unwrap().plan().unwrap();
        crate::content_workspace::note_id(&plan.shared[0].text)
            .unwrap()
            .to_string()
    });
    assert!(shell.has_text(|words| words.contains("splat_requires") && words.contains(&copied_id)));
    scroll_over(&mut shell, "Review files and fields", px(-1600.));
    assert!(shell.has_text(|words| words.contains("Private route across the ford.")));
    shell.capture("share-to-package__02-share-to-new-folder__1200x800");
    shell.click("Copy 2 entries");
    wait_for_copy(&mut shell);
    loaded(&mut shell);
    let package = package_folder(&mut shell);
    let (entries, errors) = splat::content::read_directory(&package).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    let orders = entries.iter().find(|e| e.name == "Watch Orders").unwrap();
    assert!(
        orders.path.starts_with("Watch/Captains/"),
        "{}",
        orders.path
    );
    assert!(orders.body.contains("Keep the gate."));
    shell
        .expect_contains("Copied “Watch Orders”, “Captain Varra” to Ashen Marches/Watch/Captains.");
    shell.capture("share-to-package__03-shared-copy-created__1200x800");
    let outside = "Outside these results: Ashen Marches · Watch Orders";
    assert!(
        shell.drawn_words().iter().any(|(line, _)| line == outside),
        "the notice identifies the copy as well as the visible original"
    );
    scope(&mut shell, "Ashen Marches");
    search(&mut shell, "Watch Orders");
    open_row(&mut shell, "Watch Orders · ");
    shell.expect_library_entry("Watch Orders");
    assert!(
        shell.read_app(|app| app
            .library
            .reading()
            .is_some_and(|open| open.file.1.starts_with("Watch/Captains/"))),
        "the package's copy is open"
    );
    assert!(reader_shows(&mut shell, "Captains/Watch Orders.md"));
    shell.capture("share-to-package__04-shared-entry-ready__1200x800");

    // A package entry that needs an entry of the campaign: copy it, and send the link to the copy.
    let path = package.join("Watch Roster.md");
    let before = crate::library::note_text("Watch Roster", "rule", None);
    let before = requires(&before, &[crate::content_workspace::EntryRef::id(varra_id)]);
    std::fs::write(&path, &before).unwrap();
    reload(&mut shell);
    let open = |shell: &mut Shell, place: &str, name: &str| {
        scope(shell, place);
        search(shell, name);
        open_row(shell, &format!("{name} · "));
        shell.expect_library_entry(name);
    };
    // A copy takes the saved words, so it waits for the draft of the original.
    open(&mut shell, "Made for this campaign", "Captain Varra");
    shell.press("ctrl-e");
    shell.replace_in("id:library-field-Hit Points", "61");
    open(&mut shell, "Ashen Marches", "Watch Roster");
    let copy_varra = "Copy Notes/Captain Varra.md to Ashen Marches";
    let undo_varra = "Undo copy Notes/Captain Varra.md to Ashen Marches/Captain Varra.md";
    shell.click(copy_varra);
    shell.expect_contains("Save or discard the changes to “Captain Varra” first.");
    assert_eq!(read(&path), before);
    open(&mut shell, "Made for this campaign", "Captain Varra");
    shell.click("Discard");
    open(&mut shell, "Ashen Marches", "Watch Roster");
    shell.click(copy_varra);
    loaded(&mut shell);
    let linked = read(&path);
    assert!(!linked.contains(&varra_id.to_string()), "{linked}");
    let copy = package.join("Captain Varra.md");
    let copied = read(&copy);
    std::fs::write(&copy, "Outside words.").unwrap();
    shell.click(undo_varra);
    shell.expect_contains("The copy changed on disk. Keep it, and change the link in Markdown.");
    assert_eq!(read(&copy), "Outside words.");
    assert_eq!(read(&path), linked);
    std::fs::write(&copy, copied).unwrap();
    shell.click(undo_varra);
    loaded(&mut shell);
    assert!(!copy.exists());
    assert_eq!(read(&path), before);

    // Two requirements have the same name. Only the selected ID moves, even
    // when a sync takes the destination between the warning and the press.
    let [east, west] = guard_requirements(&mut shell, "");
    let file = package.join("Gate duty.md");
    let both = read(&file);
    reload(&mut shell);
    open(&mut shell, "Ashen Marches", "Gate duty");
    shell.expect_contains("Copy to Ashen Marches/Guard.md");
    let taken = package.join("Guard.md");
    let occupant = crate::library::note_text("A different guard", "rule", None);
    std::fs::write(&taken, &occupant).unwrap();
    let west_copy = "Copy West/Guard.md to Ashen Marches";
    shell.click(west_copy);
    assert_eq!(read(&file), both);
    shell.expect_contains("Copy to Ashen Marches/Guard 2.md");
    shell.capture_step("share-to-package__guard-retry");
    shell.click(west_copy);
    loaded(&mut shell);
    let second = package.join("Guard 2.md");
    let western = read(&second);
    let replacement = crate::content_workspace::note_id(&western).unwrap();
    assert!(western.contains("West gate.") && western.contains(&west.to_string()));
    let one = read(&file);
    assert_eq!(
        one,
        both.replace(&west.to_string(), &replacement.to_string())
    );
    shell.expect_contains("Copied West/Guard.md to Ashen Marches/Guard 2.md");
    shell.expect_contains("Copy to Ashen Marches/Guard 3.md");
    shell.click("Copy East/Guard.md to Ashen Marches");
    loaded(&mut shell);
    let third = package.join("Guard 3.md");
    let eastern = read(&third);
    let replacement = crate::content_workspace::note_id(&eastern).unwrap();
    assert!(eastern.contains("East gate.") && eastern.contains(&east.to_string()));
    assert_eq!(
        read(&file),
        one.replace(&east.to_string(), &replacement.to_string())
    );
    shell.click("Undo copy East/Guard.md to Ashen Marches/Guard 3.md");
    loaded(&mut shell);
    assert!(!third.exists());
    assert_eq!(read(&second), western);
    assert_eq!(read(&file), one);
    // The later Undo restored the host. A new outside edit must still stop the earlier one.
    let undo_west = "Undo copy West/Guard.md to Ashen Marches/Guard 2.md";
    let changed = format!("{one}\nThe gate stays closed.");
    std::fs::write(&file, &changed).unwrap();
    shell.click(undo_west);
    shell.expect_contains("Gate duty.md changed on disk");
    assert_eq!(read(&file), changed);
    assert_eq!(read(&second), western);
    std::fs::write(&file, &one).unwrap();
    shell.click(undo_west);
    loaded(&mut shell);
    assert!(!second.exists());
    assert_eq!(read(&file), both);
    assert_eq!(read(&taken), occupant);

    // A copy that takes another entry along still knows its own file, and its original.
    let original = shell.campaign().path.join("Watch Orders.md");
    let open_file = |shell: &mut Shell| shell.read_app(|app| app.library.open_file());
    for replaced in [false, true] {
        scope(&mut shell, "Made for this campaign");
        search(&mut shell, "Watch Orders");
        open_row(&mut shell, "Watch Orders · ");
        // A search that stays would open the original by itself.
        search(&mut shell, "");
        assert_eq!(open_file(&mut shell).as_ref(), Some(&original));
        reader_action(&mut shell, "Copy to…");
        wait_for_copy_dialog(&mut shell);
        shell.click_through(&["Destination", "Package · Ashen Marches"]);
        wait_for_copy_plan(&mut shell);
        shell.click("Copy 2 entries");
        wait_for_copy(&mut shell);
        let copy = package.join("Rules/Watch Orders.md");
        assert_eq!(open_file(&mut shell).as_ref(), Some(&copy));
        if replaced {
            let other = crate::library::note_text("Watch Orders", "rule", None);
            std::fs::write(&original, other).unwrap();
            reload(&mut shell);
            shell.click("Show the original");
            shell.expect_contains("Library cannot find this entry in Watch Orders.md.");
            assert_eq!(open_file(&mut shell), Some(copy));
            continue;
        }
        shell.click("Undo copy Watch Orders to Ashen Marches/Rules");
        loaded(&mut shell);
        assert!(!copy.exists() && !package.join("Rules/Captain Varra.md").exists());
        assert_eq!(open_file(&mut shell).as_ref(), Some(&original));
    }

    // A private file and its package namesake are separate requirements. Only the
    // private one comes along. Its own link, not the root, requires the captain.
    let root = shell.campaign().path;
    let private = requires(
        &crate::library::note_text("Patrol", "rule", None),
        &[crate::content_workspace::EntryRef::id(varra_id)],
    );
    let public = crate::library::note_text("Patrol", "rule", None);
    std::fs::write(root.join("Patrol.md"), &private).unwrap();
    std::fs::write(package.join("Patrol.md"), &public).unwrap();
    let patrols = [&private, &public].map(|text| {
        crate::content_workspace::EntryRef::id(crate::content_workspace::note_id(text).unwrap())
    });
    let child = requires(
        &crate::library::note_text("Night duty", "rule", None),
        &patrols,
    );
    std::fs::write(root.join("Night duty.md"), child).unwrap();
    reload(&mut shell);
    open(&mut shell, "Made for this campaign", "Night duty");
    reader_action(&mut shell, "Copy to…");
    wait_for_copy_dialog(&mut shell);
    shell.click_through(&["Destination", "Package · Ashen Marches"]);
    shell.replace_in("Folder", "Duties");
    wait_for_copy_dialog(&mut shell);
    shell.expect_unclipped("Copy 3 entries");
    shell.expect_contains("Will create Ashen Marches/Duties/Patrol.md");
    shell.expect_contains("because Patrol · Campaign/Patrol.md links to it.");
    shell.expect_contains(
        "Also copies Patrol · Campaign/Patrol.md, because Night duty links to it.",
    );
    shell.expect_words("Patrol · Ashen Marches/Patrol.md");
    shell.capture("share-to-package__05-private-chain__1200x800");
    shell.expect_contains("Same name as Patrol · Ashen Marches/Patrol.md.");
    shell.replace_in("Copy name", "Night rounds");
    wait_for_copy_plan(&mut shell);
    shell.expect_contains("Same name as Patrol · Ashen Marches/Patrol.md.");
    shell.expect_contains("a link by name asks which one to open.");
    shell.expect_contains("Links with an id do not change.");
    shell.capture_step("share-to-package__06-new-name-keeps-warning");
    shell.press("escape");

    // The new entry makes an unchosen package requirement available by name.
    let day = requires(
        &crate::library::note_text("Day duty", "rule", None),
        &patrols[1..],
    );
    std::fs::write(root.join("Day duty.md"), day).unwrap();
    reload(&mut shell);
    open(&mut shell, "Made for this campaign", "Day duty");
    reader_action(&mut shell, "Copy to…");
    wait_for_copy_dialog(&mut shell);
    shell.click_through(&["Destination", "Campaign · Hollow Keep"]);
    shell.replace_in("Copy name", "Patrol");
    wait_for_copy_plan(&mut shell);
    shell.expect_contains("a link by name asks which one to open.");
}

fn guard_requirements(shell: &mut Shell, orders: &str) -> [uuid::Uuid; 2] {
    let root = shell.campaign().path;
    let guards = ["East", "West"].map(|side| {
        let text = crate::library::note_text("Guard", "rule", None) + &format!("\n{side} gate.\n");
        outside::create(root.join(format!("{side}/Guard.md")), &text).unwrap();
        crate::content_workspace::note_id(&text).unwrap()
    });
    let rule = requires(
        &crate::library::note_text("Gate duty", "rule", None),
        &guards.map(crate::content_workspace::EntryRef::id),
    );
    std::fs::write(package_folder(shell).join("Gate duty.md"), rule + orders).unwrap();
    shell.reload_index(Some(guards[0]));
    guards
}

#[test]
fn package_dependency_layout() {
    // A pane puts repairs directly below a short rule. Give it enough orders to fill the reader.
    let orders: String = (1..=80)
        .map(|post| format!("\nPost {post} checks the gate at the change of watch.\n"))
        .collect();
    let views = crate::gui::harness::layouts("library-package-links", Seed::Campaign, |shell| {
        guard_requirements(shell, &orders);
        library(shell);
        scope(shell, "Ashen Marches");
        search(shell, "Gate duty");
        open_row(shell, "Gate duty · ");
        for side in ["East", "West"] {
            let label = format!("Copy {side}/Guard.md to Ashen Marches");
            shell.scroll_into_view(&label);
            shell.expect_unclipped(&label);
            shell.expect_contains(&format!("Guard ({side}/Guard.md)"));
        }
        shell.capture_layout("library-package-links");
        shell.read(|root| root.pages.library.scroll.bounds().size)
    });
    assert!(
        views.narrow.height > views.minimum.height
            && views.desktop.height > views.compact.height
            && views.tall.height > views.desktop.height
            && views.desktop.width > views.narrow.width,
        "larger windows leave more room for the rule above the repairs: {views:?}"
    );
}

pub(crate) fn requires(text: &str, entries: &[crate::content_workspace::EntryRef]) -> String {
    let value = serde_yaml_ng::to_value(entries).unwrap();
    splat::content::formats::patch_model(text, &[("splat_requires", Some(value))]).unwrap()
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
        let text = read(&path);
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
    let text = requires(&text, &required);
    std::fs::write(root.join("Watch Orders.md"), text).unwrap();
    library(shell);
    scope(shell, "Made for this campaign");
    search(shell, "Watch Orders");
    open_row(shell, "Watch Orders · ");
    reader_action(shell, "Copy to…");
    wait_for_copy_dialog(shell);
    shell.expect_unclipped("Copy");
    shell.expect_words("Choose a destination first.");
    shell.expect_focus("Destination");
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
            shell.expect_unclipped("Cancel");
            shell.expect_unclipped("Clear changes");
            if shell.size().height >= px(1080.) {
                for name in ["Captain Varra", "Night Watch"] {
                    shell.expect_words(&format!(
                        "Also copies {name}, because Watch Orders links to it."
                    ));
                }
                for file in ["Watch Orders", "Night Watch", "Captain Varra"] {
                    assert!(
                        shell.shows_text(&format!("Will create Ashen Marches/Rules/{file}.md"))
                    );
                }
            }
            shell.replace_in("Copy name", "Orders for the Ford");
            wait_for_copy_plan(shell);
            assert_eq!(field, shell.expect_unclipped("Copy name"));
            // An empty name moves no button, also under the files.
            let refused = |shell: &mut Shell, capture: &str| {
                let buttons = |shell: &mut Shell| {
                    ["Cancel", "Copy 3 entries"].map(|name| shell.expect_unclipped(name).center())
                };
                let before = buttons(shell);
                shell.click("Copy name");
                shell.press("ctrl-a backspace");
                assert!(shell.read_app(|app| app.copy_dialog.as_ref().unwrap().plan().is_none()));
                assert_eq!(buttons(shell), before, "{capture}");
                shell.capture_layout(capture);
                shell.type_text("Orders for the Ford");
                wait_for_copy_plan(shell);
                assert_eq!(buttons(shell), before, "{capture}");
            };
            refused(shell, "copy-review-no-name");
            shell.click("Review files and fields");
            refused(shell, "copy-review-files-no-name");
            shell.capture_layout("copy-review-files");
            let expanded = shell.expect_unclipped("Copy 3 entries");
            (commit.origin.y, field.size.width, expanded.origin.y)
        },
    );
    assert!(views.minimum.0 < views.compact.0 && views.compact.0 <= views.desktop.0);
    assert!(views.compact.2 < views.desktop.2 && views.desktop.2 < views.tall.2);
    let views = views.map(|v| (v.0, v.1));
    assert_eq!(views.desktop, views.narrow, "one reading width");
    assert_eq!(views.desktop, views.tall, "the full review fits");
    assert_eq!(views.tall, views.full_4k, "the form stays at reading width");
}

fn copy_aboleth(shell: &mut Shell) {
    library(shell);
    search(shell, "Aboleth");
    open_row(shell, "Aboleth · ");
    reader_action(shell, "Copy to…");
    wait_for_copy_plan(shell);
}

#[track_caller]
fn wait_for_copy_dialog(shell: &mut Shell) {
    shell.wait_until("the copy dialog", |root| {
        root.app.copy_dialog.as_ref().is_some_and(|d| !d.busy())
    });
}

#[track_caller]
pub(crate) fn wait_for_copy_plan(shell: &mut Shell) {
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
    assert_eq!(
        shell.read_app(|app| app
            .copy_dialog
            .as_ref()
            .map(|dialog| (dialog.name.clone(), dialog.folder.clone()))),
        Some(("Watch Aboleth".to_owned(), "Creatures".to_owned())),
        "a copy starts in the folder of its kind"
    );
    shell.press("escape");
    shell.expect_words("Your copy of “Aboleth” is not made yet. Copy to… goes on with it.");
    reader_action(&mut shell, "Copy to…");
    wait_for_copy_plan(&mut shell);
    assert!(!shell.has_text(|words| words.contains("is not made yet")));
    shell.click("Clear changes");
    shell.expect_no_target("Clear changes", "the fields are as at the start");
    shell.click("Undo clear");
    wait_for_copy_plan(&mut shell);
    assert_eq!(
        shell.read_app(|app| {
            let dialog = app.copy_dialog.as_ref().unwrap();
            (
                dialog.name.clone(),
                dialog.folder.clone(),
                dialog.destination.unwrap().0,
            )
        }),
        ("Watch Aboleth".to_owned(), "Creatures".to_owned(), false),
        "Escape, reopen and Undo clear keep the source’s fields without submitting"
    );
    shell.capture("book-to-package__01-book-copy-to-package__1200x800");
    shell.click("Copy");
    wait_for_copy(&mut shell);
    shell.expect_library_entry("Watch Aboleth");
    assert!(shell.library_source_open());
    let edited = shell.library_draft().replace(
        "| Hit Points | 150 (20d10 + 40) |",
        "| Hit Points | 180 (20d10 + 40) |",
    );
    shell.update_app(move |app| app.library.edit_draft(&edited));
    shell.click("id:library-save");
    loaded(&mut shell);
    shell.click("Read");
    assert!(!shell.library_dirty(), "saved");
    let text = read(package_folder(&mut shell).join("Creatures/Watch Aboleth.md"));
    assert!(text.contains("# Watch Aboleth") && text.contains("| Hit Points | 180 (20d10 + 40) |"));
    assert!(reader_shows(&mut shell, "180 (20d10 + 40)"));
    shell.capture("book-to-package__04-book-creature-changed-in-package__1200x800");

    let (second, id) = same_name_package(&mut shell);
    reader_action(&mut shell, "Copy to…");
    wait_for_copy_plan(&mut shell);
    shell.click("Destination");
    shell.capture("book-to-package__05-same-name-destinations__1200x800");
    shell.press("home down enter");
    wait_for_copy_plan(&mut shell);
    shell.click("Copy");
    wait_for_copy(&mut shell);
    assert!(second.join("Creatures/Watch Aboleth.md").is_file());
    let campaign = crate::content_workspace::CampaignDocument::load(&shell.campaign()).unwrap();
    let choice = campaign
        .selections
        .iter()
        .find(|s| s.package.id == Some(id))
        .unwrap();
    assert_eq!(choice.name.as_deref(), Some("Ashen Marches"));

    shell.click("Show the original");
    let original = shell.read_app(|app| app.library.reading().map(|open| open.file.clone()));
    let first = shell.read_app(|app| app.campaigns.modules()[0].id);
    assert_eq!(
        original,
        Some((
            crate::library::OwnerKey::Package(first),
            "Creatures/Watch Aboleth.md".to_owned()
        ))
    );
    reader_action(&mut shell, "Copy to…");
    wait_for_copy_dialog(&mut shell);
    shell.type_text("River Watch");
    let hollow = shell.read_app(|app| {
        app.campaigns
            .all()
            .iter()
            .find(|c| c.name == "Hollow Keep")
            .unwrap()
            .path
            .clone()
    });
    std::fs::write(hollow.join("River Watch.md"), "A note in Hollow Keep.").unwrap();
    shell.click_through(&["Destination", "Campaign · Hollow Keep"]);
    wait_for_copy_plan(&mut shell);
    shell.expect_contains("a link by name asks which one to open.");
    let moved = hollow.with_extension("moved");
    std::fs::rename(&hollow, &moved).unwrap();
    std::fs::create_dir(&hollow).unwrap();
    shell.click("Copy");
    assert!(std::fs::read_dir(&hollow).unwrap().next().is_none());
    assert!(shell.has_text(|line| line.contains("Cannot find Campaign.md")));
    std::fs::remove_dir(&hollow).unwrap();
    std::fs::rename(&moved, &hollow).unwrap();
    shell.click("id:copy-retry");
    wait_for_copy_plan(&mut shell);
    shell.click("Copy");
    wait_for_copy(&mut shell);
    shell.expect_words(
        "Copied “River Watch” to Hollow Keep/Creatures. Open Hollow Keep to edit it.",
    );
    assert!(hollow.join("Creatures/River Watch.md").is_file());
    let still = shell.read_app(|app| app.library.reading().map(|open| open.file.clone()));
    assert_eq!(
        still, original,
        "another campaign’s copy leaves the original open"
    );
    assert_eq!(shell.campaign().name, crate::fixtures::CAMPAIGN);
    shell.capture("book-to-package__06-copy-other-campaign__1200x800");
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
        shell.click("Cancel");
    }
    shell.update_and_notify(|root| root.checkpoint());
    let ashfall = root.join("Spells/Ashfall.md");
    std::fs::write(&ashfall, read(&ashfall) + "\nThe ash glows.\n").unwrap();
    let mut shell = shell.restart("paused-copies", Exit::Crash);
    shell.press("escape");
    let path = root.join("Rules/Ash Exposure.md");
    std::fs::rename(&path, root.join("Moved.md")).unwrap();
    let menu = "id:rail-saved-drafts-trigger";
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
                .read_app(|app| app.copy_dialog.as_ref().map(|d| d.name.clone()))
                .as_deref(),
            Some(copy),
            "resume the selected copy"
        );
        if copy == "First copy" {
            wait_for_copy_dialog(&mut shell);
            shell.click_through(&["Clear changes", "Undo clear"]);
            assert_eq!(
                shell.read_app(|app| app.copy_dialog.as_ref().unwrap().name.clone()),
                copy
            );
        }
        shell.press("escape");
        let made = shell.campaign().path.join(file);
        assert!(!made.with_file_name(format!("{copy}.md")).exists());
    }

    // A copy made beside an unsaved draft opens, and the draft waits for its entry.
    library(&mut shell);
    shell.replace_in("id:library-search", "Ashfall");
    shell.click_starting("Ashfall · ");
    shell.click("Markdown");
    let draft = format!("{}\nThe ash is warm.", shell.library_draft());
    shell.update_and_notify(|root| root.app.library.edit_draft(&draft));
    shell.click(menu);
    shell.click_starting("Copy · ashen-marches/Spells/Ashfall.md → Campaign");
    wait_for_copy_plan(&mut shell);
    shell.click("Copy");
    wait_for_copy(&mut shell);
    shell.expect_contains("Copied “Second copy” to The Emberfall Marches/Spells.");
    shell.expect_library_entry("Second copy");
    shell.click("Show the original");
    shell.expect_library_entry("Ashfall");
    assert_eq!(shell.library_draft(), draft);
    let made = read(shell.campaign().path.join("Spells/Second copy.md"));
    assert!(made.contains("The ash glows."), "the original as it is now");

    // A package that left Splat keeps its files. A copy of one opens, with no original to show.
    shell.update_and_notify(|root| root.app.library.save());
    assert!(!shell.library_dirty());
    std::fs::rename(root.join("Moved.md"), &path).unwrap();
    shell.update_app(|app| {
        let module = app.campaigns.modules()[0].clone();
        app.campaigns.unregister_module(&module).unwrap();
    });
    loaded(&mut shell);
    shell.click(menu);
    shell.click_starting("Copy · ashen-marches/Rules/Ash Exposure.md → Campaign");
    wait_for_copy_plan(&mut shell);
    shell.click("Copy");
    wait_for_copy(&mut shell);
    shell.expect_library_entry("First copy");
    assert!(shell.library_source_open(), "the copy opens, ready to edit");
    shell.expect_no_target("Show the original", "the Library does not have it");
}

#[test]
fn a_waiting_source_can_be_copied_and_retired_while_another_is_open() {
    let mut shell = Shell::new("waiting-source", Seed::Campaign);
    library(&mut shell);
    shell.replace_in("id:library-search", "Ash Exposure");
    shell.click_starting("Ash Exposure · ");
    shell.click("Markdown");
    let draft = format!("{}\nThe road is closed.", shell.library_draft());
    shell.update_and_notify(|root| {
        root.app.library.edit_draft(&draft);
        root.checkpoint();
    });
    // Before the Library is read, the rail leads to the draft that it takes back.
    shell.show_page(Page::Timeline);
    let mut shell = shell.restart("waiting-source", Exit::Crash);
    assert!(shell.read_app(|app| app.library.loaded.is_none()));
    shell.open_draft("Ashen Marches · Rules/Ash Exposure.md · Library");
    assert_eq!(shell.page(), Page::Library);
    loaded(&mut shell);
    assert_eq!(shell.library_draft(), draft);
    let module = shell.update_app(|app| {
        let module = app.campaigns.modules()[0].clone();
        app.campaigns.unregister_module(&module).unwrap();
        module
    });
    let mut shell = shell.restart("waiting-source", Exit::Crash);
    library(&mut shell);
    shell.replace_in("id:library-search", "Captain Varra");
    shell.click_starting("Captain Varra · ");
    shell.click("Markdown");
    shell.update_and_notify(|root| {
        root.app.library.edit_draft("A second edit");
        root.checkpoint();
    });
    // Both wait after a restart: the row that the DM presses is the one that opens.
    shell.show_page(Page::Timeline);
    shell.update_app(|app| app.campaigns.register_module(module.clone()).unwrap());
    let mut shell = shell.restart("waiting-source", Exit::Crash);
    shell.click("2 drafts");
    shell.click_starting("Campaign · ");
    loaded(&mut shell);
    assert_eq!(shell.library_draft(), "A second edit");
    shell.update_app(|app| app.campaigns.unregister_module(&module).unwrap());
    shell.click("id:rail-saved-drafts-trigger");
    shell.click("Review Ashen Marches · Rules/Ash Exposure.md · Library");
    shell.click("Copy draft");
    shell.expect_clipboard(&draft, "copy the exact missing source");
    shell.click("Discard draft");
    shell.click_starting("Undo discard of Ashen Marches");
    assert_eq!(shell.library_draft(), "A second edit");
    shell.update_and_notify(|root| {
        root.app.library.discard();
        root.checkpoint();
    });
    shell.click("id:rail-saved-drafts-trigger");
    shell.expect_target(
        "Review Ashen Marches · Rules/Ash Exposure.md · Library",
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
    shell.click_through(&["Destination", "Package · Ashen Marches"]);
    wait_for_copy_plan(&mut shell);
    shell.click("Folder");
    shell.press("ctrl-a backspace");
    shell.replace_in("Copy name", "River Watch");
    wait_for_copy_plan(&mut shell);
    let manifest = shell.campaign().path.join("Campaign.md");
    let campaign = std::fs::read(&manifest).unwrap();
    let file = package_folder(&mut shell).join("River Watch.md");
    let before = shell.read_app(|app| app.library.total());
    shell.click("Choose for this campaign");
    let owner = package.join("Package.md");
    let valid = std::fs::read(&owner).unwrap();
    std::fs::write(&owner, invalid).unwrap();
    shell.click("Copy");
    assert!(!file.exists(), "a broken package manifest blocks Copy");
    assert!(shell.has_text(|words| words.contains("Package.md")));
    std::fs::remove_file(&broken).unwrap();
    std::fs::write(&owner, valid).unwrap();
    shell.click("id:copy-retry");
    wait_for_copy_plan(&mut shell);
    shell.click("Choose for this campaign");
    std::fs::write(&manifest, "Campaign note under repair.").unwrap();
    shell.click("Copy");
    let written = std::fs::read(&file).expect("the package copy was saved");
    shell.expect_no_target("id:copy-create", "the copy is complete");
    shell.expect_contains("Open Campaign → Packages");
    shell.expect_contains("Splat could not choose it for this campaign.");
    loaded(&mut shell);
    shell.expect_library_entry("River Watch");
    expect_editor_keyboard(&mut shell);
    shell.capture("copy-retries__01-choice-failed__1200x800");
    let rows = [
        (960., 640.),
        (960., 1080.),
        (1920., 1080.),
        (1920., 2160.),
        (3840., 2160.),
        (1200., 800.),
    ]
    .map(|(width, height)| {
        shell.resize(width, height);
        if width != 1200. {
            shell.capture_step("copy-retries__01-choice-failed");
        }
        let name = shell.expect_unclipped("id:library-field-Name");
        let text = shell.bounds("Traits, actions and other text");
        (
            name.size.width,
            text.filter(|at| at.left() >= name.right()),
            shell.has_target("Try choosing again")
                && shell.expect_unclipped("Try choosing again").size.width > px(0.),
        )
    });
    assert!(
        rows.iter().all(|row| row.2),
        "the retry stays with the saved file"
    );
    let [small, _, desktop, _, tall, default] = &rows;
    assert!(small.0 < default.0);
    assert!(default.1.is_none());
    assert!(desktop.1.unwrap().size.height < tall.1.unwrap().size.height);
    shell.expect_words("Copied “River Watch” to Ashen Marches.");
    shell.expect_unclipped("Try choosing again");
    shell.expect_unclipped("Undo copy River Watch to Ashen Marches");
    assert!(
        shell.read_app(|app| app.library.acts.newest_first().any(|act| {
            act.attention == Some(crate::design::Tone::Warning)
                && act.words.contains("River Watch")
                && act
                    .words
                    .contains("Splat could not choose it for this campaign.")
        }))
    );
    std::fs::write(&manifest, &campaign).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), written);
    reload(&mut shell);
    assert_eq!(shell.read_app(|app| app.library.total()), before);
    shell.click("Undo copy River Watch to Ashen Marches");
    assert!(!file.exists());
    shell.expect_no_target("Try choosing again", "the copy is gone");
    assert_eq!(std::fs::read(&manifest).unwrap(), campaign);

    // Undo the successful retry from another page. Only the Library loads the new choice.
    copy_aboleth(&mut shell);
    shell.click_through(&["Destination", "Package · Ashen Marches"]);
    wait_for_copy_plan(&mut shell);
    shell.replace_in("Copy name", "East Watch");
    wait_for_copy_plan(&mut shell);
    let east = package.join("Creatures/East Watch.md");
    std::fs::write(&manifest, "Campaign note under repair.").unwrap();
    shell.click("Copy");
    loaded(&mut shell);
    let written = std::fs::read(&east).unwrap();
    std::fs::write(&manifest, &campaign).unwrap();
    shell.focus_window_again();
    shell.click("Try choosing again");
    loaded(&mut shell);
    assert_ne!(std::fs::read(&manifest).unwrap(), campaign);
    shell.click("Encounters");
    shell.settle();
    shell.expect_contains("Shrine of Cinders");
    assert!(
        !shell.has_text(|words| words.contains("Campaign.md is missing")),
        "Encounters has read the repaired campaign",
    );
    shell.press("ctrl-z ctrl-z");
    shell.settle();
    assert_eq!(std::fs::read(&manifest).unwrap(), campaign);
    shell.press("ctrl-z ctrl-z");
    shell.settle();
    assert_eq!(std::fs::read(&east).unwrap(), written);
    shell.capture_step("copy-retries__02-undo-away");
    let advice = "The Library was not ready. Try again with the Library open.";
    shell.expect_contains(advice);
    library(&mut shell);
    shell.capture_step("copy-retries__03-undo-here");
    shell.expect_contains(advice);
    let undo = "Undo copy East Watch to Ashen Marches/Creatures";
    shell.expect_unclipped(undo);
    shell.click(undo);
    assert!(!east.exists());
    assert_eq!(std::fs::read(&manifest).unwrap(), campaign);
}

#[test]
fn library_checks_the_npc_source_while_another_draft_holds_the_catalogue() {
    let mut shell = Shell::new("library-npc-source", Seed::Campaign);
    let campaign = shell.campaign();
    let other = campaign.path.join("Creatures/Captain Rook.md");
    let saved = crate::library::note_text("Captain Rook", "creature", None);
    outside::create(&other, &saved).unwrap();
    library(&mut shell);
    reload(&mut shell);
    scope(&mut shell, "Made for this campaign");
    search(&mut shell, "Captain");
    open_row(&mut shell, "Captain Rook · ");
    shell.click("Edit");
    let gear = "id:library-field-Gear";
    let words = "A map of [[Cinder";
    shell.scroll_into_view(gear);
    shell.replace_in(gear, words);
    shell.expect_contains("A table cannot hold the words in “Gear”.");
    assert!(shell.library_dirty());

    // Sync replaced the creature but kept its name. Lookup has the new ID,
    // while the unfinished field holds the Library on the old row.
    let source = "Notes/Captain Varra.md";
    let file = campaign.path.join(source);
    let before = read(&file);
    let id = splat::content::Entry::parse(source, &before).unwrap().id;
    let new_id = crate::hermetic::new_uuid();
    let changed = before.replace(&id.to_string(), &new_id.to_string());
    shell.synced_change_of(source, changed.as_bytes(), |root| {
        root.app
            .lookup
            .index()
            .is_some_and(|index| index.position(new_id).is_some() && index.position(id).is_none())
    });
    assert!(shell.read_app(|app| {
        let notes = &app.library.loaded.as_ref().unwrap().notes;
        notes
            .iter()
            .any(|note| note.path == source && *note.text == *before)
    }));
    let row = shell.target_starting("Captain Varra · ");
    shell.right_click(&row);
    shell.click(Query::menu("Make NPC note"));
    shell.settle();
    assert!(!campaign.path.join("NPCs/Captain Varra.md").exists());
    assert_eq!(shell.page(), Page::Library);
    shell.expect_contains("Could not create the NPC note.");
    shell.expect_contains("Check Notes/Captain Varra.md");
    shell.expect_library_entry("Captain Rook");
    assert!(shell.read_app(|app| app.library.typed("Gear") == Some((words, true))));
    assert_eq!(read(&other), saved);
    assert_eq!(read(&file), changed);
    shell.capture_step("library-npc-source__held-draft");
}

#[test]
fn library_keeps_an_occupied_npc_and_its_draft() {
    let mut shell = Shell::sized("library-npc-taken", Seed::Campaign, 1920., 1080.);
    library(&mut shell);
    search(&mut shell, "Captain Varra");
    open_row(&mut shell, "Captain Varra · ");
    let campaign = shell.campaign();
    let path = "NPCs/Captain Varra.md";
    let npc = shell.world_entry(path, "npc", "");
    shell.reload_index(Some(npc));
    let file = campaign.path.join(path);
    let original = read(&file);
    shell.update_and_notify(|root| root.app.lookup.open_id(npc));
    shell.click("Text");
    shell.press("ctrl-end");
    let words = " Remember the tower.";
    shell.insert_text(words);
    let draft = |shell: &mut Shell| {
        shell.read_app(|app| {
            assert!(app.world_notes.waits(campaign.id, path));
            app.world_notes.words(campaign.id, npc).unwrap()
        })
    };
    let pending = draft(&mut shell);
    assert!(pending.contains(words), "{pending:?}");
    let source = "Notes/Captain Varra.md";
    let creature_file = campaign.path.join(source);
    let before = read(&creature_file);
    let creature = splat::content::Entry::parse(source, &before).unwrap();
    reader_action(&mut shell, "Make NPC note");
    shell.settle();
    assert!(shell.page() == Page::Library);
    shell.expect_contains("NPCs/Captain Varra.md already exists");
    assert_eq!(draft(&mut shell), pending);
    assert_eq!(read(&file), original);
    shell.expect_focus("NPC name");
    shell.type_text("Tower Captain");
    shell.expect_contains("Will create NPCs/Tower Captain.md");
    shell.press("enter");
    let created = opened_npc(&mut shell, &creature, "Tower Captain");
    assert_ne!(created, npc);
    assert_eq!(draft(&mut shell), pending);
    assert_eq!(read(&file), original);
    assert_eq!(read(&creature_file), before);
    // Undo saves open notes before checking their links. Keep this draft pending
    // through that save, as when only the old NPC file is read only.
    set_mode(&file, 0o444);
    shell.click("Undo create Tower Captain");
    assert!(!campaign.path.join("NPCs/Tower Captain.md").exists());
    assert_eq!(draft(&mut shell), pending);
    assert_eq!(read(&file), original);
    assert_eq!(read(&creature_file), before);
    shell.capture("library-npc-taken__01-held-draft__1920x1080");
}

#[test]
fn library_npc_name_layout() {
    let views = crate::gui::harness::layouts("library-npc-name", Seed::Campaign, |shell| {
        library(shell);
        let rows = shell.whole_rows("library-row-");
        let row = shell.target_starting("Captain Varra · ");
        // An outside note can take the name before the index sees it.
        shell.world_entry("NPCs/Captain Varra.md", "npc", "");
        shell.right_click(&row);
        shell.click(Query::menu("Make NPC note"));
        shell.expect_contains("NPCs/Captain Varra.md already exists");
        shell.expect_focus("NPC name");
        let field = shell.expect_unclipped("NPC name");
        shell.expect_unclipped("Cancel");
        shell.expect_unclipped("Create NPC note");
        shell.capture_layout("library-npc-name");
        shell.type_text("East Watch");
        shell.expect_contains("Will create NPCs/East Watch.md");
        shell.capture_layout("library-npc-destination");
        if shell.size().width == px(1200.) {
            shell.world_entry("NPCs/East Watch.md", "npc", "");
            let taken = shell.campaign().path.join("NPCs/East Watch.md");
            let before = read(&taken);
            shell.click("Create NPC note");
            shell.expect_contains("NPCs/East Watch.md already exists");
            shell.expect_focus("NPC name");
            assert_eq!(read(&taken), before);
            shell.type_text("West Watch");
            let source = shell.campaign().path.join("Notes/Captain Varra.md");
            let original = read(&source);
            let changed = crate::library::note_text("Another captain", "creature", None);
            std::fs::write(&source, &changed).unwrap();
            shell.press("enter");
            shell.expect_contains("Check Notes/Captain Varra.md");
            shell.expect_contains("Could not create the NPC note.");
            assert!(!shell.shows_text("Will create NPCs/West Watch.md"));
            assert_eq!(read(source), changed);
            assert!(!shell.campaign().path.join("NPCs/West Watch.md").exists());

            // With the same ID a reload can change the source behind the dialog.
            shell.replace_in("NPC name", "North Watch");
            shell.expect_contains("Will create NPCs/North Watch.md");
            let renamed = original.replace("Captain Varra", "Captain Quinn");
            shell.synced_change_of("Notes/Captain Varra.md", renamed.as_bytes(), |root| {
                let notes = &root.app.library.loaded.as_ref().unwrap().notes;
                notes.iter().any(|note| *note.text == *renamed)
            });
            shell.press("ctrl-s");
            shell.settle();
            assert!(!shell.campaign().path.join("NPCs/North Watch.md").exists());
            shell.expect_contains("Could not create the NPC note.");
            shell.expect_contains("Check Notes/Captain Varra.md");
            assert!(!shell.shows_text("Will create NPCs/North Watch.md"));
            shell.expect_unclipped("NPC name");
            shell.capture_step("library-npc-source__renamed");
            shell.click("NPC name");
            shell.press("ctrl-a ctrl-c end");
            shell.expect_clipboard("North Watch", "the name stays after a source change");
        }
        shell.press("escape");
        shell.expect_no_target("NPC name", "Escape closes the name choice");
        assert!(shell.page() == Page::Library);
        if shell.size().width == px(960.) {
            // A sync clears the collision while the DM leaves the name alone.
            shell.right_click(&row);
            shell.click(Query::menu("Make NPC note"));
            shell.expect_contains("NPCs/Captain Varra.md already exists");
            let root = shell.campaign().path;
            let taken = root.join("NPCs/Captain Varra.md");
            let moved = root.join("NPCs/Old Captain.md");
            let original = read(&taken);
            std::fs::rename(&taken, &moved).unwrap();
            shell.reload_index(None);
            shell.expect_contains("Will create NPCs/Captain Varra.md");
            assert!(!taken.exists());
            if shell.size().height == px(640.) {
                shell.press("enter");
            } else {
                shell.click("Create NPC note");
            }
            let source = "Notes/Captain Varra.md";
            let creature = splat::content::Entry::parse(source, &read(root.join(source))).unwrap();
            opened_npc(shell, &creature, "Captain Varra");
            assert_eq!(read(moved), original);
        }
        (rows, field.size.width)
    });
    assert!(
        views.minimum.0 < views.narrow.0
            && views.compact.0 < views.desktop.0
            && views.desktop.0 < views.tall.0
    );
    assert_eq!(
        views.minimum.1, views.full_4k.1,
        "the complete form fits at one reading width"
    );
}

#[test]
fn library_opens_the_new_npc_after_a_failed_read() {
    make_npc_under_another_campaign(true);
}

#[test]
fn library_opens_the_new_npc_before_the_next_read() {
    make_npc_under_another_campaign(false);
}

fn make_npc_under_another_campaign(checked: bool) {
    let name = if checked {
        "library-npc-failed"
    } else {
        "library-npc-unread"
    };
    let mut shell = Shell::sized(name, Seed::Campaign, 1200., 800.);
    library(&mut shell);
    search(&mut shell, "Captain Varra");
    open_row(&mut shell, "Captain Varra · ");
    shell.expect_index();
    let campaign = shell.campaign();
    let source = "Notes/Captain Varra.md";
    let original = read(campaign.path.join(source));
    let creature = splat::content::Entry::parse(source, &original).unwrap();
    let file = campaign.path.join("NPCs/Captain Varra.md");
    assert!(!file.exists());
    let manifest = campaign.path.join("Campaign.md");
    let own = read(&manifest);
    let other = own.replace(
        &campaign.id.to_string(),
        &uuid::Uuid::from_u128(42).to_string(),
    );
    // A synced campaign that takes the source or destination still blocks creation.
    if checked {
        let owner = campaign.path.join("Notes/Campaign.md");
        std::fs::write(&owner, &other).unwrap();
        reader_action(&mut shell, "Make NPC note");
        shell.settle();
        assert!(shell.page() == Page::Library && !file.exists());
        shell.expect_contains("Notes/Campaign.md");
        assert_eq!(read(&owner), other);
        std::fs::remove_file(owner).unwrap();

        let nested = file.with_file_name("Campaign.md");
        std::fs::create_dir_all(nested.parent().unwrap()).unwrap();
        std::fs::write(&nested, &other).unwrap();
        reader_action(&mut shell, "Make NPC note");
        assert!(shell.page() == Page::Library && !file.exists());
        shell.expect_contains("NPCs/Campaign.md");
        assert_eq!(read(&nested), other);
        std::fs::remove_file(nested).unwrap();
    } else {
        // The source can move before either list hears from the watcher.
        let moved = campaign.path.join("Notes/Captain.md");
        std::fs::rename(campaign.path.join(source), &moved).unwrap();
        reader_action(&mut shell, "Make NPC note");
        shell.settle();
        assert!(shell.page() == Page::Library && !file.exists());
        shell.expect_contains("Check Notes/Captain Varra.md");
        assert_eq!(read(&moved), original);
        std::fs::rename(moved, campaign.path.join(source)).unwrap();
    }
    show_action(&mut shell, "Make NPC note");
    shell.expect_unclipped("Make NPC note");
    std::fs::write(&manifest, &other).unwrap();
    let failed = |shell: &mut Shell| {
        shell.read_app(|app| {
            app.lookup
                .error
                .as_deref()
                .is_some_and(|why| why.contains("different ID"))
        })
    };
    if checked {
        shell.update_app(|app| app.lookup.check_files());
        shell.settle();
    }
    assert_eq!(failed(&mut shell), checked);
    reader_action(&mut shell, "Make NPC note");
    let npc = opened_npc(&mut shell, &creature, &creature.name);
    assert!(
        failed(&mut shell),
        "the new note cannot clear a campaign error"
    );
    shell.expect_unclipped("Undo create Captain Varra");
    assert_eq!(shell.campaign().place(), campaign.place());
    shell.capture(&format!("{name}__01-new-note__1200x800"));
    shell.expect_creation_draft(name, &file, npc, &own, &other);
    assert_eq!(read(campaign.path.join(source)), original);
}

fn opened_npc(shell: &mut Shell, creature: &splat::content::Entry, name: &str) -> uuid::Uuid {
    shell.settle();
    assert!(shell.page() == Page::World);
    let campaign = shell.campaign();
    let relative = format!("NPCs/{name}.md");
    let initial = read(campaign.path.join(&relative));
    let npc = splat::content::Entry::parse(&relative, &initial).unwrap();
    assert_eq!(npc.name, name);
    shell.read_app(|app| {
        assert_eq!(app.world_page.at.note, Some(npc.id));
        let index = app.lookup.index().expect("the campaign index");
        let at = index
            .position(npc.id)
            .expect("the new NPC enters the index");
        let entries = index
            .items
            .iter()
            .filter(|item| item.entry.id == npc.id || item.entry.path == relative);
        assert_eq!(entries.count(), 1, "one entry for the new note");
        let item = &index.items[at];
        assert_eq!(item.entry.path, relative);
        let fight = crate::world::start_fight(item, &index).expect("an NPC");
        assert_eq!(fight.npc, Some(npc.id));
        assert_eq!(fight.creature, Some(creature.id));
    });
    let writing = shell.update(|root, window, cx| root.pages.world.jump.writing(window, cx));
    assert_eq!(
        writing,
        Some((campaign.id, npc.id)),
        "the new NPC takes the caret"
    );
    npc.id
}

#[test]
fn copy_to_two_folders() {
    let mut shell = Shell::sized("copy-two-folders", Seed::Campaign, 960., 640.);
    copy_aboleth(&mut shell);
    let root = shell.campaign().path;
    for folder in ["North", "South"] {
        if folder == "South" {
            shell.click("Show the original");
            reader_action(&mut shell, "Copy to…");
            wait_for_copy_plan(&mut shell);
            shell.replace_in("Folder", "Creature");
            wait_for_copy_plan(&mut shell);
            expect_a_taken_name(&mut shell, |shell| shell.replace_in("Folder", "North"));
            shell.capture("copy-two-folders__00-taken__960x640");
        }
        shell.replace_in("Folder", folder);
        wait_for_copy_plan(&mut shell);
        if folder == "South" {
            shell.expect_contains("a link by name asks which one to open.");
            assert!(!shown(&mut shell, "links by name then open the copy"));
            shell.capture("copy-two-folders__second-warning__960x640");
            shell.replace_in("Copy name", "Captain Varra");
            wait_for_copy_plan(&mut shell);
            shell.expect_contains("a link by name asks which one to open.");
            shell.replace_in("Copy name", "Aboleth");
            wait_for_copy_plan(&mut shell);
        } else {
            shell.expect_contains("links by name then open the copy");
        }
        shell.click("Copy");
        wait_for_copy(&mut shell);
        assert!(root.join(format!("{folder}/Aboleth.md")).is_file());
    }
    shell.click("Read");
    if shell.has_target("1 older result") {
        shell.click("1 older result");
    }
    for folder in ["South", "North"] {
        if folder == "North" {
            // The box holds about four rows, so the DM scrolls it to the older result.
            let results = shell.expect_unclipped("Window results").center();
            let down = gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-200.)));
            shell.scroll(results, down, gpui::Modifiers::default());
        }
        assert!(shell.shows_text(&format!(
            "Copied “Aboleth” to The Emberfall Marches/{folder}."
        )));
        shell.expect_unclipped(&format!(
            "Undo copy Aboleth to The Emberfall Marches/{folder}"
        ));
        let name = crate::gui::kit::probe::unique_name(|row| {
            row.starts_with("Aboleth · Creature") && row.ends_with(&format!(" · {folder}/"))
        })
        .expect("the campaign copy names its own folder");
        let row = shell.expect_unclipped(&name);
        let words = shell.drawn_in(row);
        assert!(words.contains(&format!("Campaign · {folder}/")), "{words}");
    }
    shell.capture("copy-two-folders__01-two-undos__960x640");
    let south = root.join("South/Aboleth.md");
    let saved = std::fs::read(&south).unwrap();
    let north_undo = "Undo copy Aboleth to The Emberfall Marches/North";
    shell.click(north_undo);
    loaded(&mut shell);
    assert!(!root.join("North/Aboleth.md").exists());
    shell.expect_no_target(north_undo, "the North result ends with its copy");
    assert_eq!(std::fs::read(south).unwrap(), saved);
    let open = shell.read_app(|app| app.library.reading().map(|open| open.file.1.clone()));
    assert_eq!(open.as_deref(), Some("South/Aboleth.md"), "it was open");
    shell.expect_unclipped("Undo copy Aboleth to The Emberfall Marches/South");

    // Only the prose matches. The copy and the original still need their sources.
    search(&mut shell, "probing");
    shell.screen_reader();
    for source in ["Campaign", "SRD"] {
        let row = names_starting("Aboleth · Creature")
            .into_iter()
            .find(|row| row.ends_with(source))
            .expect("the excerpt keeps its source");
        assert!(row.to_lowercase().contains("probing telepathy"), "{row}");
        shell.accessible("ListBoxOption", &row);
        let area = shell.expect_unclipped(&row);
        assert!(shell.drawn_in(area).contains(source));
    }
    shell.capture_step("library-copy-prose");
    search(&mut shell, "Aboleth");

    let path = "South/Aboleth.md";
    let creature =
        splat::content::Entry::parse(path, std::str::from_utf8(&saved).unwrap()).unwrap();
    shell.update_and_notify(|root| {
        root.app.library.open_link_to(creature.id, path, None);
    });
    reader_action(&mut shell, "Make NPC note");
    assert!(shell.page() == Page::World && shell.has_target("Undo create Aboleth"));
    opened_npc(&mut shell, &creature, &creature.name);

    // Another copy at the path of one that is gone starts its own history in the editor.
    shell.show_page(Page::Library);
    shell.click_through(&[
        "Recent actions",
        "Undo copy Aboleth to The Emberfall Marches/South",
    ]);
    loaded(&mut shell);
    search(&mut shell, "Ape");
    open_row(&mut shell, "Ape · ");
    reader_action(&mut shell, "Copy to…");
    wait_for_copy_plan(&mut shell);
    shell.replace_in("Copy name", "Aboleth");
    shell.replace_in("Folder", "South");
    wait_for_copy_plan(&mut shell);
    shell.click("Copy");
    wait_for_copy(&mut shell);
    expect_editor_keyboard(&mut shell);
    let words = shell.library_draft();
    shell.click("Traits, actions and other text");
    shell.press("ctrl-z");
    assert_eq!(shell.library_draft(), words, "the text has its own history");
    // The copy put the keyboard in the name. With no edit there, Ctrl+Z takes back the copy.
    shell.click("id:library-field-Name");
    shell.press("ctrl-z");
    loaded(&mut shell);
    assert!(!root.join("South/Aboleth.md").exists());

    shell.press("ctrl-shift-z");
    loaded(&mut shell);
    assert_eq!(
        std::fs::read_to_string(root.join("South/Aboleth.md")).ok(),
        Some(words),
        "Redo restores this copy and its ID"
    );
    shell.press("ctrl-z");
    loaded(&mut shell);
    assert!(!root.join("South/Aboleth.md").exists());

    // Only the part that differs, so the name keeps its room.
    let halls = "The sunken halls of the drowned kings";
    let folders = ["Northern Reach/East", &format!("Northern Reach/{halls}")];
    let long = "Adult Black Dragon of the Drowned Watchtower";
    let copy = String::from_utf8(saved).unwrap().replace("Aboleth", long);
    for folder in folders {
        let id = crate::hermetic::new_uuid().to_string();
        let copy = copy.replace(&creature.id.to_string(), &id);
        std::fs::create_dir_all(root.join(folder)).unwrap();
        std::fs::write(root.join(folder).join("Dragon.md"), copy).unwrap();
    }
    assert!(shell.close_window());
    let mut wide = shell.restart_after_close("copy-two-folders", gpui::size(px(1920.), px(1080.)));
    library(&mut wide);
    wide.click("Creatures");
    wide.capture("copy-two-folders__02-table__1920x1080");
    for (folder, whole) in [("East/", true), (&*format!("{halls}/"), false)] {
        let row = |row: &str| row.starts_with(long) && row.ends_with(&format!(" · {folder}"));
        let texts = row_texts(&mut wide, row);
        let place = wide.expect_text(Query::from(folder));
        let mut names = wide.texts().into_iter().filter(|(words, _)| words == long);
        let name = names.find(|(_, at)| at.top() < place.bottom() && at.bottom() > place.top());
        let name = name.expect("the name beside its folder").1;
        let column = place.right() - name.left();
        assert!(name.right() <= place.left() && name.size.width + px(1.) >= column / 2.);
        assert!(texts.contains(&(folder.to_owned(), whole)), "{texts:?}");
    }
}

#[track_caller]
fn expect_editor_keyboard(shell: &mut Shell) {
    assert!(
        shell.library_source_open(),
        "the entry opens, ready to edit"
    );
    shell.expect_focus("id:library-field-Name");
}

/// A name that is taken moves no button, and asks for another word, not for another try.
#[track_caller]
pub(crate) fn expect_a_taken_name(shell: &mut Shell, type_it: impl Fn(&mut Shell)) {
    let buttons =
        |shell: &mut Shell| ["Cancel", "Copy"].map(|name| shell.expect_unclipped(name).center());
    let before = buttons(shell);
    type_it(shell);
    shell.expect_words("A note already exists at this destination. Choose another name or folder.");
    shell.expect_no_target("Try again", "another word is the next try");
    assert_eq!(buttons(shell), before);
}

fn wait_for_copy(shell: &mut Shell) {
    shell.wait_until("the copy", |root| root.app.copy_dialog.is_none());
    loaded(shell);
}

#[test]
fn undo_add_package_waits_for_the_copied_creature_in_a_draft() {
    check_copy_in_draft("package-copy-draft", None);
    let scout = splat::content::definitions::entries()
        .unwrap()
        .iter()
        .find(|entry| entry.kind == "creature" && entry.name == "Scout")
        .unwrap();
    check_copy_in_draft("package-copy-npc-draft", Some(scout.id));
}

fn check_copy_in_draft(name: &str, npc_stat_block: Option<uuid::Uuid>) {
    let mut shell = Shell::new(name, Seed::Campaign);
    shell.show_page(Page::Encounters);
    shell.type_in("New encounter", "Deep Ford");
    library(&mut shell);
    let original = package_folder(&mut shell);
    let copy = original.with_file_name("ford-copy");
    let manifest = copy.join("Package.md");
    let note = copy.join(if npc_stat_block.is_some() {
        "Rook.md"
    } else {
        "Wolf.md"
    });
    let campaign = shell.campaign().path.join("Campaign.md");
    std::fs::create_dir(&copy).unwrap();
    std::fs::copy(original.join("Package.md"), &manifest).unwrap();
    let source = if let Some(scout) = npc_stat_block {
        splat::content::formats::fixture(
            "Rook.md",
            &format!(
                "splat_id: {}\nsplat_kind: world\nsplat_name: Ford Rook\nsplat_world:\n  type: npc\n  creature: {{id: {scout}}}\n",
                crate::hermetic::new_uuid()
            ),
            "",
        ).unwrap()
    } else {
        crate::library::note_text("Ford Wolf", "creature", None)
    };
    std::fs::write(&note, &source).unwrap();
    let files = || [read(&manifest), read(&note), read(&campaign)];
    let before = files();
    shell.update_and_notify(|root| {
        let app = &mut root.app;
        let library = &mut app.library;
        library.open_package_form(crate::library::PackageFocus::Folder);
        library.set_package_path(&copy.to_string_lossy());
        library.add_package_folder(&mut app.campaigns);
        library.package.copy_name = "Ford book".into();
        library.package.copy_not_used = false;
        library.register_copied_package(&mut app.campaigns);
    });
    loaded(&mut shell);
    let copied = files();
    assert_ne!(before[2], copied[2]);
    let id = crate::content_workspace::note_id(&copied[1]).unwrap();
    assert_ne!(Some(id), crate::content_workspace::note_id(&source));
    let ford = shell.update_app(|app| {
        if let Some(scout) = npc_stat_block {
            let active = app.campaigns.active_campaign().unwrap();
            app.encounters.refresh_now(&active, app.campaigns.modules());
            app.encounters.add_from_reader(id, 1).unwrap();
            // Only the NPC belongs to the package. Its stat block stays in the SRD.
            let row = app
                .encounters
                .open
                .draft
                .as_ref()
                .unwrap()
                .rows
                .last()
                .unwrap();
            assert_ne!(id, scout);
            assert_eq!(row.extra["npc_id"], id.to_string());
            assert_eq!(row.creature.as_ref().unwrap().id, Some(scout));
            let uses = app.encounters.draft_uses();
            let ford = uses
                .iter()
                .find(|draft| draft.words.starts_with("Deep Ford\n"))
                .unwrap();
            for target in [id, scout] {
                assert!(ford.words.lines().any(|line| line == target.to_string()));
            }
        } else {
            app.encounters
                .add_copy_to_draft(id, "Ford Wolf", 1)
                .unwrap();
        }
        app.encounters.open.id().unwrap()
    });
    let try_undo = |shell: &mut Shell| {
        shell.update_app(|app| {
            let step = app
                .library
                .acts
                .newest_first()
                .find(|act| {
                    act.undo
                        .as_deref()
                        .is_some_and(|label| label.starts_with("Undo add Ford book"))
                })
                .expect("Undo is still available")
                .id;
            crate::design::acts::undo(
                app as &mut crate::library::World,
                |desk| &mut desk.library().0.acts,
                step,
            )
        })
    };
    let undo = |shell: &mut Shell| {
        let why = try_undo(shell);
        assert_eq!(files(), copied);
        assert!(shell.read_app(|app| {
            app.campaigns
                .modules()
                .iter()
                .any(|module| module.path == copy)
        }));
        let why = why.expect("a draft or its Undo still needs the copy");
        assert!(why.contains("Deep Ford"), "{why}");
        assert!(shell.read_app(|app| app.encounters.draft_uses_creature(id).is_some()));
        why
    };
    assert!(undo(&mut shell).contains("roster"));
    let other = shell.update_app(|app| {
        app.encounters.new_encounter();
        app.encounters.rename("South");
        app.encounters.open.id().unwrap()
    });
    assert_ne!(other, ford);
    assert!(undo(&mut shell).contains("roster"));
    shell.update_app(|app| {
        assert_eq!(app.encounters.open.id(), Some(other));
        assert!(app.encounters.resume_draft(ford));
        app.encounters.discard();
    });
    assert!(undo(&mut shell).contains("can restore a removed row"));
    shell.update_app(|app| {
        let acts = &mut app.encounters.acts;
        let discard = acts
            .newest_first()
            .find(|act| act.undo.as_deref() == Some("Undo discard of Deep Ford"))
            .unwrap()
            .id;
        acts.forget(discard);
    });
    assert_eq!(
        shell.read_app(|app| app.encounters.draft_uses_creature(id)),
        None
    );
    assert_eq!(try_undo(&mut shell), None);
    assert_eq!(files(), before);
    assert!(!shell.read_app(|app| {
        app.campaigns
            .modules()
            .iter()
            .any(|module| module.path == copy)
    }));
    assert!(shell.read_app(|app| {
        app.encounters
            .editor(other)
            .unwrap()
            .draft
            .as_ref()
            .unwrap()
            .name
            == "South"
    }));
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
    let scope = "Splat gives the copy new IDs and keys and updates its internal links. The original folder stays unchanged.";
    let forms = crate::gui::harness::layout(
        "library-copy-form",
        Seed::Campaign,
        |shell| {
            shell.click_through(&["id:active-campaign", "Hollow Keep"]);
            let original = package_folder(shell);
            let copied = original.with_file_name("ashen-marches-copy");
            copy_folder(&original, &copied);
            library(shell);
            manage_packages(shell);
            shell.replace_in("Package folder", &copied.to_string_lossy());
            shell.press("enter");
            shell.click("Add as a new package");
            shell.expect_words(
                "Uses every entry in this package, also the ones that you add later.",
            );
            shell.click("id:library-copy-used");
        },
        |shell| {
            let message = shell.expect_text(Query::from(scope));
            shell.expect_words("Splat adds the copy without changing this campaign’s choices.");
            let choice = shell.expect_unclipped("id:library-copy-used");
            let field = shell.expect_unclipped("New package name");
            let add = shell.expect_unclipped("Add package");
            assert!(message.bottom() < choice.top() && choice.bottom() < field.top());
            assert!(field.bottom() < add.top());
            (field.size.width, shell.visible_words().count())
        },
    );
    assert!(forms.narrow.1 > forms.minimum.1);
    assert!(forms.desktop.0 >= forms.compact.0);
    assert_eq!(forms.full_4k.0, forms.desktop.0);
    let mut shell = Shell::new("package-folder-copied", Seed::Campaign);
    let original = package_folder(&mut shell);
    let copied = original.with_file_name("ashen-marches-copy");
    copy_folder(&original, &copied);
    let shrine = "Shrine of Cinders";
    let fight = shell
        .campaign()
        .path
        .join(format!("Encounters/{shrine}.md"));
    let saved = read(&fight);
    shell.show_page(Page::Encounters);
    crate::gui::pages::encounters::tests::open_encounter(&mut shell, shrine);
    shell.replace_in("Encounter name", "Shrine at dusk");
    assert!(shell.encounter_dirty());
    library(&mut shell);
    manage_packages(&mut shell);
    shell.click("Package folder");
    let campaign = shell.campaign().path;
    shell.insert_text(&campaign.to_string_lossy());
    shell.press("enter");
    let why = "This folder has a campaign. Choose the folder of one package.";
    let why = shell.expect_text(Query::from(why));
    assert!(why.top() > shell.expect_unclipped("Package folder").bottom());
    assert!(why.bottom() < shell.expect_unclipped("Add folder").top());
    shell.capture("package-folder-copied__00-folder-of-a-campaign__1200x800");
    shell.press("ctrl-a");
    shell.insert_text(&copied.to_string_lossy());
    assert!(!shell.has_text(|text| text.starts_with("This folder has a campaign.")));
    shell.expect_unclipped("Add folder");
    shell.press("enter");
    assert_eq!(shell.read_app(|app| app.campaigns.modules().len()), 1);
    assert!(
        shell.expect_unclipped("Add folder").bottom() + crate::gui::theme::S
            <= shell.expect_unclipped("Add as a new package").top()
    );
    shell.capture("package-folder-copied__01-copied-package-names-duplicate-identity__1200x800");
    let before = std::fs::read(copied.join("Package.md")).unwrap();
    let modules = |shell: &mut Shell| shell.read_app(|app| app.campaigns.modules().len());
    shell.click_through(&["Add as a new package", "New package name"]);
    shell.press("ctrl-a backspace");
    assert!(shown(&mut shell, "Type a name first."));
    assert_eq!(modules(&mut shell), 1);
    shell.capture("package-folder-copied__02-copied-package-needs-a-name__1200x800");
    shell.type_text("Ashen Reaches");
    let keeps = "This campaign keeps the original. Splat adds the copy, but does not choose it.";
    assert!(shown(&mut shell, keeps) && !shown(&mut shell, "Type a name first."));
    assert!(
        shell.expect_unclipped("Cancel").right() < shell.expect_unclipped("Add package").left()
    );
    shell.capture("package-folder-copied__03-copied-package-new-name__1200x800");
    shell.expect_words(scope);
    shell.click("id:library-copy-used");
    shell.expect_words(scope);
    shell.expect_words("Uses every entry in this package, also the ones that you add later.");
    shell.click("id:library-copy-used");
    shell.expect_words(keeps);
    shell.click("Cancel");
    assert!(shell.has_target("Add as a new package"));
    assert!(!shell.has_target("New package name"));
    assert_eq!(modules(&mut shell), 1);
    assert_eq!(std::fs::read(copied.join("Package.md")).unwrap(), before);
    assert!(shown(
        &mut shell,
        "This folder is a copy of Ashen Marches in ashen-marches/."
    ));
    shell.capture("package-folder-copied__05-copied-package-registration-cancelled__1200x800");
    shell.click("Add as a new package");
    shell.replace_in("New package name", "Ashen Reaches");
    let manifest = copied.join("Package.md");
    let changed = read(&manifest).replace("Ashen Marches", "Outside");
    std::fs::write(&manifest, &changed).unwrap();
    shell.press("enter");
    shell.settle();
    assert_eq!(read(&manifest), changed);
    assert_eq!(modules(&mut shell), 1);
    shell.expect_contains("Package.md");
    shell.expect_unclipped("New package name");
    assert!(shell.read_app(|app| app.library.package.copy_name == "Ashen Reaches"));
    shell.capture("package-folder-copied__05a-name-changed-on-disk__1200x800");
    std::fs::write(&manifest, &before).unwrap();
    shell.click("Add package");
    loaded(&mut shell);
    let registered =
        "Added “Ashen Reaches” in ashen-marches-copy/, with no entries chosen for this campaign.";
    assert!(
        shown(&mut shell, registered)
            && shell.has_target("Undo add Ashen Reaches in ashen-marches-copy/"),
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
    let torn = shell.campaign().path.join("Encounters/Torn Page.md");
    std::fs::write(&torn, "---\nsplat_id: [\n---\n").unwrap();
    // The editor of Encounters has a draft of a file that this act writes.
    shell.click("Use the copy in encounters · ashen-marches-copy/");
    let waits = format!("Save or discard the changes to “{shrine}” first.");
    shell.expect_contains(&waits);
    assert_eq!(read(&fight), saved);
    shell.capture("package-folder-copied__06a-the-act-waits-for-a-draft-of-encounters__1200x800");
    shell.update_and_notify(|root| root.app.encounters.discard());
    assert!(!shell.encounter_dirty());
    shell.click_through(&[
        "Recent actions",
        "Use the copy in encounters · ashen-marches-copy/",
    ]);
    loaded(&mut shell);
    shell.expect_contains("These encounters and groups now use the copy: ");
    shell.expect_unclipped("Undo source change");
    shell.capture("package-folder-copied__07-encounters-use-the-copy__1200x800");
    // The result waits while the pointer is on it.
    shell.click("id:library-search");
    shell.wait(std::time::Duration::from_secs(9));
    shell.expect_no_target("Undo source change", "the result is behind Recent actions");
    shell.expect_contains("Splat could not read Encounters/Torn Page.md.");
    std::fs::remove_file(torn).unwrap();
    shell.click_through(&["Campaign", "id:campaign-tabs-Packages"]);
    shell.expect_campaign_content();
    assert!(shown(&mut shell, "Ashen Reaches"));
    shell.capture("package-folder-copied__08-campaign-after-copy-registration__1200x800");
    library(&mut shell);
    let game = copied.join("Rules/Game.md");
    std::fs::create_dir_all(game.parent().unwrap()).unwrap();
    let package = read(copied.join("Package.md"));
    let roster = read(&fight);
    for words in [read(campaign.join("Campaign.md")), String::new()] {
        std::fs::write(&game, &words).unwrap();
        shell.click_through(&[
            "Recent actions",
            "Undo add Ashen Reaches in ashen-marches-copy/",
        ]);
        shell.expect_contains("Rules/Game.md");
        assert_eq!(modules(&mut shell), 2);
        assert_eq!(read(&game), words);
        assert_eq!(read(copied.join("Package.md")), package);
        assert_eq!(read(&fight), roster);
    }
    shell.capture("package-folder-copied__09-undo-names-the-campaign-in-the-copy__1200x800");
    std::fs::remove_file(game).unwrap();
    shell.click_through(&[
        "Recent actions",
        "Undo add Ashen Reaches in ashen-marches-copy/",
    ]);
    loaded(&mut shell);
    assert_eq!(modules(&mut shell), 1, "Undo takes the copy out again");
    assert!(!shown(&mut shell, "Splat could not read"));
    assert_eq!(std::fs::read(copied.join("Package.md")).unwrap(), before);
    shell.capture("package-folder-copied__11-copied-package-registration-undone__1200x800");
}

/// The form changes only the values that the DM changed, and the words of the entry stay.
#[test]
fn a_creature_a_spell_and_an_item_have_a_form() {
    use crate::library::Mode;
    let mut shell = Shell::new("library-form", Seed::Campaign);
    let field = |label: &str| format!("id:library-field-{label}");
    let mode = |shell: &mut Shell| shell.read_app(|app| app.library.mode());
    let open = |shell: &mut Shell, name: &str| {
        search(shell, name);
        open_row(shell, &format!("{name} · "));
        shell.expect_library_entry(name);
    };
    library(&mut shell);
    open(&mut shell, "Captain Varra");
    let file = shell.read_app(|app| app.library.open_file()).unwrap();
    let before = read(&file);
    shell.click("Edit");
    assert_eq!(mode(&mut shell), Mode::Form);
    shell.expect_focus(field("Name").as_str());
    assert!(!shell.library_dirty(), "a look at the form changes nothing");
    shell.replace_in(field("Hit Points").as_str(), "58 (9d8 + 18)");
    // A row that the table did not have, with a space that waits for the next word.
    shell.click(field("Immunities").as_str());
    shell.type_text("Fire ");
    shell.type_text("and Cold");
    shell.click("Suggestions for Size");
    shell.click(Query::menu("Large"));
    shell.replace_in(field("Armor Class").as_str(), "high");
    shell.expect_contains("Use a number first.");
    shell.capture("library-form__01-wrong-number__1200x800");
    shell.replace_in(field("Armor Class").as_str(), "17");
    // The form has no line of properties to point at.
    shell.replace_in(field("Name").as_str(), "");
    shell.settle();
    let faults = shell.texts().into_iter().map(|(text, _)| text);
    let faults: Vec<_> = faults.filter(|text| text.contains("splat_name")).collect();
    assert_eq!(faults, [""; 0], "the form names no property");
    shell.expect_words("Type a name first.");
    shell.replace_in(field("Name").as_str(), "Captain Varra");
    let words = "Traits, actions and other text";
    shell.click(words);
    shell.press("ctrl-end");
    shell.type_text(DRAFT_WORDS);
    shell.press("ctrl-s");
    loaded(&mut shell);
    let after = read(&file);
    assert!(after.contains(DRAFT_WORDS.trim()));
    let new = after.lines().filter(|line| !before.contains(line));
    let new: Vec<_> = new.filter(|line| line.starts_with('|')).collect();
    let rows = [
        "| Size | Large |",
        "| Armor Class | 17 |",
        "| Hit Points | 58 (9d8 + 18) |",
        "| Immunities | Fire and Cold |",
    ];
    assert_eq!(new, rows);
    let lost = before.lines().filter(|line| !after.contains(line));
    assert!(lost.clone().all(|line| line.starts_with('|')), "{after}");
    assert_eq!(lost.count(), 3, "each of the DM’s other lines stays");
    assert_eq!(mode(&mut shell), Mode::Form, "a save keeps the form");

    // Words that no table holds stay in their field, and the save waits for them.
    let gear = field("Gear");
    shell.scroll_into_view(gear.as_str());
    shell.click(gear.as_str());
    shell.type_text("A map to [[Cinder");
    shell.expect_contains("A table cannot hold these words.");
    shell.press("ctrl-s");
    assert!(shell.library_dirty());
    assert_eq!(read(&file), after);

    // The Markdown is one press away, and the next entry opens in the editor of the last one.
    shell.click("Markdown");
    assert_eq!(mode(&mut shell), Mode::Markdown);
    shell.expect_contains("A table cannot hold the words in “Gear”: ");
    shell.capture("library-form__03-words-outside-a-table__1200x800");
    shell.click("Discard words in Gear");
    assert!(!shell.library_dirty());

    // A copy at a conflict includes the Markdown and every field outside it.
    shell.click("Undo discard of Gear in Captain Varra");
    shell.click("Edit");
    shell.scroll_into_view(field("Immunities").as_str());
    shell.replace_in(field("Immunities").as_str(), "Cold from [[Winter");
    shell.click("Markdown");
    shell.click("Markdown editor");
    shell.press("ctrl-end");
    shell.type_text(SECOND_WORDS);
    let draft = shell.library_draft();
    assert!(draft.contains(SECOND_WORDS));
    let size = shell.size();
    assert!(shell.close_window());
    let disk = format!("{after}\nEdited elsewhere.\n");
    std::fs::write(&file, &disk).unwrap();
    let mut shell = shell.restart_after_close("library-form", size);
    shell.show_page(Page::Library);
    if !shell.has_target("Copy my draft") {
        open(&mut shell, "Captain Varra");
    }
    let gear = "Gear: A map to [[Cinder";
    let immunities = "Immunities: Cold from [[Winter";
    let whole = format!("{draft}\n\n{gear}\n\n{immunities}");
    shell.click("Copy my draft");
    shell.expect_clipboard(&whole, "copy the whole draft before taking the file");
    shell.expect_words(gear);
    shell.expect_words(immunities);
    shell.capture_step("library-form__03a-conflict-with-two-unfinished-fields");
    shell.screen_reader();
    for label in ["Gear", "Immunities"] {
        shell.accessible("Button", &format!("Discard words in {label}"));
    }
    shell.click("Discard words in Gear");
    shell.click("Copy my draft");
    shell.expect_clipboard(
        &format!("{draft}\n\n{immunities}"),
        "only Gear was discarded",
    );
    shell.click("Undo discard of Gear in Captain Varra");
    shell.expect_words(gear);
    shell.click("Discard words in Immunities");
    shell.click("Copy my draft");
    shell.expect_clipboard(
        &format!("{draft}\n\n{gear}"),
        "only Immunities was discarded",
    );
    shell.click("Undo discard of Immunities in Captain Varra");
    shell.expect_words(immunities);
    shell.click("Discard words in Gear");
    shell.click("Discard words in Immunities");
    shell.click("Copy my draft");
    shell.expect_clipboard(&draft, "both unfinished fields are gone");
    shell.click("Undo discard of Immunities in Captain Varra");
    shell.press("ctrl-z");
    shell.expect_words(gear);
    shell.expect_words(immunities);
    shell.click("Copy my draft");
    shell.expect_clipboard(&whole, "the earlier discard still has its own Undo");
    assert_eq!(read(&file), disk);
    shell.click("Use disk version");
    loaded(&mut shell);
    assert!(!shell.library_dirty());
    shell.click("Undo discard of Captain Varra");
    assert_eq!(shell.library_draft(), draft);
    shell.click("Copy my draft");
    shell.expect_clipboard(&whole, "Undo restores both fields with their Markdown");
    assert_eq!(read(&file), disk);
    shell.expect_no_target(
        "Overwrite with my draft",
        "fix both fields before replacing the file",
    );
    shell.expect_contains("Resume editing leaves the file unchanged.");
    shell.click("Resume editing");
    shell.update_app(|app| app.lookup.files_changed = true);
    shell.expect_no_target("Resume editing", "the same file lets the DM keep editing");
    let disk = format!("{disk}Another change while fixing the fields.\n");
    std::fs::write(&file, &disk).unwrap();
    shell.focus_window_again();
    shell.expect_unclipped("Resume editing");
    shell.click("Copy my draft");
    shell.expect_clipboard(&whole, "another file change kept both unfinished fields");
    shell.click("Resume editing");
    assert_eq!(mode(&mut shell), Mode::Form);
    assert_eq!(read(&file), disk);
    assert_eq!(shell.library_draft(), draft);
    for (label, words) in [
        ("Gear", "A map to [[Cinder]]"),
        ("Immunities", "Cold from [[Winter]]"),
    ] {
        shell.scroll_into_view(field(label).as_str());
        shell.replace_in(field(label).as_str(), words);
        assert!(shell.library_draft().contains(words));
    }
    shell.press("ctrl-s");
    assert_eq!(read(&file), disk);
    let corrected = shell.library_draft();
    shell.click("Overwrite with my draft");
    shell.expect_focus(Query::menu("Cancel"));
    let newer = format!("{disk}Another outside edit.\n");
    std::fs::write(&file, &newer).unwrap();
    shell.click(Query::menu("Replace file"));
    assert_eq!(read(&file), newer);
    assert_eq!(shell.library_draft(), corrected);
    shell.expect_unclipped("Library file comparison");
    shell.click("Use disk version");
    loaded(&mut shell);
    shell.click("Markdown");
    open(&mut shell, "Ashfall");
    shell.press("ctrl-e");
    assert_eq!(mode(&mut shell), Mode::Markdown);
    shell.click("Edit");
    shell.click("Suggestions for Level");
    shell.click(Query::menu("4"));
    assert!(shell.library_draft().contains("| Level | 4 |"));
    shell.scroll_into_view(field("Ritual").as_str());
    shell.click("Suggestions for Ritual");
    shell.click(Query::menu("Yes"));
    assert!(shell.library_draft().contains("| Ritual | Yes |"));
    shell.scroll_into_view("Description");
    shell.capture("library-form__02-spell__1200x800");
    let check_conflict = |shell: &mut Shell, duration: &str| {
        let spell = shell.read_app(|app| app.library.open_file()).unwrap();
        let saved = read(&spell);
        shell.scroll_into_view(field("Concentration").as_str());
        shell.click("Suggestions for Concentration");
        shell.click(Query::menu("No"));
        shell.settle();
        let draft = shell.library_draft();
        assert!(draft.contains(duration));
        assert!(draft.contains("| Concentration | No |"));
        shell.expect_contains("Duration says Concentration");
        shell.press("ctrl-s");
        shell.settle();
        assert_eq!(read(&spell), saved);
        assert_eq!(shell.library_draft(), draft);
    };
    check_conflict(&mut shell, "| Duration | Concentration, up to 1 minute |");
    shell.click("Markdown");
    shell.expect_contains("Duration says Concentration");
    shell.click("Edit");
    shell.scroll_into_view(field("Concentration").as_str());
    shell.click("Suggestions for Concentration");
    shell.click(Query::menu("Yes"));
    assert!(!shown(&mut shell, "Duration says Concentration"));
    shell.click("Discard");
    // An entry with no values to fill in has its Markdown only.
    open(&mut shell, "Ash Exposure");
    shell.expect_no_target("Edit", "a rule has no form");
    shell.press("ctrl-e");
    assert_eq!(mode(&mut shell), Mode::Markdown);
    open(&mut shell, "Aboleth");
    shell.expect_no_target("Edit", "a built-in entry is read only");

    // This spell in the book has no comma after Concentration.
    open(&mut shell, "Protection from Evil and Good");
    reader_action(&mut shell, "Copy to…");
    wait_for_copy_plan(&mut shell);
    shell.click("Copy");
    wait_for_copy(&mut shell);
    if mode(&mut shell) != Mode::Form {
        shell.click("Edit");
    }
    check_conflict(&mut shell, "| Duration | Concentration up to 10 minutes |");
    shell.scroll_into_view(field("Concentration").as_str());
    shell.expect_unclipped("Save entry");
    shell.capture("library-form__04-protection-duration__1200x800");
    let tip = "Suggestions for Concentration";
    let button = shell.expect_unclipped(tip);
    let clear = |shell: &mut Shell| {
        let warning = shell
            .unique_text(|line, at| {
                line.contains("Duration says Concentration") && at.top() >= button.bottom()
            })
            .expect("the error under Concentration")
            .1;
        let hint = shell
            .text_bounds(|words| words == tip)
            .expect("the suggestion hint");
        hint.bottom() <= warning.top()
    };
    let focus = clear(&mut shell);
    shell.click(field("Concentration").as_str());
    shell.hint_at(button.center(), tip);
    shell.capture_step("library-form__04a-hover-concentration");
    let hover = clear(&mut shell);
    assert!(
        focus && hover,
        "the warning must stay clear of the hint with focus ({focus}) or hover ({hover})"
    );
}

/// A wide window puts the words beside the values, and a higher one shows more of both.
#[test]
fn the_form_uses_the_window() {
    let views = crate::gui::harness::layout(
        "library-form-layout",
        Seed::Campaign,
        |shell| {
            library(shell);
            search(shell, "Cinder Wolf");
            open_row(shell, "Cinder Wolf · ");
            shell.click("Edit");
        },
        |shell| {
            let wolf = shell.target_starting("Cinder Wolf · ");
            let row = shell.expect_unclipped(&wolf);
            let facts = shell
                .drawn_words()
                .into_iter()
                .find(|(words, at)| row.contains(&at.center()) && words.starts_with("Creature · "))
                .expect("the creature facts")
                .0;
            assert!(shell.drawn_in(row).contains("Ashen Marches"));
            if shell.size().width <= px(1200.) {
                assert_eq!(facts, "Creature · CR 1 · AC 13…");
            } else {
                assert!(facts.contains("Max HP 22"), "{facts}");
            }
            let name = shell.expect_unclipped("id:library-field-Name");
            let size = shell.expect_unclipped("id:library-field-Size");
            let kind = shell.expect_unclipped("id:library-field-Type");
            assert_eq!(size.top(), kind.top(), "two values share a line");
            let words = shell.bounds("Traits, actions and other text");
            let beside = words.is_some_and(|words| words.left() >= name.right());
            let mut shown = |label: &&str| {
                let bottom = shell.size().height;
                let field = shell.bounds(format!("id:library-field-{label}").as_str());
                field.is_some_and(|field| field.bottom() <= bottom)
            };
            let labels = ["Name", "Size", "Hit Points", "Str", "Senses", "Challenge"];
            let visible = labels.iter().filter(|label| shown(label)).count();
            let source = shell.library_draft();
            let custom = source.replace("| Dex | 15 | +2 |  |", "| Dex | 15 | +2 | +5 |");
            assert_ne!(source, custom);
            shell.update_and_notify(move |root| root.app.library.edit_draft(&custom));
            shell.scroll_into_view("id:library-field-Dex");
            shell.replace_in("id:library-field-Dex", "18");
            shell.replace_in("id:library-field-Str", "17");
            shell.settle();
            assert!(shell.library_draft().contains("| Dex | 18 | +4 | +5 |"));
            shell.scroll_into_view("id:library-field-Skills");
            shell.expect_contains("Dex save stays +5");
            shell.expect_unclipped("id:library-field-Dex");
            shell.capture_layout("library-form-kept");
            for label in ["Gear", "Immunities"] {
                let field = format!("id:library-field-{label}");
                shell.scroll_into_view(&field);
                shell.replace_in(&field, "Cold from [[Winter");
            }
            let file = shell.read_app(|app| app.library.open_file()).unwrap();
            std::fs::write(&file, format!("{}\nEdited elsewhere.\n", read(&file))).unwrap();
            shell.focus_window_again();
            shell.expect_unclipped("Resume editing");
            shell.expect_unclipped("Use disk version");
            shell.expect_no_target("Overwrite with my draft", "two fields need a correction");
            let room = shell.expect_unclipped("Library file comparison").size;
            shell.capture_layout("library-form-unfinished-conflict");
            (beside, visible, room)
        },
    );
    assert!(!views.minimum.0 && !views.compact.0);
    assert!(views.desktop.0 && views.full_4k.0, "the words stand beside");
    assert!(views.minimum.1 < views.desktop.1, "{views:?}");
    assert_eq!(views.tall.1, 6, "a high window shows each value");
    assert!(views.minimum.2.height < views.narrow.2.height);
    assert!(views.compact.2.width < views.desktop.2.width);
    assert!(views.desktop.2.height < views.tall.2.height);
    assert!(views.tall.2.width <= views.full_4k.2.width);
}

#[test]
fn spell_conflict_layout() {
    let views = crate::gui::harness::layout(
        "library-spell-conflict",
        Seed::Campaign,
        |shell| {
            library(shell);
            search(shell, "Ashfall");
            open_row(shell, "Ashfall · ");
            shell.click("Edit");
            shell.scroll_into_view("id:library-field-Concentration");
            shell.click("Suggestions for Concentration");
            shell.click(Query::menu("No"));
            shell.scroll_into_view("id:library-field-Concentration");
        },
        |shell| {
            let name = shell.expect_unclipped("id:library-field-Name");
            let duration = shell.expect_unclipped("id:library-field-Duration");
            assert_eq!(
                duration.size.width, name.size.width,
                "read the full duration"
            );
            shell.expect_contains("Duration says Concentration");
            shell.expect_unclipped("Save entry");
            shell.expect_unclipped("Suggestions for Concentration");
            let field = shell.expect_unclipped("id:library-field-Concentration");
            let words = shell.bounds("Description");
            let beside = words.is_some_and(|words| words.left() >= field.right());
            let height = words.map_or(px(0.), |words| {
                words.bottom().min(shell.size().height) - words.top()
            });
            (beside, height)
        },
    );
    assert!(!views.compact.0 && views.desktop.0 && views.full_4k.0);
    assert!(
        views.minimum.1 < views.compact.1 && views.compact.1 < views.narrow.1,
        "{views:?}"
    );
    assert!(
        views.desktop.1 < views.tall.1 && views.tall.1 == views.full_4k.1,
        "{views:?}"
    );
}

#[test]
fn package_to_table() {
    let mut shell = Shell::new("package-to-table", Seed::Campaign);
    shell.click_through(&["id:nav-Encounters", "New encounter"]);
    assert!(shell.encounter_editor_open());
    library(&mut shell);
    manage_packages(&mut shell);
    assert!(shell.read_app(|app| app.library.form == crate::library::Form::Packages));
    shell.clip("Copper Coast".to_owned());
    shell.press("ctrl-v");
    shell.capture("package-to-table__01-create-package-location__1200x800");
    shell.expect_unclipped("Create package");
    shell.press("enter");
    loaded(&mut shell);
    shell.type_text("Copper Drake");
    shell.capture("package-to-table__02-new-entry-used-by-default__1200x800");
    shell.click("Create entry");
    loaded(&mut shell);
    shell.expect_library_entry("Copper Drake");
    let file = shell.read_app(|app| app.library.open_file()).unwrap();
    assert!(file.ends_with("Creatures/Copper Drake.md"));
    let saved = std::fs::read_to_string(&file).expect("the authored creature");
    assert!(!saved.contains("Describe the"));
    shell.expect_words("Not set yet: Armor Class, Hit Points, actions.");
    assert!(reader_shows(&mut shell, "Creatures/Copper Drake.md"));
    shell.capture("package-to-table__03-created-entry__1200x800");
    shell.click("Read");
    shell.expect_words("Not set yet: Armor Class, Hit Points, actions.");
    let empty = shell.texts().into_iter().filter(|(words, _)| words == "—");
    assert_eq!(empty.count(), 2, "Armor Class and Hit Points");
    shell.capture("package-to-table__03b-what-is-not-set__1200x800");
    shell.click("Add Armor Class");
    shell.expect_focus("id:library-field-Armor Class");
    shell.type_text("15");
    shell.press("ctrl-s");
    loaded(&mut shell);
    assert!(read(&file).contains("| Armor Class | 15 |"));
    shell.expect_words("Not set yet: Hit Points, actions.");
    // A later section must not stand in for a missing action.
    let saved = read(&file);
    let notes = format!("{saved}\n\n## Notes\n\nLook for the nest.\n");
    shell.update_and_notify(move |root| root.app.library.edit_draft(&notes));
    shell.capture_step("package-to-table__03c-notes-after-actions");
    shell.expect_words("Not set yet: Hit Points, actions.");
    let bite = format!("{saved}\n\nBite. Roll damage.\n\n## Notes\n\nLook for the nest.\n");
    shell.update_and_notify(move |root| root.app.library.edit_draft(&bite));
    shell.expect_words("Not set yet: Hit Points.");
    shell.update_and_notify(move |root| root.app.library.edit_draft(&saved));
    assert_eq!(shell.library_draft(), read(&file));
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
    assert!(shell.library_source_open());
    for (field, words) in [("Hit Points", "22"), ("Str", "18"), ("Dex", "14")] {
        shell.replace_in(format!("id:library-field-{field}").as_str(), words);
    }
    shell.click("id:library-save");
    loaded(&mut shell);
    shell.click("Read");
    assert!(!shell.library_source_open());
    let saved = read(&file);
    assert!(saved.contains("| Hit Points | 22 |") && saved.contains("| Str | 18 | +4 |"));
    // Actions in a list are actions too.
    let list = "- **Toll.** *Melee Attack Roll:* +6, reach 5 ft. *Hit:* 8 (1d8 + 4) Thunder damage.\n- **Echo (Recharge 5–6).** *Wisdom Saving Throw:* DC 12, each creature in a 15-foot Cone. *Failure:* 9 (2d8) Thunder damage.\n";
    std::fs::write(&file, format!("{}\n\n{list}", saved.trim_end())).unwrap();
    reload(&mut shell);
    for title in ["Toll", "Echo", "Recharge 5–6"] {
        shell.expect_words(title);
    }
    shell.capture("package-to-table__05-actions-in-a-list__1200x800");
    shell.type_in("id:library-new", "Copper Spark");
    shell.click_through(&["Kind of entry", "Spell", "Create entry"]);
    loaded(&mut shell);
    shell.expect_library_entry("Copper Spark");
    assert!(shell.library_source_open());
    shell.capture("package-to-table__06-new-spell-table-editor__1200x800");
    shell.click("Read");
    assert!(shell.read_app(|app| app.library.draft_text().contains("Describe the spell.")));
    shell.expect_no_target("Markdown editor", "Read closed the editor");
    assert!(
        reader_shows(&mut shell, "Describe the spell."),
        "the reader lays out the spell's words in view: {:?}",
        shell.visible_words().collect::<Vec<_>>()
    );
    let range = ["Range", "60 feet"].map(|part| shell.expect_text(part.into()));
    assert!(range[0].right() <= range[1].left() && range[0].center().y == range[1].center().y);
    assert!(!shell.shows_text("Spell · Level 1"));
    shell.click("id:nav-Encounters");
    shell.replace_in("Encounter name", "Copper Coast patrol");
    shell.click("Save and start");
    assert!(
        shell.read_app(|app| app.encounters.run().is_some_and(|run| run
            .state()
            .participants
            .iter()
            .any(|p| p.name == "Copper Drake"))),
        "the fight has the new creature"
    );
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
    assert!(!text.contains("wondrous item · artifact"), "{text}");
    let identity = text.find("(Requires Attunement)").expect("the book's line");
    assert!(identity < text.find("An orb is an etched crystal").unwrap());
    assert_eq!(text.matches("(Requires Attunement)").count(), 1, "{text}");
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
    shell.expect_no_target("Roll 1d20", "a level progression is not a die");
    shell.expect_no_target(
        "Your roll for Proficiency bonus",
        "the bonus goes with a level",
    );
    assert!(text.contains("Core Wizard Traits"), "{text}");
    assert!(text.contains("(A) 2 Daggers"), "{text}");
    let text = reader_text(&mut shell, "College of Lore");
    assert!(text.contains("Subclass features"), "{text}");
    assert!(text.contains("Cutting Words"), "{text}");
    let text = reader_text(&mut shell, "Barbarian");
    assert!(text.contains("Core Barbarian Traits"), "{text}");
    assert!(!text.contains("dnd2024:class_features/"), "{text}");
    assert!(line(&text, "Rage") < line(&text, "Relentless Rage"));
    assert_eq!(text.matches("Barbarian Features").count(), 1, "{text}");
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
        for expected in ["ARMOR CLASS", "STR", "SAVE", "Vampiric Connection."] {
            assert!(text.contains(expected), "{expected}: {text}");
        }
        let save = shell.expect_bounds("Dexterity save +5", "each save has its number");
        assert!(
            words
                .iter()
                .any(|(words, at)| words == "+5" && save.contains(&at.center())),
            "the number shows at {width}: {save:?}"
        );
        let tile = shell.expect_bounds("Umbral Dagger", "the Umbral Dagger tile");
        assert!(
            words
                .iter()
                .any(|(words, bounds)| words == "Umbral Dagger" && tile.contains(&bounds.origin)),
            "the tile shows its title at {width}: {tile:?}"
        );
        for duplicate in ["Creature data", "MOD SAVE", "AC 15"] {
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
fn comparing_creatures_keeps_each_readers_count() {
    use super::super::encounters::add_to::{self, From};
    let field = |panel| Query::under(panel, "How many to fight");
    let mut shell = Shell::sized("library-counts", Seed::Campaign, 1920., 1080.);
    shell.show_page(Page::Encounters);
    shell.type_in("New encounter", "Ford");
    library(&mut shell);
    search(&mut shell, "Cinder Wolf");
    open_row(&mut shell, "Cinder Wolf · ");
    shell.press("ctrl-k");
    shell.expect_index();
    shell.type_text("Aboleth");
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Aboleth"));
    let values = |shell: &mut Shell| {
        shell.settle();
        shell.read(|root| {
            let library = root.app.library.open_id().unwrap();
            let lookup = root.app.lookup.current_id().unwrap();
            (
                add_to::count(root, From::Library, library).ok(),
                add_to::count(root, From::Lookup, lookup).ok(),
            )
        })
    };
    shell.replace_in(field("library-page"), "3");
    shell.replace_in(field("lookup-panel"), "2");
    assert_eq!(values(&mut shell), (Some(3), Some(2)));
    shell.replace_in(field("library-page"), "");
    assert_eq!(values(&mut shell), (None, Some(2)));
    shell.press("escape");
    assert_eq!(values(&mut shell), (Some(3), Some(2)));
    shell.capture("library-counts__01-comparing__1920x1080");
    shell.expect_unclipped("Start a fight with 3 × Cinder Wolf");
    shell.expect_unclipped("Start a fight with 2 × Aboleth");
    shell.click("Add to Ford · 3 creatures");
    shell.click("Add 2 × Aboleth to Ford");
    let rows = |shell: &mut Shell| {
        shell.read_app(|app| {
            let draft = app.encounters.open.draft.as_ref().unwrap();
            draft
                .rows
                .iter()
                .filter_map(|row| {
                    let id = row.creature.as_ref()?.id?;
                    Some((id, row.number()))
                })
                .collect::<Vec<_>>()
        })
    };
    let (wolf, aboleth) = shell.read_app(|app| {
        (
            app.library.open_id().unwrap(),
            app.lookup.current_id().unwrap(),
        )
    });
    assert!(rows(&mut shell).ends_with(&[(wolf, 3), (aboleth, 2)]));
    shell.click("Undo add Aboleth");
    assert_eq!(rows(&mut shell).last(), Some(&(wolf, 3)));
    shell.replace_in(field("lookup-panel"), "");
    shell.replace_in(field("library-page"), "4");
    assert_eq!(values(&mut shell), (Some(4), None));
    shell.replace_in(field("library-page"), "101");
    shell.replace_in(field("lookup-panel"), "5");
    assert_eq!(values(&mut shell), (None, Some(5)));
    shell.replace_in(field("library-page"), "3");
    assert_eq!(values(&mut shell), (Some(3), Some(5)));
    shell.click("Close Lookup");
    shell.press("ctrl-k");
    assert_eq!(values(&mut shell), (Some(3), Some(1)));
    shell.replace_in(field("lookup-panel"), "2");
    shell.replace_in(crate::lookup::SEARCH_NAME, "Cinder Wolf");
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Cinder Wolf"));
    assert_eq!(values(&mut shell), (Some(3), Some(1)));
    shell.replace_in(field("lookup-panel"), "2");
    search(&mut shell, "Ember Cultist");
    open_row(&mut shell, "Ember Cultist · ");
    assert_eq!(values(&mut shell), (Some(1), Some(2)));
    search(&mut shell, "Cinder Wolf");
    open_row(&mut shell, "Cinder Wolf · ");
    assert_eq!(values(&mut shell), (Some(1), Some(2)));
    shell.replace_in(field("library-page"), "3");
    shell.click("Start a fight with 3 × Cinder Wolf");
    assert_eq!(shell.page(), Page::Run);
    assert_eq!(
        shell.read_run(|run| run
            .rows()
            .iter()
            .filter(|row| row.definition.id == wolf)
            .count()),
        3
    );
}

fn expect_delete_color(shell: &mut Shell) {
    let mut words = shell.expect_unclipped(Query::menu("Delete entry"));
    let icon = crate::gui::theme::S + crate::gui::theme::ICON_SLOT;
    words.origin.x += icon;
    words.size.width -= icon;
    let frame = shell.screenshot();
    assert!(shell.paints(&frame, words, crate::gui::theme::colors().destructive));
}

#[test]
fn reader_more_follows_the_open_file() {
    let mut previous_editor = px(0.);
    let mut sources = Vec::new();
    for (w, h) in [
        (960, 640),
        (960, 1080),
        (1200, 800),
        (1920, 1080),
        (1920, 2160),
        (3840, 2160),
    ] {
        let mut shell = Shell::sized("library-more", Seed::Campaign, w as f32, h as f32);
        let mut editor_beside_lookup = |shell: &mut Shell, previous: &mut gpui::Pixels| {
            sources.push(row_source(shell, "Cinder Wolf", "Ashen Marches"));
            shell.capture_step("library-more__source-on-hover");
            reader_action(shell, "Markdown");
            assert!(shell.library_source_open());
            let editor = shell.expect_unclipped("Markdown editor");
            assert!(editor.size.width >= *previous);
            *previous = editor.size.width;
            shell.capture(&format!("library-more__03-source-beside-lookup__{w}x{h}"));
            shell.press("ctrl-tab");
            assert!(!shell.library_source_open());
        };
        library(&mut shell);
        scope_label_fits(&mut shell, "This campaign can use");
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
        super::super::encounters::tests::count_has_three_digits(&mut shell, "How many to fight");
        let challenge = shell
            .text_bounds(|s| s == "Challenge")
            .expect("the last stat");
        let actions = shell
            .text_bounds(|s| s == "Actions")
            .expect("the rules heading");
        if w >= 1920 {
            assert!(actions.left() >= challenge.right() && actions.top() < challenge.top());
            assert!(shell.has_target("Open in Lookup"));
            shell.click("id:library-more");
            let rest = menu_items(&mut shell, "Delete entry");
            assert_eq!(rest, ["Delete entry"], "the whole toolbar fits");
            shell.capture(&format!("library-more__01-reader-actions__{w}x{h}"));
            shell.press("escape");
            shell.click("Open in Lookup");
            shell.expect_index();
            search(&mut shell, "Cinder Wolf");
            open_row(&mut shell, "Cinder Wolf · ");
            let art = shell.expect_unclipped("Ember Cultist");
            let title = shell.text_bounds(|text| text == "Ember Cultist").unwrap();
            shell.expect_unclipped("id:library-scope");
            shell.expect_unclipped(Query::under("library-page", "How many to fight"));
            shell.capture(&format!("library-more__02-beside-lookup__{w}x{h}"));
            let stat = |text: &str, at: gpui::Bounds<_>| {
                text == "Challenge" && at.left() > title.left() - crate::gui::theme::L
            };
            let stat = shell.unique_text(stat).expect("a stat in Lookup").1;
            assert_eq!(
                title.left(),
                stat.left(),
                "the name and the text have one edge"
            );
            assert!(
                art.right() - title.left() <= crate::gui::theme::READER_MEASURE,
                "the art stays beside its text: {art:?} {title:?}"
            );
            assert!(sections.is_some() && shell.has_target("column library_sections"));
            editor_beside_lookup(&mut shell, &mut previous_editor);
            continue;
        }
        assert!(actions.top() >= challenge.bottom() && actions.left() == challenge.left());
        shell.click("id:library-more");
        expect_delete_color(&mut shell);
        shell.capture(&format!("library-more__01-reader-actions__{w}x{h}"));
        shell.press("escape");
        open(&mut shell, "Cinder Wolf", "cinder_wolf");
        shell.update_unsettled(|root, window, cx| root.lookup_key(window, cx));
        shell.display_frame(std::time::Duration::from_millis(16));
        assert!(shell.lookup_open());
        let more = shell.expect_bounds("id:library-more", "More beside Lookup");
        if w == 1200 {
            assert!(sections.is_some());
            shell.expect_no_target(
                "column library_sections",
                "the reader keeps its width beside Lookup",
            );
            let section = shell.expect_unclipped("Section");
            let scope = shell.expect_unclipped("What the Library shows");
            assert!(section.top() >= scope.bottom());
            assert_eq!(scope_picker.top(), scope.top());
            shell.expect_unclipped("Start a fight with Cinder Wolf");
            assert_eq!(
                shell.read_root_window(crate::gui::SplatRoot::side_width),
                Some(crate::gui::theme::PANEL_MIN_WIDTH)
            );
        }
        scope_label_fits(&mut shell, "This campaign can use");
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
        assert!(room >= hint);
        shell.settle();
        shell.expect_unclipped(Query::under("library-page", "How many to fight"));
        if w == 960 {
            shell.screen_reader();
            let count = "How many to fight";
            shell.replace_in(count, "101");
            shell.click("id:library-more");
            shell.accessible(
                "MenuItem",
                "Start a fight with Cinder Wolf. Correct the creature count first.",
            );
            shell.accessible(
                "MenuItem",
                "Add Cinder Wolf to an encounter…. Correct the creature count first.",
            );
            shell.press("escape");
            shell.replace_in(count, "3");
        }
        shell.click("id:library-more");
        if w == 960 {
            shell.expect_unclipped(Query::menu("Start fight · 3 creatures"));
            shell.expect_unclipped(Query::menu("Add to encounter… · 3 creatures"));
            shell.accessible("MenuItem", "Start a fight with 3 × Cinder Wolf");
        }
        let compare = shell.expect_bounds("Open in Lookup", "More stays usable beside Lookup");
        assert!(compare.right() <= more.right());
        expect_delete_color(&mut shell);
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
            shell.expect_unclipped(&undo);
            shell.click(&undo);
            assert_eq!(shell.read_run(|run| run.state().participants.len()), before);
            shell.expect_no_target(&undo, "Undo ends the addition");
        }
    }
    assert_eq!(sources.len(), 6);
    assert!(
        sources.iter().all(|(_, clear)| *clear),
        "show all of Ashen Marches clear of the menu at all sizes: {sources:?}"
    );
}
