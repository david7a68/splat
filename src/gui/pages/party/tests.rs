//! Party: screenshots of the `party`, `party-bar-crowded` and `empty` scenarios' main
//! states, and the page's flows (choose a member, change the sheet's page, open an entry).
use crate::Page;
use crate::fixtures::Seed;
use crate::gui::harness::pointer;
use crate::gui::harness::{Query, Shell, layouts};
use crate::gui::kit::file::file_url;
use crate::gui::pages::lookup::tests::read;
use crate::gui::pages::reader::entry::quiet_frame;
use crate::gui::pages::run::tests::index_in;
use crate::gui::pages::run::tests_open::{read_fights, resume_saved};
use crate::gui::theme::{Type, TypeFace as _};
use gpui::{Bounds, Pixels, px};
use splat_campaign::file_batch::outside;
use splat_campaign::party_hp::fixture::{Told, told};
use splat_character::character::EntitySnapshot;
use splat_party::party::SHEETS_ASKED;

pub(crate) fn tab_to_entry(shell: &mut Shell, name: &str) {
    use crate::gui::kit::probe;
    shell.expect_bounds(name, "the sheet has this entry");
    let (bounds, view) = (0..24)
        .find_map(|_| {
            shell.press("tab");
            probe::focused().filter(|(focus, _)| Some(*focus) == probe::find(name))
        })
        .unwrap_or_else(|| panic!("Tab must reach {name}"));
    assert_eq!(bounds.intersect(&view), bounds, "the entry is visible");
}

impl Shell {
    #[track_caller]
    fn expect_member(&mut self, id: &str, reason: &str) {
        let current = self.read_app(|app| app.party.current().map(|member| member.to_string()));
        assert_eq!(current.as_deref(), Some(id), "{reason}");
    }

    /// The next read of this member's sheet, with `change` made to the last one.
    fn read_changed(&mut self, id: &str, change: impl FnOnce(&mut EntitySnapshot)) {
        self.update_app(|app| {
            let mut sheet = app.party.sheet(id).unwrap().clone();
            change(&mut sheet);
            app.party.take_read(sheet);
        });
    }

    /// The Party page of a signed-in DM, with the first sheet and its combat sync open.
    fn open_linked_party(&mut self) {
        self.update_app(|app| app.settings.simulate(crate::settings::Account::Connected));
        self.click("Party");
        self.wait_until("the first sheet and its combat sync", sheet_ready);
    }

    pub(crate) fn new_member(&mut self, name: &str, armor_class: &str, max_hp: &str) {
        self.click("New character…");
        for (field, words) in [
            ("Name", name),
            ("Armor class", armor_class),
            ("Maximum HP", max_hp),
        ] {
            self.replace_in(Query::under("party-hand-scroll:new", field), words);
        }
    }
}

/// The answer stands at the foot of the pane: who rolled what, the total and its dice. `roll` is how
/// a log names it (`Iselle Marrowind, Dagger: to hit`).
#[track_caller]
fn expect_answer(shell: &mut Shell, roll: &str, bonus: i64) -> Vec<(String, String)> {
    let rolled = shell.read_app(|app| (**app.number_preview().unwrap()).clone());
    assert!(rolled.detail.starts_with(roll), "{roll}: {rolled:?}");
    let (total, dice) = &rolled.totals[0];
    let total: i64 = total.split(' ').next().unwrap().parse().unwrap();
    let die = total - bonus;
    assert!((1..=20).contains(&die), "{rolled:?}");
    assert_eq!(*dice, format!("d20 {die} + {bonus}"));
    let line = shell.expect_unclipped("Roll result");
    let name = format!("{} · {}", rolled.entry, rolled.name);
    let totals = rolled.totals.iter().flat_map(|(total, dice)| [total, dice]);
    for words in totals.chain([&name]) {
        let inside = |text: &str, at: Bounds<_>| text == words && line.contains(&at.center());
        assert!(shell.unique_text(inside).is_some(), "{words} in {line:?}");
    }
    rolled.totals
}

/// The form of a new character closed, and its button has the keyboard.
#[track_caller]
fn expect_form_closed(shell: &mut Shell) {
    assert!(shell.read_app(|app| {
        app.party
            .by_hand
            .form
            .as_ref()
            .is_none_or(|f| f.id().is_some())
    }));
    let add = shell.expect_unclipped("New character…");
    assert_eq!(keyboard(), Some(add), "New character… has the keyboard");
}

fn keyboard() -> Option<gpui::Bounds<gpui::Pixels>> {
    crate::gui::kit::probe::focused().map(|(at, _)| at)
}

fn party(name: &str) -> Shell {
    let mut shell = Shell::new(name, Seed::Campaign);
    shell.click("Party");
    assert_eq!(shell.page(), Page::Party);
    // The party's sheets are read in the background.
    shell.wait_until("the party's members and the first sheet", |root| {
        !root.app.party.reader.members.is_empty() && sheet_ready(root)
    });
    shell
}

/// The list and the first sheet; a press on another member opens their sheet; the sheet's
/// tabs change its page; a spell row opens its words.
#[test]
fn list_and_sheet() {
    let mut shell = party("party");
    let with_temp =
        crate::gui::kit::probe::unique_name(|name| name.starts_with("Brannoch Vale · "))
            .expect("Brannoch's row");
    assert!(
        with_temp.contains(" · HP 58/62 · Temp HP 5 · from the sheet · AC 19 · Passive "),
        "the row speaks the shield value in play order: {with_temp}"
    );
    shell.capture("party__01-list-and-sheet__1200x800");
    let members = shell.read_app(|app| {
        app.party
            .reader
            .members
            .iter()
            .map(|member| member.id.clone())
            .collect::<Vec<_>>()
    });
    shell.update_app(|app| {
        let party = &mut app.party;
        let [a, b] = [0, 1].map(|i| party.sheet(&members[i]).unwrap().definition.splat_id);
        let bridge = Told::fight(1, 1, "Bridge", &[(a, (7, 1))]);
        let cave = Told::fight(2, 2, "Cave", &[(b, (4, 0))]);
        party.set_story(told(&[bridge, cave], true));
    });
    // Most HP is from the sheets. Two cards name another source, beside the class and level.
    for words in ["Fighter 6", "HP from Bridge", "Wizard 6", "HP from Cave"] {
        shell.expect_words(words);
    }
    let row = shell.target_starting("Iselle Marrowind · ");
    assert!(row.contains("HP 4/38 · Bloodied · after Cave"), "{row}");
    assert!(
        row.ends_with(" · HP from Cave"),
        "the hint has the source: {row}"
    );
    shell.capture("party__01b-hp-by-character__1200x800");
    shell.expect_words("Offline · 3 h ago · Sync paused");
    // Beside Lookup the sheet stands alone, with no card to name its source.
    shell.click(&row);
    shell.press("ctrl-k");
    shell.expect_words("Offline · 3 h ago · Sync paused · HP from Cave");
    expect_sheet_source(&mut shell, "HP from Cave");
    shell.capture("party__01c-offline-sheet-source__1200x800");
    shell.press("escape");
    shell.update_app(|app| {
        app.party.set_story(Default::default());
    });
    shell.click(&format!("id:party-member-{}", members[1]));
    shell.expect_member(&members[1], "selected member");
    shell.click(&format!("id:party-member-{}", members[0]));
    shell.press("down alt-left");
    shell.expect_member(&members[1], "Back returns to the last opened sheet");
    // The pressed row has the keyboard's place: Up and Enter open the first member, by id.
    focus_ribbon(&mut shell);
    shell.press("up");
    shell.capture("party__03-member-focused__1200x800");
    shell.press("enter");
    shell.expect_member(&members[0], "Up and Enter open the first member");
    shell.expect_no_target("Filter spells", "a fighter has no spells");
    shell.click("Equipped Plate Armor");
    shell.expect_words("Heavy armor. AC 18.");
    shell.capture("party__03b-equipped-item__1200x800");
    shell.click("Equipped Plate Armor");
    shell.click(&format!("id:party-member-{}", members[1]));
    for (tab, page, step) in [
        ("Stat block", 0, "04-page-stat-block"),
        ("Equipment", 3, "06-page-equipment"),
        ("Background", 5, "08-page-background"),
    ] {
        shell.click(tab);
        assert_eq!(shell.read(|root| root.pages.party.page), page, "{tab}");
        if tab == "Stat block" {
            shell.expect_unclipped("Shield");
            assert!(!shell.shows_text("Prepared"));
        }
        shell.capture(&format!("party__{step}__1200x800"));
        if tab == "Stat block" {
            tab_to_entry(&mut shell, "Dagger");
            shell.press("enter");
            shell.expect_unclipped("Roll result");
            shell.capture("party__04b-attack-preview__1200x800");
        }
        if tab == "Equipment" {
            let title = "Spellbook of the Silver Order of the Watchers at the Northern Gate";
            let rename = |shell: &mut Shell, name: &str| {
                shell.read_changed(&members[1], |sheet| {
                    sheet.source.raw["inventory"][0]["definition"]["name"] = name.into();
                });
            };
            rename(&mut shell, title);
            let heading = shell.expect_unclipped(&format!("{title} · Equipped"));
            let quantity = shell.expect_unclipped(&format!("Change {title}"));
            assert!(heading.right() <= quantity.left());
            let words = shell.drawn_in(heading);
            assert!(
                words.contains("Spellbook") && words.contains("Gate"),
                "{words}"
            );
            shell.capture("party-equipment-long-name__1200x800");
            let edge = gpui::point(heading.right() - crate::gui::theme::S, heading.center().y);
            shell.click_at(edge);
            shell.expect_words("Holds your Wizard spells.");
            shell.click_at(edge);
            rename(&mut shell, "Spellbook");
        }
    }
    shell.click("Stat block");
    // Eight attacks, one with no roll, and actions of which a trait says one in the same words.
    shell.read_changed(&members[1], |sheet| {
        sheet.source.raw["customActions"] = serde_json::json!([
            {"name": "Disengage"},
            {"name": "Scholar", "description": "Gain Expertise in one skill"},
            {"name": "Arcane Recovery", "description": "Take back three levels of slots."},
            {"name": "Burn", "description": "Deal 2d6 + 3 fire damage."},
        ]);
        sheet.source.raw["feats"] = serde_json::json!([
            {"name": "Burn", "description": "Deal 2d6 + 3<br>fire damage."},
        ]);
        sheet.source.raw["spells"]["class"][1]["definition"]["concentration"] = false.into();
        add_cantrip(sheet);
        for n in 1..=7 {
            sheet.character.attacks.push(serde_json::json!({
                "name": format!("Spark {n}"), "toHit": 4,
                "damage": {"value": {"diceString": "1d6"}, "type": "Fire"}
            }));
        }
        sheet
            .character
            .attacks
            .push(serde_json::json!({"name": "No roll"}));
    });
    let attacks = |shell: &mut Shell, why: &str| {
        shell.expect_bounds("Dagger", why);
        for n in 1..=7 {
            shell.expect_bounds(&format!("Spark {n}"), why);
        }
    };
    attacks(&mut shell, "each attack has a tile");
    shell.expect_no_target("No roll", "an attack with no roll has no tile");
    shell.type_in("Filter this page", "fire bolt");
    shell.expect_unclipped("Fire Bolt");
    shell.expect_no_target("Dagger", "the filter hides the first tile");
    shell.capture("party__04c-filtered-attack__1200x800");
    shell.replace_in("Filter this page", "2d10");
    shell.expect_unclipped("Fire Bolt");
    shell.replace_in("Filter this page", "disengage");
    shell.expect_words("Disengage (Custom action)");
    shell.replace_in("Filter this page", "gain expertise");
    shell.expect_bounds("Party traits", "the trait says the words");
    shell.expect_no_target("Party actions", "its action does not say them again");
    shell.replace_in("Filter this page", "3 fire damage");
    shell.expect_bounds("Party traits", "a line break is a space");
    shell.expect_no_target("Party actions", "its action does not say them again");
    shell.replace_in("Filter this page", "three levels");
    shell.expect_contains("Take back three levels of slots.");
    shell.expect_bounds("Party actions", "the action says them");
    shell.expect_no_target("Party traits", "the trait of the same name has other words");
    shell.replace_in("Filter this page", "illusion");
    shell.expect_unclipped("Ash Veil · 30 ft · Action · Concentration · School: Illusion");
    shell.replace_in("Filter this page", "concentration");
    shell.expect_bounds("Cantrips 1", "a negative concentration fact is not a match");
    shell.replace_in("Filter this page", "not on this sheet");
    shell.expect_words("No actions, spells or traits match “not on this sheet”.");
    shell.expect_unclipped("Clear sheet search");
    shell.click("Clear the search");
    attacks(&mut shell, "clearing restores the available tiles");
    shell.click("Stat block");
    // Offline, the connection link replaces Refresh.
    shell.expect_unclipped("Connect D&D Beyond");
    shell.expect_no_target("Refresh party", "one way to connect");
    shell.expect_words("Offline · 3 h ago · Sync paused");
    shell.update_app(|app| {
        let id = app.party.selected_sheet().unwrap().to_owned();
        let mut locked = app.party.sheet(&id).unwrap().clone();
        locked.source.raw["canEdit"] = false.into();
        app.party.take_read(locked);
    });
    shell.expect_words("Offline · 3 h ago · Sync paused · Read only");
    shell = shell.reopen("party");
    shell.wait_until("the roster on restart", sheet_ready);
    shell.expect_member(&members[1], "the second sheet opens again after a restart");
    // The cache can lack the sheet of this member. Only the roster says who left.
    let campaign = shell.campaign().id;
    let cache = crate::hermetic::character_cache().unwrap();
    let remote = crate::fixtures::REMOTE_CAMPAIGN;
    cache.save_roster(campaign, remote, &members[..1]).unwrap();
    let all = shell.read_app(|app| app.party.reader.members.clone());
    shell = shell.reopen("party");
    shell.wait_until("the first sheet on restart", sheet_ready);
    shell.expect_member(&members[0], "the only sheet in the cache");
    shell.update_app(|app| app.party.reader.simulate_roster(all));
    shell.expect_member(&members[1], "the roster has the saved member");
    shell.update_app(|app| {
        let reader = &mut app.party.reader;
        reader.simulate_roster(vec![reader.members[0].clone()]);
    });
    shell.wait_until("the replacement roster", sheet_ready);
    shell.expect_member(&members[0], "the remembered character left this party");
    shell.press("ctrl-k");
    shell.expect_index();
    read(&mut shell, "Iselle Marrowind");
    shell.expect_words("Character · Sheet read 3 h ago");
    shell.expect_unclipped("Open in Library");
    shell.press("ctrl-k escape");
    // With no sheet in the cache the page opens the form of a member made by hand. That is no
    // choice of the DM, so the saved member comes back with the roster. A changed form is one.
    shell.new_member("Ana Hand", "15", "22");
    shell.press("ctrl-s");
    let ana = shell.read_app(|app| app.party.by_hand.members()[0].id.to_string());
    shell.click(&format!("id:party-member-{}", members[0]));
    let all = shell.read_app(|app| app.party.reader.members.clone());
    for (changes, open) in [(false, &members[0]), (true, &ana)] {
        cache.save_roster(campaign, remote, &[]).unwrap();
        shell = shell.reopen("party");
        shell.expect_member(&ana, "the only member that Splat has");
        shell.expect_bounds("Level", "the page opened the form");
        if changes {
            shell.replace_in("Level", "4");
        }
        let all = all.clone();
        shell.update_app(|app| app.party.reader.simulate_roster(all));
        if changes {
            shell.click("Discard");
        }
        shell.expect_member(open, &format!("the roster comes, changes: {changes}"));
    }
}

fn expect_sheet_source(shell: &mut Shell, source: &str) {
    let header = shell.expect_unclipped("Page header");
    let news = shell.drawn_in(header);
    assert!(news.contains("Offline · 3 h ago"), "{news}");
    let numbers = shell.expect_unclipped("Sheet comparisons");
    let from = shell.expect_text(source.into());
    assert_eq!(from.left(), numbers.left());
    assert!((from.top() - numbers.bottom()).abs() <= crate::gui::theme::XS);
    assert!(shell.drawn_in(from).contains(source), "the source is whole");
}

#[test]
fn party_hp_after_delete_layout() {
    use crate::gui::pages::sessions::tests::play_new_session;
    const FROM: &str = "HP from the long rest";
    let views = crate::gui::harness::layouts("party-hp-after-delete", Seed::Campaign, |shell| {
        shell.update_app(play_new_session);
        shell.click("Party");
        shell.wait_until("the first sheet", sheet_ready);
        shell.new_member("Ana Hand", "15", "22");
        shell.press("ctrl-s");
        let ana = shell.read_app(|app| app.party.by_hand.members()[0].id.to_string());
        shell.click_through(&["Rest party", "Rest party (long, full HP)"]);
        shell.press("ctrl-k");
        to_list(shell);
        let first = |shell: &mut Shell| {
            focus_ribbon(shell);
            shell.press("home enter");
            shell.expect_member("9100001", "the first linked sheet");
        };
        first(shell);
        shell.expect_unclipped("party-sheet-body");
        // A new character covers a linked sheet. Delete selects the other
        // manual member, whose form does not open by itself on a narrow page.
        shell.new_member("Bex Hand", "14", "18");
        shell.press("ctrl-s");
        shell.click("Delete Bex Hand");
        shell.expect_member(&ana, "the neighbouring member becomes current");
        let narrow = shell.size().width <= px(1200.);
        let list = |shell: &mut Shell, undo| {
            let members = shell.expect_unclipped("Party members");
            if narrow {
                shell.expect_no_target("Back to the party", "the list is open");
                let from = shell.expect_text(FROM.into());
                assert!(
                    from.bottom() <= members.top(),
                    "the common source heads the list"
                );
                assert!(shell.drawn_in(from).contains(FROM));
                assert_eq!(shell.has_target("Bex Hand HP"), undo);
            }
            members.size
        };
        shell.capture_layout("party-hp-after-delete");
        let members = list(shell, false);
        shell.click("Undo delete Bex Hand");
        shell.capture_layout("party-hp-after-undo");
        list(shell, true);
        first(shell);
        shell.capture_layout("party-hp-after-rest");
        if narrow {
            expect_sheet_source(shell, FROM);
        }
        (shell.expect_unclipped("party-sheet-body").size, members)
    });
    let sheets = views.map(|view| view.0);
    assert!(
        sheets.minimum.height < sheets.narrow.height && sheets.desktop.height < sheets.tall.height
    );
    assert!(sheets.narrow.width < sheets.desktop.width && sheets.tall.width < sheets.full_4k.width);
    let lists = views.map(|view| view.1);
    assert!(
        lists.minimum.height < lists.narrow.height && lists.minimum.width < lists.compact.width
    );
}

#[test]
fn selecting_a_sheet_paragraph_keeps_words_out_of_notes() {
    use crate::gui::pages::sessions::tests::{note_words, play_new_session};
    let mut shell = Shell::sized("party-select", Seed::Campaign, 1920., 1080.);
    shell.update_app(play_new_session);
    shell.open_linked_party();
    shell.press("ctrl-j");
    assert!(shell.notes_open());
    shell.click("Background");
    let words = shell
        .text_bounds(|s| s.starts_with("Years before the road"))
        .unwrap();
    let at = |dx| gpui::point(words.left() + px(dx), words.top() + px(8.));
    let before = note_words(&mut shell);
    shell.clip("Stray.".to_owned());
    shell.drag(at(1.), at(96.));
    shell.press("ctrl-v");
    assert_eq!(
        note_words(&mut shell),
        before,
        "selecting a paragraph does not choose Notes"
    );
    shell.press("ctrl-c");
    assert!(
        shell
            .clipboard_text()
            .is_some_and(|s| s.starts_with("Years"))
    );
}

fn fill_party(shell: &mut Shell, count: usize) {
    shell.update_app(|app| {
        let members = &mut app.party.reader.members;
        let last = members.pop().unwrap();
        for n in members.len()..count - 1 {
            members.push(splat_party::party_sync::Member {
                id: (9200000 + n).to_string(),
                name: format!("Player {n}"),
                level: Some(3),
            });
        }
        members.push(last);
        app.party.reader.glances_changed();
    });
}

/// A full party overflows at every window width. Keep both ends real sheets:
/// a jump, wheel or key must reach the same sheet as a click.
fn full_ribbon(shell: &mut Shell) {
    shell.open_linked_party();
    fill_party(shell, 80);
    spend_wizard(shell);
    shell.click_starting("Iselle Marrowind · ");
}

fn spend_wizard(shell: &mut Shell) {
    shell.read_changed("9100002", |wizard| {
        for (level, left, max) in [(1, 3, 4), (2, 0, 3), (3, 2, 2)] {
            let key = format!("spell_slots_{level}");
            wizard.definition.splat_resources.insert(
                key.clone(),
                splat_content::combat::Pool {
                    name: format!("Level {level} spell slots"),
                    level: Some(level),
                    kind: Some("spell_slot".to_owned()),
                    initial: None,
                    max,
                },
            );
            wizard.initial.resources.insert(key, left);
        }
        let raw = wizard.source.raw.as_object_mut().unwrap();
        raw.insert(
            "spellSlots".into(),
            serde_json::json!([{"level": 1, "used": 1}, {"level": 2, "used": 3}]),
        );
    });
}

/// The sheet at the six sizes: the ribbon, the scores, the skills in reading order, the
/// actions and the spells keep clear of each other, and a larger window shows more.
#[test]
fn linked_sheet_layout() {
    let views =
        crate::gui::harness::layout("party-overview", Seed::Campaign, full_ribbon, |shell| {
            let view = shell.expect_unclipped("party-sheet-body");
            let ribbon = shell.expect_unclipped("Party members");
            let bag = shell.expect_unclipped("Party inventory");
            // At 3840 no other page is left, so no tab shows.
            let tab = if shell.size().width < px(3840.) {
                shell.expect_unclipped("Stat block")
            } else {
                shell.expect_no_target("Stat block", "one page needs no tab");
                view
            };
            shell.expect_unclipped("Rest party");
            // The numbers of a card end at one edge, and only a card with a menu keeps room for it.
            let mut part = |name: &str, part| shell.expect_unclipped(&format!("{name} {part}"));
            let cards = ["Brannoch Vale", "Iselle Marrowind", "Kestrel Dunmoor"];
            let ends = cards.map(|name| ["AC", "DC"].map(|it| part(name, it).right()));
            for [ac, dc] in ends {
                assert!((ac - dc).abs() < px(1.), "{ends:?}");
            }
            let next = part("Iselle Marrowind", "HP").left();
            assert!(
                (next - ends[0][0] - crate::gui::theme::S * 2.).abs() < px(1.),
                "{ends:?} {next}"
            );
            if shell.size().width >= px(1920.) {
                // A sheet that was never read says so once.
                let names = ["Iselle Marrowind name", "Player 5 name"];
                let names = names.map(|name| shell.expect_unclipped(name));
                assert_eq!(names[0].top(), names[1].top());
                shell.expect_no_target("Player 5 AC", "no value is known");
            }
            assert!(ribbon.right() <= bag.left() && ribbon.bottom() <= tab.top());
            let read = "Last read 3 h ago";
            let needs = shell.read_window(|window, _| {
                crate::gui::kit::measure::width(window, crate::gui::theme::Type::Small, read)
            });
            let shown = shell.text_bounds(|text| text == read);
            let shown = shown.expect("the header gives the age of the read");
            assert!(shown.size.width + px(1.) >= needs, "it is not cut");
            let order = shell.read_app(|app| {
                let party = &app.party;
                splat_party::party::skill_order(
                    party.sheet(party.selected_sheet().unwrap()).unwrap(),
                )
            });
            let visible = if shell.size().height == px(640.) {
                16
            } else {
                18
            };
            let skills: Vec<_> = order[..visible]
                .iter()
                .map(|index| shell.expect_unclipped(&format!("party-skill-row-{index}")))
                .collect();
            let score = shell.expect_unclipped("party-score-strength");
            assert!(score.right() < skills[0].left() && skills[0].right() <= tab.left());
            let known = shell.text_bounds(|text| text.starts_with("Languages: "));
            assert!(known.map_or(visible == 16, |known| known.right() < skills[0].left()));
            for words in ["Perception 11", "Insight 11", "Investigation 14"] {
                shell.expect_words(words);
            }
            assert!(
                skills
                    .windows(2)
                    .all(|rows| rows[0].bottom() <= rows[1].top())
            );
            let [actions, casting, traits] = ["actions", "spellcasting", "traits"]
                .map(|group| shell.expect_bounds(&format!("Party {group}"), "at every size"));
            let width = shell.size().width;
            assert_eq!(
                actions.right() <= casting.left() && casting.top() == actions.top(),
                width >= px(1920.),
                "a wider sheet fits spellcasting beside actions: {actions:?}, {casting:?}"
            );
            // A page that stands beside them gives up its tab.
            let pages = [
                ("equipment", "Equipment", 1920.),
                ("background", "Background", 3840.),
            ];
            let pages = pages.map(|(group, tab, from)| {
                let group = shell.bounds(&format!("Party {group}"));
                let tab = shell.has_target(&format!("id:party-sheet-pages-{tab}"));
                let beside = width >= px(from);
                assert_eq!((group.is_some(), tab), (beside, !beside), "{width}");
                group
            });
            let check_items =
                |shell: &mut Shell| {
                    let ends = ["Quarterstaff", "Spellbook"].map(|item| {
                    let heading = shell.expect_unclipped(&format!("{item} · Equipped"));
                    let quantity = shell.expect_unclipped(&format!("Change {item}"));
                    assert!(heading.right() <= quantity.left());
                    assert!(
                        quantity.right() - heading.left() <= px(360.),
                        "the item and quantity share one sheet column: {heading:?}, {quantity:?}"
                    );
                    let words = shell.drawn_in(heading);
                    assert!(words.contains(item) && words.contains("Equipped"), "{words}");
                    assert!(shell.drawn_in(quantity).contains("Qty 1"));
                    quantity.right()
                });
                    assert_eq!(ends[0], ends[1]);
                };
            if pages[0].is_some() {
                check_items(shell);
            }
            let groups = [Some(actions), Some(casting), Some(traits)];
            let whole = groups.into_iter().chain(pages).flatten();
            let whole = whole.filter(|group| view.contains(&group.bottom_right()));
            let whole = whole.count();
            let numbers = shell.text_bounds(|text| text.starts_with("Save DC"));
            shell.hint_at(numbers.unwrap().center(), "does not work out upcasting");
            shell.expect_unclipped("Fire Bolt");
            shell.click("Fire Bolt");
            let reader = shell.expect_unclipped("Spell reader");
            let next = shell.expect_bounds("Level 1 spells 2", "the next level");
            assert!(reader.bottom() < next.top(), "{reader:?} {next:?}");
            assert!(shell.expect_unclipped("Fire Bolt").bottom() <= reader.top());
            shell.capture_step("party-spell-reader__layout");
            shell.press("escape");
            shell.expect_no_target("Spell reader", "Escape closes the spell");
            // The slots can be read beside the checks and over the spells of their level.
            for (level, left) in [(1, "3/4"), (2, "0/3")] {
                let name = format!("Level {level} spell slots · {left} remaining");
                for pane in ["party-stats-9100002", "party-sheet-9100002-0"] {
                    let at = shell.scroll_into_view(Query::under(pane, &name));
                    // That ends when the middle shows: half of the slots can still be cut.
                    let half = gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-12.)));
                    shell.scroll(at, half, gpui::Modifiers::default());
                    let slots = shell.expect_unclipped(Query::under(pane, &name));
                    let texts = shell.texts();
                    let mut texts = texts.iter().filter(|(words, _)| words == left);
                    let shows = texts.any(|(_, at)| slots.contains(&at.center()));
                    assert!(shows, "{pane}: {name}");
                }
            }
            for tab in ["Equipment", "Background"] {
                let id = format!("id:party-sheet-pages-{tab}");
                if shell.has_target(&id) {
                    shell.click(&id);
                    shell.capture_step(&format!("party-sheet-{}__layout", tab.to_lowercase()));
                    if tab == "Equipment" {
                        check_items(shell);
                    }
                }
            }
            let cards = shell.whole_rows("party-member-");
            // Without a connection a value says so, with the way to change it.
            shell.update_app(|app| {
                app.settings
                    .simulate(crate::settings::Account::NotConnected)
            });
            spend_wizard(shell);
            let mut shows = |name: &str, words: &str| {
                let value = shell.expect_unclipped(name);
                let texts = shell.texts();
                let mut inside = texts.iter().filter(|(_, at)| value.contains(&at.center()));
                assert!(inside.any(|(text, _)| text == words), "{name}: {words}");
                value.top()
            };
            shows("Change HP", "27");
            shows("Change HP", "/38");
            let [first, second, third] = [(1, "3/4"), (2, "0/3"), (3, "2/2")]
                .map(|(level, left)| shows(&format!("Change Level {level} spell slots"), left));
            let wide = width >= px(1920.);
            let shared = [first == second, second == third];
            assert_eq!(shared, [wide, !wide], "the slots share two lines");
            shows("Change Wizard Reserve", "2/3");
            shell.click("Change HP");
            shell.expect_contains("Read 3 h ago.");
            shell.expect_unclipped("id:party-value-connect");
            shell.expect_unclipped("Decrease Current HP");
            shell.expect_unclipped("Increase Temporary HP");
            shell.capture_step("party-value-offline__layout");
            let header = shell.expect_unclipped("Page header");
            let drawn = shell.drawn_words();
            assert!(
                drawn.iter().any(|(text, at)| {
                    header.contains(&at.center()) && text.starts_with("Offline · 3 h ago")
                }),
                "the offline header must show the age: {:?}",
                drawn
                    .iter()
                    .filter(|(_, at)| header.contains(&at.center()))
                    .collect::<Vec<_>>()
            );
            shell.expect_unclipped("Sync paused");
            shell.expect_words("Sync resumes when you connect.");
            assert!(shell.read_app(|app| app.party.combat_sync()));
            shell.press("escape");
            (view.size, cards, whole)
        });
    assert!(
        views.minimum.0.height < views.compact.0.height
            && views.compact.0.height < views.desktop.0.height
            && views.desktop.0.height < views.tall.0.height
    );
    assert!(
        views.minimum.1 > 1
            && views.minimum.1 < views.compact.1
            && views.compact.1 < views.desktop.1
            && views.tall.1 < views.full_4k.1,
        "the ribbon fits more complete cards as it widens: {views:?}"
    );
    assert!(
        views.minimum.2 <= views.compact.2
            && views.compact.2 < views.desktop.2
            && views.desktop.2 <= views.tall.2
            && views.tall.2 < views.full_4k.2,
        "a larger window shows more groups of the sheet whole: {views:?}"
    );
}
/// Below the ribbon's width each member is one row with every number.
#[test]
fn members_beside_lookup_layout() {
    let beside_lookup = |shell: &mut Shell| {
        shell.open_linked_party();
        fill_party(shell, 20);
        shell.press("ctrl-k");
        if shell.has_target("Back to the party") {
            shell.click("Back to the party");
        }
    };
    let rows = crate::gui::harness::layout(
        "party-beside-lookup",
        Seed::Campaign,
        beside_lookup,
        |shell| {
            let mut rows = Vec::new();
            for (id, name) in [
                ("9100001", "Brannoch Vale"),
                ("9100002", "Iselle Marrowind"),
                ("9100003", "Kestrel Dunmoor"),
            ] {
                let row = shell.expect_unclipped(&format!("id:party-member-{id}"));
                for part in ["name", "HP", "AC", "PP", "Ins", "DC"] {
                    let part = shell.expect_unclipped(&format!("{name} {part}"));
                    assert!(row.contains(&part.center()), "{name}");
                }
                rows.push(row);
            }
            let list = shell.size().width < px(1920.);
            // The switch and the state say their words at each width. The mark alone has 32 px.
            let sync = shell.expect_unclipped("Combat sync");
            assert!(sync.size.width > px(100.), "{sync:?}");
            let header = shell.expect_unclipped("Page header");
            let mut words = shell.texts().into_iter();
            let state = words.find(|(words, at)| {
                let says = words.starts_with("Connected") || words.starts_with("Last read");
                says && header.contains(&at.center())
            });
            assert!(state.is_some(), "the header says the state in words");
            if list {
                let find = shell.expect_unclipped("Find a party member");
                let bag = shell.expect_unclipped("Party inventory");
                assert!(bag.right() <= sync.left() && sync.right() <= find.left());
                assert!(
                    (sync.center().y - find.center().y).abs() < px(2.),
                    "one line"
                );
            }
            assert!(rows.windows(2).all(|pair| match list {
                true => pair[0].bottom() <= pair[1].top() && pair[0].left() == pair[1].left(),
                false => pair[0].right() <= pair[1].left() && pair[0].top() == pair[1].top(),
            }));
            // The warning keeps the age of its own sheet even with a condition beside it.
            let failed = [("9100002", 2, "5 h ago"), ("9100003", 48, "2 days ago")];
            for (id, hours, _) in failed {
                shell.read_changed(id, |sheet| sheet.source.fetched_at -= hours * 3600);
            }
            shell.update_app(|app| {
                for (id, _, _) in failed {
                    app.party
                        .reader
                        .errors
                        .insert(id.into(), "No reply.".into());
                }
            });
            shell.capture_layout("party-failed-sheets");
            let words = shell.drawn_words();
            if list {
                assert!(
                    words.iter().any(
                        |(text, at)| rows[0].contains(&at.center()) && text == "Reading sheet…"
                    ),
                    "the first player keeps the read status when the others fail"
                );
            }
            for (id, _, age) in failed {
                let row = shell.expect_unclipped(&format!("id:party-member-{id}"));
                assert!(
                    words
                        .iter()
                        .any(|(text, at)| row.contains(&at.center()) && text == "Last read"),
                    "the age on {id} belongs to its last good read"
                );
                assert!(
                    words
                        .iter()
                        .any(|(text, at)| row.contains(&at.center()) && text == age),
                    "the failed sheet {id} must keep its own age {age}"
                );
            }
            let condition = shell.expect_unclipped("Kestrel Dunmoor conditions");
            assert!(
                words
                    .iter()
                    .any(|(text, at)| condition.contains(&at.center()) && text == "Poisoned"),
                "the read status leaves the condition legible"
            );
            let count = shell.whole_rows("party-member-");
            shell.click_starting("Player 4 · ");
            shell.screen_reader();
            shell.capture_layout("party-unread-member");
            let name = "Player 4";
            let heading = shell.expect_unclipped(Query::from(name).role(gpui::Role::Heading));
            shell.accessible("Heading", name);
            assert!(heading.bottom() <= shell.expect_text("Not read yet.".into()).top());
            assert!(
                shell
                    .drawn_words()
                    .iter()
                    .any(|(text, at)| text == name && heading.contains(&at.center()))
            );
            (count, shell.expect_unclipped("party-sheet-body").size)
        },
    );
    let sheet = rows.map(|(_, sheet)| *sheet);
    assert!(sheet.minimum.height < sheet.narrow.height && sheet.desktop.height < sheet.tall.height);
    assert!(sheet.narrow.width < sheet.desktop.width && sheet.tall.width < sheet.full_4k.width);
    let rows = rows.map(|(count, _)| *count);
    assert!(
        rows.minimum >= 8
            && rows.minimum < rows.compact
            && rows.compact < rows.narrow
            && rows.desktop < rows.full_4k,
        "more height gives the list more rows, and more width gives the ribbon more cards: {rows:?}"
    );
}

/// A DM screen with one tile: the party.
const PARTY_TILE: &[u8] = br#"{"version":2,"grids":[{"id":"table","name":"Table","tiles":[
    {"id":"party","col":0,"row":0,"cols":12,"rows":6,"tabs":[{"id":"view","kind":"party"}]}]}]}"#;

fn focus_ribbon(shell: &mut Shell) {
    shell.update(|root, window, cx| {
        let list = root.pages.party.members.focus_handle(cx);
        window.focus(&list, cx);
    });
}

#[test]
fn the_ribbon_scrolls_and_reveals_the_chosen_member() {
    let mut shell = Shell::sized("party-split", Seed::Campaign, 960., 640.);
    full_ribbon(&mut shell);
    let card =
        |shell: &mut Shell, id: &str| shell.expect_unclipped(&format!("id:party-member-{id}"));
    shell.click("Filter spells");
    shell.expect_unclipped("Prepared");
    shell.expect_unclipped("Concentration");
    shell.capture("party-ribbon__spell-filter__960x640");
    shell.click("Prepared");
    shell.expect_no_target("Fire Bolt", "the cantrip needs no preparation");
    shell.expect_unclipped("Magic Missile");
    shell.type_in("Filter this page", "missile");
    shell.click("Clear sheet search");
    shell.expect_no_target("Fire Bolt", "the chosen filter stays");
    shell.click_through(&["Filter spells", "All spells", "Fire Bolt"]);
    shell.expect_words("Hurl a mote of fire at a creature or object.");
    shell.expect_words("Range: 120 ft");
    shell.expect_unclipped("Close Fire Bolt");
    shell.click("Mage Hand");
    assert!(!shell.shows_text("Hurl a mote of fire at a creature or object."));
    shell.expect_words("A spectral hand appears within range.");
    shell.click("Close Mage Hand");
    shell.expect_no_target("Close Mage Hand", "the grid gets the space back");
    let first = card(&mut shell, "9100001");
    let next = card(&mut shell, "9100002");
    let kestrel = shell.target_starting("Kestrel Dunmoor · ");
    assert!(
        kestrel.contains("Bloodied") && kestrel.contains("Poisoned"),
        "{kestrel}"
    );
    shell.scroll(
        next.center(),
        gpui::ScrollDelta::Pixels(gpui::point(px(-12.), px(0.))),
        gpui::Modifiers::default(),
    );
    let moved = card(&mut shell, "9100002");
    assert!(moved.left() < next.left() && moved.top() == next.top());
    focus_ribbon(&mut shell);
    shell.press("end");
    let last = card(&mut shell, "9100005");
    shell.expect_unclipped("Selected sheet name");
    shell.expect_words("Iselle Marrowind");
    shell.press("left end enter");
    shell.expect_member("9100005", "End opens the last member");
    shell.expect_focus("Stat block");
    shell.capture("party-ribbon__last-member__960x640");
    // Escape goes back to the member, from the sheet and from its empty search.
    shell.press("escape");
    let ring = shell.expect_unclipped("Keyboard row");
    assert!(ring.contains(&last.center()));
    shell.type_in("Filter this page", "missile");
    shell.press("escape");
    shell.expect_focus("Filter this page");
    shell.press("escape");
    assert_eq!(shell.expect_unclipped("Keyboard row"), ring);
    shell.press("home right enter");
    shell.expect_member("9100002", "Home, Right opens the second member");
    assert_eq!(card(&mut shell, "9100001"), first);
    shell.press("alt-left");
    shell.expect_member("9100005", "Back returns to the last opened sheet");
    assert_eq!(card(&mut shell, "9100005"), last);
    // Each sheet keeps its own search.
    shell.type_in("Filter this page", "missile");
    shell.click("id:party-member-9100005");
    shell.press("home enter");
    shell.expect_no_target("Clear sheet search", "another sheet has no search");
    shell.type_in("Filter this page", "absent");
    shell.press("alt-left");
    shell.expect_member("9100005", "Back returns to the sheet of the search");
    shell.click("Clear sheet search");
    // Beside Lookup the members are a list. It shows the open one and has the keyboard.
    shell.press("ctrl-k");
    shell.click("Back to the party");
    card(&mut shell, "9100005");
    shell.press("up");
    shell.wait(std::time::Duration::from_millis(150));
    shell.expect_member("9100005", "the list alone waits for Enter");
    shell.press("enter");
    shell.expect_member("9200078", "Up moves from the open member");
    shell.click("Back to the party");
    shell.press("down enter");
    shell.expect_member("9100005", "Down moves from the member that was open");
    shell.expect_unclipped("Back to the party");
    shell.press("ctrl-k escape");
    shell.click("Find a party member");
    shell.type_in("Find a character, class or condition", "poisoned");
    shell.press("down enter");
    shell.expect_member("9100003", "a condition finds its member");
    card(&mut shell, "9100003");
    shell.press("ctrl-k");
    shell.expect_unclipped("Sheet comparisons");
    shell.type_in("Filter this page", "absent");
    shell.expect_words("No actions, spells or traits match “absent”.");
    shell.capture("party-ribbon__lookup-empty__960x640");
    // An unsaved character takes the room of the words, and the mark gives its hint beside it too.
    shell.press("ctrl-n");
    shell.type_text("Ana Brightwater");
    shell.press("escape");
    let age = "Last read 3 h ago";
    assert!(!shell.shows_text(age), "the mark stands alone");
    let mark = shell.expect_bounds(age, "the mark of the connection");
    let beside = gpui::point(mark.left() + px(40.), mark.center().y);
    shell.hint_at(beside, age);
    shell.click_starting("Unsaved character");
    shell.click("Discard");
    shell.expect_no_target("Unsaved character Ana Brightwater", "the draft is gone");
    shell.click("Clear sheet search");
    shell.press("ctrl-k escape");
    focus_ribbon(&mut shell);
    shell.press("home right enter");
    shell.read_changed("9100002", |wizard| {
        let spells = &mut wizard.source.raw["spells"]["class"];
        spells[2]["definition"]["ritual"] = true.into();
        spells.as_array_mut().unwrap().push(serde_json::json!({
            "definition": {"name": "Spiritual Weapon", "level": 2}
        }));
        let known = serde_json::json!({"definition": {"name": "Ashfall", "level": 2}});
        spells.as_array_mut().unwrap().push(known);
    });
    shell.click_through(&["Filter spells", "Ritual"]);
    shell.expect_unclipped("Light · Ritual");
    shell.replace_in("Filter this page", "ritual: missile");
    shell.expect_no_target("Magic Missile", "the name must also satisfy Ritual");
    shell.click_through(&["Filter spells", "Preparation unknown"]);
    shell.expect_no_target("Magic Missile", "the sheet says that it is prepared");
    shell.click_through(&["Filter spells", "Prepared"]);
    shell.expect_unclipped("Magic Missile");
    shell.click_through(&["Filter spells", "All spells"]);
    shell.expect_unclipped("Magic Missile");
    shell.click("Clear sheet search");
    shell.click_through(&["Filter spells", "Ritual"]);
    shell.expect_unclipped("Light · Ritual");
    shell.expect_no_target(
        "Spiritual Weapon",
        "a mention in the spell name is not a tag",
    );
    shell.expect_no_target("Party traits", "the filter shows spells only");
    // Escape closes one thing: the inventory that has the keyboard, then the spell beside it.
    shell.click_through(&["Light · Ritual", "id:party-shared"]);
    shell.expect_unclipped("Add item");
    shell.click("Filter party inventory");
    shell.press("escape");
    shell.expect_no_target("Add item", "the inventory closes first");
    shell.expect_bounds("Close Light", "the spell stays open");
    shell.press("escape");
    shell.expect_no_target("Close Light", "the next press closes the spell");
    // The last spell takes its filter along. New spells do not bring it back.
    let mut spells = serde_json::Value::Null;
    shell.read_changed("9100002", |wizard| {
        spells = std::mem::take(&mut wizard.source.raw["spells"]);
    });
    shell.expect_no_target("Filter spells", "there is nothing to filter");
    shell.type_in("Filter this page", "expertise");
    shell.expect_bounds("Party traits", "the field finds a trait");
    shell.read_changed("9100002", |wizard| wizard.source.raw["spells"] = spells);
    shell.expect_bounds("Filter spells", "the spells are back");
    shell.expect_bounds("Party traits", "their filter is not");
    shell.click("Clear sheet search");
    shell.click_through(&["Ashfall", "Read in Lookup"]);
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Ashfall"));
    shell.press("ctrl-k escape");
    // A very wide sheet is one page with no tabs. Enter goes to its text.
    shell.resize(3840., 2160.);
    focus_ribbon(&mut shell);
    shell.press("home enter");
    shell.expect_focus("Reading area");
    shell.resize(960., 640.);
    // A press that the page refuses brings the row of the open member back into view.
    shell.press("ctrl-k escape");
    shell.new_member("Ana Hand", "15", "22");
    shell.press("ctrl-s");
    shell.replace_in("Level", "4");
    focus_ribbon(&mut shell);
    shell.press("home enter");
    let ana = shell.read_app(|app| app.party.by_hand.members()[0].id.to_string());
    shell.expect_member(&ana, "the unsaved level holds the form");
    let ring = shell.expect_unclipped("Keyboard row");
    assert!(card(&mut shell, &ana).contains(&ring.center()));

    // A quiet frame and a key build the members in view and measure none.
    let costs = |count: usize| {
        let name = format!("party-cost-{count}");
        let mut shell = Shell::sized(&name, Seed::Campaign, 960., 640.);
        shell.open_linked_party();
        fill_party(&mut shell, count);
        focus_ribbon(&mut shell);
        let cost = |shell: &mut Shell, key: Option<&str>| {
            crate::gui::kit::key_list::take_visits();
            match key {
                Some(key) => shell.press(key),
                None => shell.update_and_notify(|_| {}),
            }
            crate::gui::kit::key_list::take_visits()
        };
        shell.press("home");
        let mut costs = vec![cost(&mut shell, None), cost(&mut shell, Some("right"))];
        // How many sheets a quiet frame asks for.
        let asked = |shell: &mut Shell| {
            SHEETS_ASKED.set(0);
            shell.update_and_notify(|_| {});
            SHEETS_ASKED.get()
        };
        shell.update_app(|app| {
            crate::gui::pages::sessions::tests::play_new_session(app);
            app.sessions.party_bar = Some(true);
            assert_eq!(app.rest_blocker(&crate::rests::Who::Party), None);
        });
        // The first sheet that can take the rest answers for an open Rest menu.
        for menu in [&["Party", "Rest party"][..], &["Session", "Events", "Rest"]] {
            let (menu, page) = menu.split_last().unwrap();
            shell.click_through(page);
            let closed = asked(&mut shell);
            costs.push(closed);
            shell.click(menu);
            assert_eq!(asked(&mut shell), closed + 1, "{page:?}");
            shell.press("escape");
        }
        assert!((1..count).any(|n| shell.has_target(&format!("{n} more"))));
        costs.push(cost(&mut shell, None));
        shell.click("DM screen");
        shell.outside_change(PARTY_TILE);
        shell.expect_unclipped("tile Party");
        let tile = asked(&mut shell);
        assert!(
            tile <= 50,
            "the players in view ask, not each member: {tile}"
        );
        shell.press("alt-1 down");
        costs.extend([cost(&mut shell, None), cost(&mut shell, Some("down"))]);
        // Leave the tile at the end. Only the last sheet, then no sheet, can take a rest.
        use crate::gui::pages::screen::tests::row_press;
        use crate::rests::Who;
        use splat_party::party_sync::MEMBERS_ASKED;
        let last = shell.read_app(|app| app.party.reader.members.last().unwrap().id.clone());
        let start = row_press(&mut shell, "table", "party", 0);
        let start = shell.expect_unclipped(&start);
        let down = gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-10000.)));
        shell.scroll(start.center(), down, Default::default());
        let end = row_press(&mut shell, "table", "party", count - 1);
        shell.expect_unclipped(&end);
        for allowed in [true, false] {
            shell.update_app(|app| {
                let reader = &mut app.party.reader;
                for (id, sheet) in &mut reader.sheets {
                    let edit = allowed && id == &last;
                    std::sync::Arc::make_mut(sheet).source.raw["canEdit"] = edit.into();
                }
                reader.glances_changed();
                let why = app.rest_blocker(&Who::Party);
                assert_eq!(why.is_none(), allowed);
                let one = Who::One(last.clone());
                assert_eq!(app.rest_blocker(&one).is_none(), allowed);
                MEMBERS_ASKED.set(0);
                assert_eq!(app.rest_blocker(&one).is_none(), allowed);
                let missing = Who::One("not linked".into());
                assert!(app.rest_blocker(&missing).is_some());
                costs.push(MEMBERS_ASKED.get());
                SHEETS_ASKED.set(0);
                assert_eq!(app.rest_blocker(&Who::Party), why);
                costs.push(SHEETS_ASKED.get());
            });
            // The same viewport can hold a different number of rows at the end of the list.
            shell.update_and_notify(|_| {});
            MEMBERS_ASKED.set(0);
            let sheets = asked(&mut shell);
            let members = MEMBERS_ASKED.get();
            let rows = shell.whole_rows("screen-row-press-table-5:party-view-");
            // At the end add one partial row, a row for Tab and the selected sheet's name.
            assert!(
                rows > 0 && (1..=50).contains(&sheets) && (rows..=rows + 3).contains(&members),
                "a quiet tile asked for {sheets} sheets and {members} members for {rows} of {count} rows"
            );
        }
        // The only writable sheet gets busy and free without changing any displayed value.
        shell.update_app(|app| {
            let owner = app.party.selected_owner().unwrap();
            let id = owner.character.to_string();
            let mut sheet = app.party.sheet(&id).unwrap().clone();
            sheet.source.raw["canEdit"] = true.into();
            app.party.take_read(sheet);
            receive_sheet(app);
            let before = app.party.numbers();
            assert_eq!(app.rest_blocker(&Who::Party), None);
            let finish = app.party.editor_mut(owner).unwrap().hold_read();
            assert!(app.rest_blocker(&Who::Party).is_some());
            let why = app.rest_blocker(&Who::One(id.clone())).unwrap();
            assert!(why.contains("Wait for the current sheet read."), "{why}");
            finish(app.party.editor_mut(owner).unwrap());
            assert_eq!(app.rest_blocker(&Who::Party), None);
            assert_eq!(app.party.numbers(), before);

            // With another writable sheet later in the list, the party can still rest.
            assert_ne!(id, last);
            let mut other = app.party.sheet(&last).unwrap().clone();
            other.source.raw["canEdit"] = true.into();
            app.party.take_read(other);
            assert_eq!(app.rest_blocker(&Who::Party), None);
            let finish = app.party.editor_mut(owner).unwrap().hold_read();
            assert!(app.rest_blocker(&Who::One(id)).is_some());
            assert_eq!(app.rest_blocker(&Who::Party), None);
            finish(app.party.editor_mut(owner).unwrap());
        });
        // A member in Lookup asks for one sheet, not for the sheet of each member.
        shell.show_page(Page::Encounters);
        shell.press("ctrl-k");
        shell.expect_index();
        let last = shell.read_app(|app| app.party.sheet("9100005").unwrap().definition.clone());
        read(&mut shell, &last.splat_name);
        costs.push(asked(&mut shell));
        costs
    };
    let many = costs(80);
    let few = costs(8);
    assert!(few[0] > 0 && few.last() > Some(&0), "{few:?}");
    assert_eq!(few, many);
}

pub(crate) fn add_cantrip(sheet: &mut splat_character::character::EntitySnapshot) {
    sheet.source.raw["spells"]["class"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "prepared": true,
            "definition": {
                "name": "Ash Veil", "level": 0, "school": "illusion", "components": [1, 2],
                "description": "<p>A cloud of ash rises.</p><p><strong>Drifting ash.</strong> The cloud follows a creature you can see within range. While the cloud lasts, each footprint the creature leaves behind fills with grey ash.</p>",
                "range": {"rangeValue": 30}, "concentration": true,
                "activation": {"activationTime": 1, "activationType": 1},
                "damage": {"diceString": "1d4"}
            }
        }));
}

pub(crate) fn read_cantrip(shell: &mut Shell) {
    tab_to_entry(shell, "Ash Veil");
    assert!(!shell.shows_text("Printed damage: 1d4"));
    assert!(!shell.shows_text("A cloud of ash rises."));
    shell.press("enter");
    expect_cantrip(shell);
}

/// The imported cantrip must read the same in Party and in the linked sheet beside a fight.
fn expect_cantrip(shell: &mut Shell) {
    let words: Vec<_> = shell.visible_words().collect();
    for fact in [
        "Printed damage: 1d4",
        "Range: 30 feet",
        "Concentration: Yes",
        "Casting time: 1 action",
        "Level: Cantrip",
        "School: Illusion",
        "Components: V, S",
        "A cloud of ash rises.",
    ] {
        assert_eq!(
            words.iter().filter(|s| *s == fact).count(),
            1,
            "{fact}: {words:?}"
        );
    }
    assert!(
        !words.iter().any(|s| s.contains("Prepared")),
        "cantrips need no preparation: {words:?}"
    );
}

#[test]
fn sheet_entries_keep_their_owner_and_keyboard() {
    let mut shell = party("party-disclosures");
    shell.screen_reader();
    shell.click_starting("Iselle Marrowind · ");
    shell.type_in("Filter this page", "light");
    tab_to_entry(&mut shell, "Light");
    shell.press("enter");
    assert!(
        shell.shows_text("A small object gives light."),
        "Enter opens the filtered spell"
    );
    assert_eq!(shell.accessible("Button", "Light")["expanded"], true);
    shell.capture("party-disclosures__01-spell__1200x800");
    tab_to_entry(&mut shell, "Close Light");
    shell.press("escape");
    assert_eq!(shell.accessible("Button", "Light")["expanded"], false);
    shell.press("enter");
    let light = shell.accessible("Button", "Light");
    assert_eq!(
        light["expanded"], true,
        "Escape gives the tile the keyboard"
    );

    shell.press("space");
    assert_eq!(shell.accessible("Button", "Light")["expanded"], false);
    shell.click("Clear sheet search");
    shell.read_changed("9100002", |sheet| {
        add_cantrip(sheet);
        sheet.source.raw["spells"]["class"][3]["prepared"] = false.into();
        sheet.source.raw["spells"]["class"][4]["alwaysPrepared"] = true.into();
        sheet.source.raw["spells"]["class"]
            .as_array_mut()
            .unwrap()
            .extend([
                serde_json::json!({"prepared": true, "definition": {"name":"Aegis", "level":1}}),
                serde_json::json!({"definition": {"name":"Arc", "level":1}}),
            ]);
    });
    shell.expect_unclipped("Shield · Not prepared");
    shell.expect_unclipped("Magic Missile · Always prepared");
    shell.type_in("Filter this page", "prepared");
    shell.expect_unclipped("Magic Missile · Always prepared");
    shell.expect_no_target("Shield · Not prepared", "prepared means available");
    shell.expect_no_target("Arc · Preparation unknown", "unreported preparation");
    shell.replace_in("Filter this page", "unknown");
    shell.expect_unclipped("Arc · Preparation unknown");
    shell.expect_no_target("Aegis", "the sheet reports this spell as prepared");
    for words in ["not prepared", "unprepared"] {
        shell.replace_in("Filter this page", words);
        shell.expect_unclipped("Shield · Not prepared");
        shell.expect_no_target("Magic Missile · Always prepared", "the exact inverse");
    }
    shell.replace_in("Filter this page", "concentration");
    shell.expect_bounds("Cantrips 1", "the hidden details are searchable");
    shell.expect_unclipped("Ash Veil");
    shell.expect_words("30\u{a0}ft\u{a0}· Action\u{a0}· Concentration");
    assert!(!shell.shows_text("A cloud of ash rises."));
    shell.capture("party-disclosures__02-cantrip__1200x800");
    shell.click("Filter this page");
    shell.press("ctrl-a backspace");
    read_cantrip(&mut shell);
    // Two casters share the same long feature. Only Iselle's shows its end.
    const END: &str = "They ask for one favor in return.";
    for id in ["9100002", "9100004"] {
        shell.read_changed(id, |sheet| {
            let words = "Someone in most towns remembers you. ".repeat(12) + END;
            sheet.source.raw["background"]["definition"]["featureDescription"] = words.into();
        });
    }
    let whole = |shell: &mut Shell| shell.has_text(|text| text.ends_with(END));
    shell.scroll_into_view("More about Old Contacts");
    assert!(!whole(&mut shell), "long words show their start");
    shell.click("More about Old Contacts");
    assert!(whole(&mut shell), "More shows the rest");
    shell.capture("party-disclosures__02b-long-trait__1200x800");
    for (member, link) in [
        ("Oren Thistlewick · ", "More"),
        ("Iselle Marrowind · ", "Less"),
    ] {
        shell.click_starting(member);
        shell.expect_bounds(&format!("{link} about Old Contacts"), member);
    }
    // Same name and attack on two linked sheets. Only the character id distinguishes them.
    let [first, second] = shell.update_app(|app| {
        let [first, second] = [1, 2].map(|at| app.party.reader.members[at].id.clone());
        let original = app.party.sheet(&first).unwrap();
        let mut copy = app.party.sheet(&second).unwrap().clone();
        copy.definition
            .splat_name
            .clone_from(&original.definition.splat_name);
        copy.character
            .attacks
            .clone_from(&original.character.attacks);
        app.party.reader.members[2]
            .name
            .clone_from(&copy.definition.splat_name);
        app.party.take_read(copy);
        [first, second].map(|id| format!("id:party-member-{id}"))
    });
    shell.click_through(&[&first, "Stat block", "Dagger"]);
    let dagger = shell.expect_unclipped("Dagger");
    const DAGGER: &str = "Iselle Marrowind, Dagger: to hit";
    let answer = expect_answer(&mut shell, DAGGER, 6);
    shell.expect_words("Elf · Wizard · Level 6");
    shell.capture("party-disclosures__03-first-dagger__1200x800");
    shell.click("Dagger");
    let next = expect_answer(&mut shell, DAGGER, 6);
    assert_ne!(answer, next, "each press has its own dice");
    shell.read_changed("9100002", |sheet| {
        let mut staff = sheet.character.attacks[0].clone();
        staff["name"] = "Quarterstaff".into();
        sheet.character.attacks.insert(0, staff);
    });
    let staff = shell.expect_unclipped("Quarterstaff");
    assert_eq!(
        staff.origin, dagger.origin,
        "the staff has the dagger's place"
    );
    let kept = expect_answer(&mut shell, DAGGER, 6);
    assert_eq!(kept, next, "a read keeps the answer, which names its roll");
    shell.click(&second);
    shell.expect_no_target("Roll result", "the second sheet has not rolled");
    shell.click("Dagger");
    shell.expect_unclipped("Roll result");
    shell.click("Hide roll");
    shell.expect_no_target("Roll result", "the DM hid the answer");
}

/// Words, a Save and its reason move no field of the form, and a form that closes gives the
/// keyboard to the button that opens it.
#[test]
fn a_new_character_form_stands_still() {
    let room = crate::gui::harness::layouts("party-new-form", Seed::Campaign, |shell| {
        shell.update_app(|app| {
            let _ = app.campaigns.link(None);
        });
        shell.click("Party");
        let form = |shell: &mut Shell| {
            ["Name", "Level", "Passive insight"].map(|name| {
                let field = Query::under("party-hand-scroll:new", name);
                shell.expect_bounds(field, "the form")
            })
        };
        let top = |shell: &mut Shell| shell.text_bounds(|text| text == "No characters yet");
        let page = top(shell).expect("the page without a character");
        shell.press("ctrl-n");
        let place = form(shell);
        shell.expect_no_target("Compare", "no character to compare");
        shell.press("escape");
        expect_form_closed(shell);
        shell.press("enter");
        shell.type_text("Ana Brightwater");
        let why = "Still needed: armor class, maximum HP.";
        assert!(!shell.shows_text(why), "the DM still fills in the form");
        assert!(
            !shell.shows_text(crate::gui::pages::party::NEW_CHARACTER),
            "the name heads the form"
        );
        assert_eq!(form(shell), place, "the first letter");
        shell.press("ctrl-s");
        shell.expect_words(why);
        assert_eq!(form(shell), place, "a Save that needs a value");
        shell.capture_step("party-new-form__layout");
        shell.press("escape");
        expect_form_closed(shell);
        assert_eq!(top(shell), Some(page), "the link moves nothing on the page");
        shell.expect_unclipped("Unsaved character Ana Brightwater");
        shell.capture_step("party-new-form__held");
        shell.click_starting("Unsaved character");
        assert_eq!(form(shell), place, "the same draft returns");
        shell.click("Discard");
        expect_form_closed(shell);
        shell.expect_words("Discarded the draft of “Ana Brightwater”.");
        shell.capture_step("party-new-form__discard");
        shell.press("ctrl-z");
        assert_eq!(form(shell), place, "Undo reopens the draft");
        assert_eq!(typed_form(shell).name, "Ana Brightwater");
        shell.click("Discard");
        expect_form_closed(shell);
        shell.press("ctrl-n");
        shell.type_text("Ana Brightwater");
        for (field, words) in [("Armor class", "15"), ("Maximum HP", "22")] {
            shell.replace_in(Query::under("party-hand-scroll:new", field), words);
        }
        shell.press("ctrl-s");
        shell.press("ctrl-k");
        shell.capture_step("party-by-hand__source");
        let alone = shell.size().width <= px(1200.);
        assert_eq!(shell.has_target("Back to the party"), alone);
        if alone {
            let heading = shell.expect_unclipped("party-hand-heading");
            let words = shell.drawn_in(heading);
            assert!(words.contains("HP is the maximum"), "{words}");
        } else {
            let card = shell.target_starting("Ana Brightwater · ");
            shell.expect_unclipped(&card);
        }
        shell.press("escape");
        // Beside the fields, the open conditions are whole where the window has the room.
        shell.scroll_into_view("Conditions");
        shell.click("Conditions");
        shell.scroll_into_view("Exhaustion");
        shell.click("Exhaustion");
        shell.capture_step("party-by-hand__conditions");
        if shell.size().width >= px(1200.) {
            for name in ["Name", "Exhaustion level"] {
                shell.expect_unclipped(name);
            }
        }
        let room = shell.size().height - place[2].bottom();
        shell.click("New character…");
        shell.expect_words(splat_party::members::SAVE_OR_DISCARD);
        let (file, outside) = shell.read_app(|app| {
            let draft = app.party.by_hand.form.as_ref().unwrap();
            let (_, path, text) = draft.of.as_ref().unwrap();
            (
                path.clone(),
                format!("{text}\nWords from another program.\n"),
            )
        });
        let file = shell.campaign().path.join(file);
        splat_campaign::file_batch::outside::write(&file, outside.as_bytes()).unwrap();
        shell.press("ctrl-s");
        shell.capture_layout("party-hand-conflict");
        assert!(
            !shell.shows_text(splat_party::members::SAVE_OR_DISCARD),
            "Save is disabled"
        );
        shell.expect_contains("Undo restores your edits");
        let keep = shell.expect_unclipped("Keep my edits");
        let load = shell.expect_unclipped("Load the file");
        assert!(keep.right() <= load.left());
        assert_eq!(std::fs::read_to_string(file).unwrap(), outside);
        room
    });
    assert!(room.minimum >= px(0.), "the numbers show at every size");
    assert!(room.minimum < room.compact && room.compact < room.desktop);
}

/// What the open form of a hand-made character holds.
fn typed_form(shell: &mut Shell) -> splat_party::members::Form {
    shell.read_app(|app| app.party.by_hand.form.as_ref().unwrap().form.clone())
}

/// A campaign with no D&D Beyond link has a party made by hand. `New character…` opens a
/// form; Ctrl+S writes the note, and the member is in the list and the party's glances. An edit
/// whose file changed outside Splat keeps the outside words and the DM's values, with the
/// reason. A wrong note in the folder is named and stops only itself.
#[test]
fn a_party_made_by_hand() {
    let mut shell = Shell::sized("party-by-hand", Seed::Campaign, 960., 640.);
    shell.update_app(|app| {
        let _ = app.campaigns.link(None);
    });
    shell.click("Party");
    shell.expect_words("No characters yet");
    shell.capture("party__12-no-party-yet__960x640");
    let add = shell.expect_unclipped("id:party-empty-add").center();
    shell.hint_at(add, "New character (Ctrl+N)");
    shell.block_campaign_drafts();
    shell.press("ctrl-n");
    shell.type_text("Ana Brightwater");
    shell.press("escape");
    expect_form_closed(&mut shell);
    shell.click_starting("Unsaved character");
    assert_eq!(typed_form(&mut shell).name, "Ana Brightwater");
    // Enter saves, as Ctrl+S does. A refused one says why, and the keyboard stays in the field.
    shell.press("enter");
    shell.expect_words("Still needed: armor class, maximum HP.");
    assert_eq!(keyboard(), shell.bounds("Name"));
    shell.press("tab");
    assert_eq!(keyboard(), shell.bounds("Level"));
    shell.type_text("21");
    shell.expect_words("Level must be a whole number from 1 to 20.");
    assert_eq!(
        typed_form(&mut shell).level,
        "21",
        "Tab selects the number, so the DM types the new one"
    );
    shell.capture("party__13a-invalid-level__960x640");
    for (field, words) in [
        ("Level", "3"),
        ("Class", "Fighter"),
        ("Armor class", "16"),
        ("Maximum HP", "28"),
        ("Initiative modifier", "+2"),
        ("Passive perception", "13"),
    ] {
        shell.replace_in(Query::under("party-hand-scroll:new", field), words);
    }
    shell.capture("party__13-new-character__960x640");
    let field = shell.expect_bounds("Passive perception", "before the first save");
    assert_eq!(keyboard(), Some(field));
    shell.press("ctrl-s");
    let root = shell.campaign().path;
    let file = root.join("Characters/Ana Brightwater.md");
    assert!(file.exists(), "Ctrl+S writes the note");
    let ana = shell.read_app(|app| app.party.by_hand.members()[0].id);
    assert!(in_lookup(&mut shell, ana), "Lookup has the new character");
    assert_eq!(shell.expect_bounds("Passive perception", "after it"), field);
    assert_eq!(keyboard(), Some(field), "the DM still writes in the field");
    shell.press("backspace");
    shell.type_text("4");
    shell.press("enter");
    let saved = |app: &crate::Splat| app.party.by_hand.members()[0].facts.perception;
    assert_eq!(shell.read_app(saved), Some(14), "Enter saves the character");
    shell.expect_index();
    let found = shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        let item = &index.items[index.position(ana).unwrap()];
        item.entry.fields.stat("passive_perception")
    });
    assert_eq!(found, Some(14), "Lookup has the saved value");
    assert_eq!(keyboard(), Some(field));
    shell.press("backspace");
    shell.type_text("3");
    shell.click("Guest");
    shell.press("ctrl-s");
    shell.read_app(|app| {
        let ana = &app.party.glances(&Default::default())[0];
        assert_eq!(
            (ana.ac, ana.max_hp, ana.hp, ana.perception),
            (Some(16), Some(28), Some(28), Some(13))
        );
    });
    shell.target_starting("Ana Brightwater · Guest · Fighter · Level 3");
    shell.expect_bounds("Delete Ana Brightwater", "the form can delete its note");
    shell.capture("party__14-character-saved__960x640");
    // A clean form follows its note. A dirty form keeps its words and says so.
    let original = std::fs::read_to_string(&file).unwrap();
    let changed = original.replace("level: 3", "level: 2");
    let path = "Characters/Ana Brightwater.md";
    shell.outside_change_of(path, changed.as_bytes(), |root| {
        root.app.party.by_hand.members()[0].facts.level == Some(2)
    });
    assert_eq!(
        typed_form(&mut shell).level,
        "2",
        "the clean form follows the note"
    );
    shell.replace_in("Level", "8");
    shell.outside_change_of(path, original.as_bytes(), |root| {
        root.app.party.by_hand.members()[0].facts.level == Some(3)
    });
    assert_eq!(typed_form(&mut shell).level, "8", "the typed level stays");
    shell.expect_words("On disk: 3");
    shell.expect_words("Changed on disk");
    let copy = "Characters/Ana (copy).md";
    shell.synced_change_of(copy, original.as_bytes(), |root| {
        root.app.party.by_hand.faults().len() == 2
    });
    assert_eq!(typed_form(&mut shell).level, "8");
    shell.expect_contains("Two notes hold Ana Brightwater.");
    shell.expect_no_target("Keep my edits", "neither note is the character's");
    shell.capture("party__duplicate-discard__960x640");
    shell.click("Discard my edits");
    assert!(shell.read_app(|app| app.party.by_hand.form.is_none()));
    for note in [path, copy] {
        assert_eq!(std::fs::read_to_string(root.join(note)).unwrap(), original);
    }
    assert!(splat_campaign::file_batch::remove_read(&root.join(copy), original.as_bytes()).is_ok());
    shell.synced_change_of(path, original.as_bytes(), |root| {
        root.app.party.by_hand.members().len() == 1
    });

    // An edit, then an outside change that the app has not read: Save meets it.
    shell.replace_in("Level", "4");
    shell.click("New character…");
    assert!(shell.shows_text(splat_party::members::SAVE_OR_DISCARD));
    let outside = format!("{original}\nWords from another program.\n");
    splat_campaign::file_batch::outside::write(&file, outside.as_bytes()).unwrap();
    shell.press("ctrl-s");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), outside);
    shell.expect_contains("The note changed.");
    assert_eq!(typed_form(&mut shell).level, "4", "the DM's value stays");
    shell.capture("party__15-changed-on-disk__960x640");
    assert!(
        !shell.shows_text(splat_party::members::SAVE_OR_DISCARD),
        "Save is disabled"
    );
    shell.expect_contains("Undo restores your edits");
    assert!(!shell.update(|root, window, cx| root.should_close(window, cx)));
    shell.click_through(&["id:close-stay", "Load the file"]);
    // A note with a wrong level arrives. It is named, and Ana stays.
    let broken = original.replace("level: 3", "level: three").replace(
        &shell.read_app(|app| app.party.by_hand.members()[0].id.to_string()),
        "0b6c2c58-8f3e-4d0e-9a51-6c6f1b9c0a11",
    );
    shell.synced_change_of("Characters/Broken.md", broken.as_bytes(), |root| {
        !root.app.party.by_hand.faults().is_empty()
    });
    assert_eq!(typed_form(&mut shell).level, "3", "the file's level");
    shell.expect_words("Characters/Broken.md: Level must be a whole number from 1 to 20.");
    shell.capture("party__16-wrong-note__960x640");
    shell.click("Undo discard Ana Brightwater");
    assert_eq!(
        typed_form(&mut shell).level,
        "4",
        "Undo brings the typed level back"
    );

    // With Lookup open at 960 px, the form takes the list's place.
    shell.press("ctrl-k");
    let name = shell.expect_bounds("Name", "the form's Name field");
    assert!(
        name.size.width >= gpui::px(280.0),
        "the form has room beside Lookup: {name:?}"
    );
    shell.capture("party__17-lookup-open__960x640");
    shell.click("Back to the party");
    assert!(
        shell.read_app(|app| app.party.by_hand.dirty()),
        "Back waits"
    );
    assert!(
        !shell.shows_text(splat_party::members::SAVE_OR_DISCARD),
        "the file still needs a choice"
    );
    // The outside words are still not in the draft that the Undo put back.
    shell.click_through(&["Load the file", "Back to the party"]);
    assert!(
        shell.read_app(|app| app.party.by_hand.form.is_none()),
        "Back gives the list back"
    );
    // The page opens a member by itself when it is wide: the first, then the one that was open.
    let ana = shell.read_app(|app| app.party.by_hand.members()[0].id.to_string());
    shell.press("ctrl-k escape");
    shell.press("ctrl-k");
    starts_at(&mut shell, &ana, "the wide page");
    shell.new_member("Bex Hand", "15", "22");
    shell.press("ctrl-s");
    let bex = shell.read_app(|app| app.party.by_hand.members()[1].id.to_string());
    starts_at(&mut shell, &bex, "a new character");
    to_list(&mut shell);
    shell.press("delete");
    starts_at(&mut shell, &ana, "the neighbour");
    shell.press("ctrl-k escape");
    // Lookup says that the HP is no live value, and prints what the DM wrote in the note.
    shell.reload_index(None);
    shell.press("ctrl-k");
    read(&mut shell, "Ana Brightwater");
    shell.expect_words("Fighter · Level 3");
    shell.expect_words("HP is the maximum · Made by hand");
    let initiative = "Initiative +2 · Passive Investigation —";
    shell.expect_words(initiative);
    assert!(finds(&mut shell, initiative));
    shell.press("escape");
    shell.expect_contains("Words from another program.");
    shell.capture("party__18-lookup-by-hand__960x640");
    shell.press("escape");
    delete_by_hand(&mut shell, &file);

    shell.expect_unclipped("Show file: Characters/Broken.md");
    shell.click("Show file: Characters/Broken.md");
    // A campaign synced into Characters stops the whole folder. The DM can still open it.
    let folder = root.join("Characters");
    let other = crate::persistence::Campaign::local(uuid::Uuid::from_u128(2), "Other", &folder);
    let manifest = crate::content_workspace::CampaignDocument::new(&other).unwrap();
    shell.synced_change_of("Characters/Game.md", manifest.text.as_bytes(), |root| {
        root.app.party.by_hand.members().is_empty()
    });
    shell.expect_words(
        "Characters: The path Characters belongs to another campaign. Check Characters/Game.md.",
    );
    shell.capture("party__23-foreign-folder__960x640");
    shell.expect_unclipped("Open folder: Characters");
    shell.click("Open folder: Characters");
    assert_eq!(
        shell.read(|root| root.opened_files.clone()),
        [
            file_url(&folder.join("Broken.md")).unwrap(),
            file_url(&folder).unwrap()
        ]
    );
    assert!(shell.read_app(|app| app.party.by_hand.members().is_empty()));
    assert_eq!(
        std::fs::read_to_string(folder.join("Broken.md")).unwrap(),
        broken
    );
}

/// Lookup finds the note without a return to the window.
fn in_lookup(shell: &mut Shell, id: uuid::Uuid) -> bool {
    shell.expect_index();
    shell.read_app(|app| app.lookup.index().unwrap().position(id).is_some())
}

/// Delete waits while the form has unsaved values. Its Undo puts the note's exact bytes back,
/// leaves a new form alone, and refuses while another note or file holds Ana's place.
fn delete_by_hand(shell: &mut Shell, ana: &std::path::Path) {
    // Rename goes to the character whose menu opened.
    let member = shell.target_starting("Ana Brightwater · Guest · ");
    shell.right_click(&member);
    shell.expect_unclipped(Query::menu("Show file"));
    shell.capture("party-by-hand__file-menu__960x640");
    shell.click(Query::menu("Rename…"));
    shell.press("ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some("Ana Brightwater"));
    // Delete waits for the unsaved form, and the note stays.
    shell.replace_in("Level", "4");
    shell.click("Delete Ana Brightwater");
    assert!(ana.exists(), "the visible Delete waits too");
    assert!(shell.read(|root| root.app.party.by_hand.dirty()));
    // The acts on other notes know that the form waits, so none of them writes this note.
    let note = format!("Characters/{}", ana.file_name().unwrap().to_str().unwrap());
    let waits = |shell: &mut Shell| {
        shell.update(|root, _, _| {
            crate::gui::pages::world::protect(root);
            let campaign = root.app.campaigns.active_id().unwrap();
            root.app.world_notes.waits(campaign, &note)
        })
    };
    assert!(waits(shell));
    shell.click("Discard");
    assert!(!waits(shell));
    // The portrait: the first image the note embeds, found as Obsidian finds it (a short link
    // to a file in another folder of the campaign).
    let mut png = Vec::new();
    image::DynamicImage::new_rgb8(8, 8)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let picture = ana.with_file_name("ana.png");
    splat_campaign::file_batch::outside::write(&picture, &png).unwrap();
    let mut text = std::fs::read_to_string(ana).unwrap();
    text.push_str("\n%% ![[old.png]] %%\n\n`![[old.png]]` in code.\n\n![Ana](ana.png)\n");
    shell.synced_change_of("Characters/Ana Brightwater.md", text.as_bytes(), |root| {
        root.app.party.by_hand.members()[0].portrait.is_some()
    });
    let found = shell.read_app(|app| app.party.glances(&Default::default())[0].portrait.clone());
    assert_eq!(
        found.as_deref(),
        Some(picture.as_path()),
        "the embedded image"
    );
    // The form of a new member keeps its typed values through Ana's Delete and its Undo.
    // Her name is taken: the refusal names the name, and her note stays as it is.
    let ana_bytes = std::fs::read(ana).unwrap();
    shell.new_member("Ana Brightwater", "15", "22");
    shell.press("ctrl-s");
    shell.capture("party__19-name-taken__960x640");
    shell.expect_words("Another note in Characters has this name. Change the name to save.");
    assert_eq!(std::fs::read(ana).ok().as_ref(), Some(&ana_bytes));
    shell.replace_in("Name", "Bram Oakes");
    let id = shell.read_app(|app| app.party.by_hand.members()[0].id);
    let trashed = shell.home().join(".data/Trash/files");
    let trashed = trashed.join(ana.file_name().unwrap());
    focus_ribbon(shell);
    shell.press("home delete");
    shell.expect_words("Deleted “Ana Brightwater”.");
    assert_eq!(
        std::fs::read(&trashed).ok().as_ref(),
        Some(&ana_bytes),
        "the words are in the Trash"
    );
    assert!(!in_lookup(shell, id), "Lookup lost her");
    assert_eq!(typed_form(shell).name, "Bram Oakes");
    shell.capture("party__20-deleted__960x640");
    shell.press("ctrl-z");
    assert_eq!(
        std::fs::read(ana).ok().as_ref(),
        Some(&ana_bytes),
        "the exact bytes"
    );
    assert!(!trashed.exists(), "Undo clears the Trash copy");
    shell.without_trash(|shell| {
        for answer in ["Keep the file", "Delete for good"] {
            focus_ribbon(shell);
            shell.press("home delete");
            let kept = std::fs::read(ana).ok();
            assert_eq!(kept.as_ref(), Some(&ana_bytes), "a question first");
            if answer == "Keep the file" {
                shell.expect_unclipped("Delete for good");
                shell.capture("party-by-hand__delete-for-good__960x640");
            }
            shell.click(answer);
            assert_eq!(ana.exists(), answer == "Keep the file");
        }
        assert!(!trashed.exists());
        shell.click("Undo delete Ana Brightwater");
        assert_eq!(std::fs::read(ana).ok().as_ref(), Some(&ana_bytes));
    });
    assert!(in_lookup(shell, id), "Undo gives her back to Lookup");
    assert_eq!(typed_form(shell).name, "Bram Oakes");
    shell.target_starting("Ana Brightwater · Guest · ");
    // Another note holds Ana now: her Undo would make two, so it waits and says why.
    focus_ribbon(shell);
    shell.press("home delete");
    shell.synced_change_of("Characters/Ana (sync copy).md", &ana_bytes, |root| {
        !root.app.party.by_hand.members().is_empty()
    });
    shell.click("Undo delete Ana Brightwater");
    assert!(!ana.exists(), "no second note with A's id");
    shell.expect_contains("Another note now holds Ana Brightwater.");
    shell.capture("party__22-undo-refused__960x640");
}

/// The selected member's sheet is read, and a signed-in Party page's sync has started.
fn sheet_ready(root: &crate::gui::SplatRoot) -> bool {
    let party = &root.app.party;
    let shown = party.selected_sheet();
    !party.reader.loading()
        && shown.is_some_and(|id| party.reader.sheets.contains_key(id))
        && (root.app.settings.campaign_session().1.is_none()
            || party
                .combat()
                .is_some_and(|sync| sync.enabled == party.combat_sync()))
}

fn signed_in(name: &str, window: gpui::Size<gpui::Pixels>) -> Shell {
    let mut shell = Shell::with_size(name, Seed::Campaign, window);
    shell.open_linked_party();
    shell
}

/// A read of the selected character's sheet, with every group the sync panel can edit (the
/// `signed-in` scenario's sheet).
fn read_sheet(shell: &mut Shell) {
    shell.update_app(receive_sheet);
}

pub(crate) fn receive_sheet(app: &mut crate::Splat) {
    receive_wand(app, serde_json::json!({"maxUses": 3, "numberUsed": 1}));
}

fn receive_wand(app: &mut crate::Splat, charges: serde_json::Value) {
    let sheet = sheet_now(app, charges);
    app.party.simulate_sheet_read(62, &sheet);
}

fn sheet_now(app: &crate::Splat, charges: serde_json::Value) -> serde_json::Value {
    let id: u64 = app
        .party
        .selected_sheet()
        .and_then(|id| id.parse().ok())
        .expect("a selected character");
    serde_json::json!({
        "id": id, "canEdit": true, "removedHitPoints": 4, "temporaryHitPoints": 5,
        "inspiration": true, "bonusHitPoints": 0,
        "deathSaves": {"successCount": 0, "failCount": 0}, "conditions": [],
        "currencies": {"cp": 12, "sp": 30, "ep": 0, "gp": 145, "pp": 2},
        "actions": {"class": [{"id": 1, "entityTypeId": 2, "name": "Second Wind", "limitedUse": {"numberUsed": 1}}]},
        "inventory": [
            {"id": 3, "quantity": 18, "definition": {"name": "Crossbow Bolts"}},
            {"id": 4, "quantity": 1, "limitedUse": charges, "definition": {"name": "Wand of Web"}}
        ],
        "creatures": [{"id": 5, "name": "Grit", "removedHitPoints": 2, "temporaryHitPoints": 0, "definition": {"name": "Mastiff", "averageHitPoints": 5}}],
        "classes": [{"id": 6, "level": 6, "hitDiceUsed": 2, "definition": {"name": "Fighter", "hitDice": 10}}]
    })
}

fn values(shell: &mut Shell, key: &str, field: &str) -> serde_json::Value {
    shell.read_app(|app| app.party.combat().unwrap().values()[key][field].clone())
}

/// Keep the selected sheet and the roster fixed while the reader refreshes, fails
/// and recovers. Every reply travels through the same queue as an online read.
#[test]
fn party_read_feedback() {
    let mut shell = Shell::new("party-read", Seed::Campaign);
    shell.open_linked_party();
    shell.read_changed("9100002", |sheet| sheet.source.fetched_at -= 2 * 3600);
    shell.update_app(|app| {
        let reader = &mut app.party.reader;
        reader.errors.insert(
            reader.members[1].id.clone(),
            "The second read failed.".into(),
        );
    });
    let first = shell.read_app(|app| app.party.reader.members[0].clone());
    let second = shell.read_app(|app| app.party.reader.members[1].clone());
    let details = crate::gui::kit::probe::unique_name(|name| {
        name.starts_with(&format!("{} · ", second.name))
    })
    .unwrap();
    assert!(
        details.contains("Read failed") && details.contains("5 h ago"),
        "{details}"
    );
    shell.expect_words("Read failed");
    shell.expect_words("Last read 3 h ago");
    let card = shell.expect_unclipped(&format!("id:party-member-{}", second.id));
    let words = shell.drawn_words();
    for fact in ["Read failed", "5 h ago"] {
        assert!(
            words
                .iter()
                .any(|(word, at)| card.contains(&at.center()) && word == fact),
            "the failed sheet must show {fact} on its own card"
        );
    }
    let positions = |shell: &mut Shell| {
        [
            "Combat sync",
            "Refresh party",
            "New character…",
            "Stat block",
            &format!("id:party-member-{}", first.id),
        ]
        .map(|name| shell.expect_unclipped(name).origin)
    };
    let before = positions(&mut shell);
    let finish = shell.update_app(|app| app.party.reader.hold_roster());
    assert!(shell.has_text(|s| s.starts_with("Reading…")));
    assert_eq!(positions(&mut shell), before);
    shell.capture_step("party-read__refreshing");
    let roster = shell.read_app(|app| app.party.reader.members.clone());
    finish(Ok(roster));
    shell.settle();
    assert_eq!(positions(&mut shell), before);
    shell.click(&format!("id:party-member-{}", second.id));
    shell.expect_contains("The second read failed.");
    assert_eq!(positions(&mut shell), before);
    shell.capture_step("party-read__stale");
    shell.expect_words("Last read 5 h ago");
    shell.read_changed(&second.id, |_| ());
    assert!(!shell.has_text(|s| s.contains("The second read failed.")));
    assert_eq!(positions(&mut shell), before);
    let sheet = shell.read_app(|app| app.party.sheet(&second.id).unwrap().clone());
    shell.update_app(|app| {
        app.party.reader.sheets.remove(&second.id);
    });
    // The header of the narrowest page has the step in `⋯`, so the words have their own.
    shell.resize(960., 640.);
    shell.press("ctrl-k");
    let words = shell.expect_text("Not read yet.".into());
    let step = shell.expect_unclipped("Refresh party");
    assert!(words.right() < step.left() && words.right() + px(40.) > step.left());
    assert!((words.center().y - step.center().y).abs() < px(2.));
    shell.capture_step("party-read__no-sheet");
    assert!(
        shell
            .drawn_words()
            .iter()
            .any(|(words, _)| words == &second.name)
    );
    shell.screen_reader();
    shell.accessible("Heading", &second.name);
    let asked = |shell: &mut Shell| shell.read_app(|app| app.party.reader.last_check());
    let before = asked(&mut shell);
    shell.click("Refresh party");
    assert_ne!(asked(&mut shell), before, "the press asks for a read");
    let finish = shell.update_app(|app| app.party.reader.hold_roster());
    let during = shell.expect_unclipped("Refresh party");
    assert_eq!(during, step, "the button stays during the read");
    let roster = shell.read_app(|app| app.party.reader.members.clone());
    finish(Ok(roster));
    shell.settle();
    // The first copy of a member's sheet is a new note, and Lookup reads it.
    let copy = sheet.campaign_path(&shell.campaign().path);
    let words = std::fs::read(&copy).unwrap();
    splat_campaign::file_batch::remove_read(&copy, &words).unwrap();
    shell.reload_index(None);
    let note = sheet.definition.splat_id;
    let known = move |root: &crate::gui::SplatRoot| {
        root.app
            .lookup
            .index()
            .is_some_and(|index| index.position(note).is_some())
    };
    assert!(!shell.read(known));
    shell.update_app(|app| app.party.take_read(sheet));
    shell.wait_until("Lookup has the new member", known);
    shell.press("ctrl-k escape");
    shell.resize(1200., 800.);
    let finish = shell.update_app(|app| {
        let reader = &mut app.party.reader;
        reader.members.clear();
        reader.sheets.clear();
        reader.loaded = false;
        reader.hold_roster()
    });
    shell.expect_words("Reading the party…");
    shell.capture_step("party-read__first");
    finish(Err("No roster reply.".into()));
    shell.settle();
    shell.expect_words("Could not read the party");
    shell.expect_words("No roster reply.");
    assert!(!shell.shows_text("No characters yet"));
    shell.expect_unclipped("New character…");
    shell.expect_unclipped("Refresh party");
    shell.capture_step("party-read__failed");
}

/// The DM edited files of a sheet by hand. Party names each before the DM replaces it, and after.
#[test]
fn edited_sheet_files_layout() {
    const ID: &str = "9100001";
    const REPLACE: &str = "Replace with D&D Beyond sheet";
    let edit = |path: &std::path::Path, words: &str| {
        let text = std::fs::read_to_string(path).unwrap();
        let edited = text.replacen("\n# ", &format!("\n{words}\n\n# "), 1);
        assert_ne!(edited, text);
        outside::write(path, edited).unwrap();
    };
    // A read with another HP saves the sheet, and the save finds the edits.
    let read_again = |shell: &mut Shell| {
        shell.read_changed(ID, |sheet| {
            let (mut source, at) = (sheet.source.clone(), sheet.source.fetched_at + 1);
            let lost = source.raw["removedHitPoints"].as_i64().unwrap_or(0);
            source.raw["removedHitPoints"] = (lost + 1).into();
            let campaign = source.campaign_id;
            *sheet =
                EntitySnapshot::from_beyond(source.raw, source.computed, &campaign, ID, at, at)
                    .unwrap();
        });
        shell.settle();
    };
    let sizes = layouts("party-edited-files", Seed::Campaign, |shell| {
        shell.open_linked_party();
        read_again(shell);
        let folder = shell.campaign().path;
        let sheet = shell.read_app(|app| app.party.sheet(ID).unwrap().campaign_path(&folder));
        // The name of an item's note ends with its id.
        let items = ["Plate Armor ", "Rations "].map(|name| {
            let notes = std::fs::read_dir(folder.join("Campaign Package/Items")).unwrap();
            let mut notes = notes.map(|note| note.unwrap().path());
            notes
                .find(|note| {
                    note.file_name()
                        .unwrap()
                        .to_string_lossy()
                        .starts_with(name)
                })
                .unwrap_or_else(|| panic!("no note for {name}"))
        });
        // The message names each file, or its copy, with a link beside the name.
        let named = |shell: &mut Shell, files: &[(&std::path::PathBuf, &str)], copies: bool| {
            for (file, kept) in files {
                let file = file.strip_prefix(&folder).unwrap().display();
                let file = format!("{file}{}", if copies { kept } else { "" });
                let words = shell.expect_text(file.as_str().into());
                let show = shell.expect_unclipped(&format!("Show file: {file}"));
                assert!(show.left() > words.right() && show.size.height >= px(24.));
            }
        };
        // The DM edits a file again after the press, before D&D Beyond answers.
        let press_then_edit = |shell: &mut Shell, files: &[&std::path::PathBuf]| {
            let finish = shell.update_app(|app| app.party.reader.hold_roster());
            shell.click(REPLACE);
            edit(files[0], "The smith asks for 20 gp.");
            let bytes = || files.iter().map(|file| std::fs::read(file).unwrap());
            let mine: Vec<_> = bytes().collect();
            let roster = shell.read_app(|app| app.party.reader.members.clone());
            finish(Ok(roster));
            shell.settle();
            assert!(
                bytes().eq(mine.iter().cloned()),
                "an edit after the press stops the whole Replace"
            );
            mine
        };
        // The second press replaces each file, and the message about the copies names them.
        let replace =
            |shell: &mut Shell, files: &[(&std::path::PathBuf, &str)], mine: &[Vec<u8>]| {
                shell.click(REPLACE);
                shell.wait_until("the files are replaced", |root| {
                    root.app.party.reader.conflicts.is_empty()
                });
                for ((file, kept), mine) in files.iter().zip(mine) {
                    let kept = format!("{}{kept}", file.display());
                    assert_eq!(&std::fs::read(kept).unwrap(), mine);
                    assert_ne!(&std::fs::read(file).unwrap(), mine);
                }
            };
        // One edited file can be the sheet or an item.
        for (file, capture) in [(&sheet, "one"), (&items[1], "one-item")] {
            let files = [(file, ".splat-archive")];
            edit(file, "He owes the smith.");
            read_again(shell);
            shell.expect_contains("sheet has 1 file with your own edits, so Splat stopped updating it. Replacing keeps your version as a copy.");
            named(shell, &files, false);
            let show = format!(
                "Show file: {}",
                file.strip_prefix(&folder).unwrap().display()
            );
            let row = [&show, REPLACE].map(|name| shell.expect_unclipped(name).center().y);
            assert_eq!(row[0], row[1], "one file keeps its choices on one line");
            shell.capture_layout(&format!("party-edited-files__{capture}"));
            let mine = press_then_edit(shell, &[file]);
            shell.expect_contains("files changed after you chose Replace, so nothing was replaced. 1 file has your own edits. Replacing keeps your version as a copy.");
            named(shell, &files, false);
            shell.capture_layout(&format!("party-edited-files__{capture}-changed"));
            replace(shell, &files, &mine);
            shell.expect_contains("sheet now matches D&D Beyond. Your edited version is kept.");
            named(shell, &files, true);
            shell.capture_layout(&format!("party-edited-files__{capture}-kept"));
            shell.click("Dismiss this message");
        }

        for file in items.iter().chain([&sheet]) {
            edit(file, "Dented at the ford.");
        }
        read_again(shell);
        // The first copies stay, so the second ones have the next name.
        let files = [
            (&items[0], ".splat-archive"),
            (&items[1], ".splat-archive.1"),
            (&sheet, ".splat-archive.1"),
        ];
        named(shell, &files, false);
        let question = shell.text_bounds(|words| words.contains("has 3 files with your own edits"));
        let question = question.expect("the question about three files");
        shell.expect_unclipped(REPLACE);
        shell.capture_layout("party-edited-files__several");
        let mine = press_then_edit(shell, &files.map(|(file, _)| file));
        shell.expect_contains("files changed after you chose Replace, so nothing was replaced.");
        named(shell, &files, false);
        shell.capture_layout("party-edited-files__changed");
        replace(shell, &files, &mine);
        shell.expect_contains("files now match D&D Beyond. Your edited versions are kept.");
        named(shell, &files, true);
        shell.capture_layout("party-edited-files__kept");
        shell.click("Dismiss this message");
        assert!(!shell.has_text(|words| words.contains("files now match")));
        question
    });
    // A wider window has the question on one line. A higher one leaves more of the sheet above it.
    assert!(sizes.compact.size.height < sizes.minimum.size.height);
    assert!(sizes.desktop.size.height <= sizes.compact.size.height);
    assert!(sizes.minimum.top() < sizes.narrow.top() && sizes.desktop.top() < sizes.tall.top());
}

#[test]
fn the_first_read_failure_stays_with_refresh() {
    let views = crate::gui::harness::layout(
        "party-first-read-failed",
        Seed::Campaign,
        |shell| {
            shell.open_linked_party();
            shell.settle();
            let finish = shell.update_app(|app| {
                let reader = &mut app.party.reader;
                reader.members.clear();
                reader.sheets.clear();
                reader.loaded = false;
                reader.hold_roster()
            });
            finish(Err("No roster reply.".into()));
            shell.settle();
        },
        |shell| {
            let reason = shell.expect_text("No roster reply.".into());
            shell.expect_contains("Retry in ");
            let wait = shell
                .text_bounds(|text| text.starts_with("Retry in "))
                .expect("visible retry time");
            let refresh = shell.expect_unclipped("Refresh party");
            let new = shell.expect_unclipped("New character…");
            assert!(reason.bottom() <= wait.top() && wait.bottom() <= refresh.top());
            assert!(refresh.top() - reason.bottom() < px(64.));
            assert!(refresh.right() <= new.left());
            shell.expect_unclipped("Party inventory").right() - refresh.left()
        },
    );
    // The whole recovery line fits even at minimum size.
    assert_eq!(views.minimum, views.desktop);
    assert_eq!(views.compact, views.full_4k);
}

const STATE: &str = "id:party-sheet-sync";

/// The state of a sheet's sync, its rests, and the values that wait for a read.
#[test]
fn party_sync_editor() {
    let mut shell = signed_in("signed-in", gpui::size(px(960.), px(640.)));
    shell.expect_words("Reading sheet…");
    shell.click("Change HP");
    shell.expect_no_target("Decrease Current HP", "the sheet is not read yet");
    let owner = shell.read_app(|app| app.party.selected_owner().unwrap());
    let target = shell.update_app(|app| {
        app.party.simulate_sheet_read(
            62,
            &serde_json::json!({
                "id": owner.character, "canEdit": true, "removedHitPoints": 62, "temporaryHitPoints": 0
            }),
        );
        app.party
            .reader
            .member_name(&owner.character.to_string())
            .to_owned()
    });
    shell.expect_unclipped("Increase Current HP");
    shell.press("escape");
    shell.click("Change conditions");
    shell.expect_contains("Splat cannot read this on D&D Beyond");
    shell.press("escape");
    shell.click(STATE);
    let waiting =
        |shell: &mut Shell| shell.read_app(|app| app.party.combat().unwrap().awaiting_action());
    shell.click("Restore to life…");
    assert!(shell.has_text(|s| s.contains(&target) && s.contains("D&D Beyond")));
    shell.expect_unclipped("Restore full HP");
    shell.capture("signed-in__05b-restore-life__960x640");
    shell.press("escape");
    shell.expect_no_target("Restore full HP", "Escape cancels the review");
    shell.click_through(&[STATE, "Long rest…"]);
    shell.expect_unclipped("Take long rest");
    shell.capture("signed-in__05c-long-rest__960x640");
    shell.press("escape");
    assert!(!waiting(&mut shell), "a review sends nothing");
    read_sheet(&mut shell);
    shell.expect_words("Last read 3 h ago");
    shell.click(STATE);
    shell.expect_words("Reads every 15 seconds");
    shell.capture("signed-in__07-party-sync-state__960x640");
    shell.press("escape");
    shell.click("Change HP");
    // A read, its reply and a failed read leave every control in its place.
    let controls = |shell: &mut Shell| {
        [
            "Decrease Current HP",
            "Increase Temporary HP",
            "Combat sync",
            "Refresh party",
        ]
        .map(|name| shell.expect_unclipped(name))
    };
    let before = controls(&mut shell);
    let finish = shell.update_app(|app| app.party.editor_mut(owner).unwrap().hold_read());
    assert_eq!(controls(&mut shell), before, "the read");
    shell.update_app(|app| finish(app.party.editor_mut(owner).unwrap()));
    shell.update_app(|app| {
        app.party
            .editor_mut(owner)
            .unwrap()
            .simulate_read_error("No reply from this sheet.")
    });
    assert_eq!(controls(&mut shell), before, "a failed read");
    shell.expect_words("No reply from this sheet.");
    shell.press("escape");
    shell.capture("signed-in__09-sync-error__960x640");
    let other = shell.read_app(|app| app.party.reader.members[1].id.clone());
    shell.click(&format!("id:party-member-{other}"));
    shell.expect_words("Sync error");
    assert!(!shell.shows_text("No reply from this sheet."));
    shell.click(&format!("id:party-member-{}", owner.character));
    let waits =
        |shell: &mut Shell| shell.read_app(|app| app.party.combat().unwrap().retry_in().is_some());
    assert!(waits(&mut shell));
    shell.click("Refresh party");
    assert!(!waits(&mut shell), "Refresh reads the open sheet at once");
    read_sheet(&mut shell);
    assert!(!shell.shows_text("No reply from this sheet."));
    // A rest whose reply is lost is never sent again.
    shell.update_app(|app| {
        let sync = app.party.editor_mut(owner).unwrap();
        sync.open_rest(true);
        sync.take_rest().unwrap();
        sync.simulate_lost_action();
    });
    shell.expect_words("Sync error");
    shell.expect_contains("No reply about the rest");
    let follow_up = shell.update_app(|app| {
        app.party
            .editor_mut(owner)
            .unwrap()
            .simulate_failure("Read failed.")
    });
    assert!(follow_up.is_none(), "Party never replays the lost rest");
    read_sheet(&mut shell);
    shell.click("Dismiss this message");
    shell.click_through(&[STATE, "Short rest…"]);
    shell.expect_words("This spends no Hit Dice.");
    shell.click("Take short rest");
    assert!(shell.read_app(|app| {
        app.campaign_lock(true)
            .is_some_and(|why| why.contains("sheet"))
    }));
    shell.press("ctrl-q");
    shell.expect_contains("sheet action");
}

fn to_list(shell: &mut Shell) {
    if shell.has_target("Back to the party") {
        shell.click("Back to the party");
    }
}

/// This member's form or sheet took the place of the list.
#[track_caller]
fn expect_opened(shell: &mut Shell, id: &str, why: &str) {
    shell.expect_member(id, why);
    shell.expect_bounds("Back to the party", why);
    shell.expect_no_target(&format!("id:party-member-{id}"), why);
    match id.parse::<uuid::Uuid>() {
        Ok(id) => shell.expect_bounds(
            Query::under(format!("party-hand-scroll:{id}"), "Level"),
            why,
        ),
        Err(_) => shell.expect_bounds("Stat block", why),
    };
}

/// Beside Lookup the list marks this member, and Enter and the picker open it without a step.
/// Without Lookup the page opens it by itself.
#[track_caller]
fn starts_at(shell: &mut Shell, id: &str, way: &str) {
    to_list(shell);
    let row = format!("id:party-member-{id}");
    // The ring of the keyboard covers the mark.
    shell.press("shift-tab");
    let picture = shell.screenshot();
    shell.expect_ring_color(&picture, &row, crate::gui::theme::colors().selected_mark);
    focus_ribbon(shell);
    shell.press("enter");
    expect_opened(shell, id, &format!("{way}: Enter in the list"));
    to_list(shell);
    shell.click("Find a party member");
    shell.press("enter");
    expect_opened(shell, id, &format!("{way}: Enter in the picker"));
    to_list(shell);
    shell.press("ctrl-k escape");
    let (pane, part) = match id.parse::<uuid::Uuid>() {
        Ok(id) => (format!("party-hand-scroll:{id}"), "Level"),
        Err(_) => (format!("party-stats-{id}"), "party-score-strength"),
    };
    shell.expect_bounds(Query::under(pane, part), &format!("{way}: the wide page"));
    shell.press("ctrl-k");
}

type Way = fn(&mut Shell, usize, &str, &str);

/// Each way to a member makes it the current one, and everything that starts at a member starts
/// there. A current member that goes leaves its place to the neighbour.
#[test]
fn every_way_to_a_member_makes_it_current() {
    let mut shell = signed_in("party-current", gpui::size(px(1200.), px(800.)));
    for name in ["Ana Hand", "Bex Hand"] {
        shell.new_member(name, "15", "22");
        shell.press("ctrl-s");
    }
    // A form with unsaved values keeps the page. After a press on another member, or on its own,
    // the keyboard is on the open member, also when an arrow took it away before.
    let hands = shell.read_app(|app| {
        app.party
            .by_hand
            .members()
            .iter()
            .map(|m| m.id)
            .collect::<Vec<_>>()
    });
    let [ana, bex] = [0, 1].map(|at| hands[at].to_string());
    shell.screen_reader();
    let keyboard_on = |shell: &mut Shell, id: &str, why: &str| {
        let name = if id == ana { "Ana Hand" } else { "Bex Hand" };
        let spoken = shell.target_starting(&format!("{name} · "));
        shell.expect_accessible_focus(&spoken);
        for member in ["Ana Hand", "Bex Hand"] {
            let row = shell.target_starting(&format!("{member} · "));
            shell.accessible("Button", &format!("More actions for {row}"));
        }
        let row = shell.expect_bounds(&format!("id:party-member-{id}"), why);
        let ring = shell.expect_bounds("Keyboard row", why);
        assert!(row.contains(&ring.center()), "{why}: {row:?} {ring:?}");
    };
    shell.click(&format!("id:party-member-{ana}"));
    shell.replace_in("Level", "4");
    for pressed in [&bex, &ana] {
        focus_ribbon(&mut shell);
        shell.press("down");
        shell.wait(std::time::Duration::from_millis(150));
        keyboard_on(&mut shell, &bex, "an arrow before the press");
        shell.expect_member(&ana, "the unsaved form stays open");
        shell.expect_words(splat_party::members::SAVE_OR_DISCARD);
        shell.click(&format!("id:party-member-{pressed}"));
        shell.expect_member(&ana, "the unsaved level holds the form");
        shell.press("delete");
        let left = shell.read_app(|app| app.party.by_hand.members().len());
        assert_eq!(
            left, 2,
            "Delete is for the open member, and waits for its values"
        );
        keyboard_on(&mut shell, &ana, "a press that opens no other member");
    }
    shell.press("ctrl-s down");
    keyboard_on(&mut shell, &bex, "the arrow moves the keyboard at once");
    shell.expect_member(&ana, "the reader waits for a pause");
    shell.wait(std::time::Duration::from_millis(150));
    shell.expect_member(&bex, "the reader follows the keyboard after a pause");
    keyboard_on(&mut shell, &bex, "the keyboard stays on the ribbon");
    shell.press("enter");
    shell.expect_member(&bex, "Enter opens the row of the keyboard");
    shell.expect_focus("Name");
    // The form of a new character gives way to a press on a member, and keeps its words.
    shell.click(&format!("id:party-member-{ana}"));
    shell.click("New character…");
    shell.type_text("Cid Hand");
    shell.click(&format!("id:party-member-{bex}"));
    shell.expect_member(&bex, "the press opens the member");
    assert_eq!(
        shell.read_app(|app| app.party.by_hand.form.as_ref().unwrap().id()),
        Some(hands[1])
    );
    shell.click("New character…");
    let typed = shell.read_app(|app| app.party.by_hand.form.as_ref().unwrap().form.name.clone());
    assert_eq!(typed, "Cid Hand", "the form keeps its words");
    shell.click("id:party-hand-discard");
    shell.update_app(|app| app.sessions.party_bar = Some(true));
    shell.press("ctrl-k");
    let members = shell.read_app(|app| {
        let glances = app.party.glances(&Default::default());
        let members = glances.iter().map(|g| (g.id.clone(), g.name.clone()));
        members.collect::<Vec<_>>()
    });
    let ways: [(&str, Way); 4] = [
        ("a press", |shell, _, id, _| {
            shell.click(&format!("id:party-member-{id}"));
        }),
        ("the keys", |shell, at, _, _| {
            shell.press("home");
            (0..at).for_each(|_| shell.press("down"));
            shell.press("enter");
        }),
        ("Find member", |shell, _, _, name| {
            shell.click("Find a party member");
            shell.type_in("Find a character, class or condition", name);
            shell.press("down enter");
        }),
        ("the bar", |shell, _, _, name| {
            shell.click("Session");
            shell.click_starting(&format!("{name} · HP "));
        }),
    ];
    for at in [1, members.len() - 1] {
        let (id, name) = &members[at];
        for (way, act) in ways {
            to_list(&mut shell);
            shell.click(&format!("id:party-member-{}", members[0].0));
            expect_opened(&mut shell, &members[0].0, "the first member");
            to_list(&mut shell);
            act(&mut shell, at, id, name);
            starts_at(&mut shell, id, way);
        }
        to_list(&mut shell);
        if at == 1 {
            shell.update_app(|app| {
                let mut left = app.party.reader.members.clone();
                left.remove(at);
                app.party.reader.simulate_roster(left);
            });
        } else {
            shell.press("delete");
            shell.expect_words(&format!("Deleted “{name}”."));
        }
        let next = members.get(at + 1).unwrap_or(&members[at - 1]);
        starts_at(&mut shell, &next.0, "the neighbour");
    }
}

/// A member made by hand beside the linked ones: each names where its HP comes from, the
/// choice of member holds through a restart, and beside Lookup a sheet takes the list's place
/// with at most two rows of tabs.
#[test]
fn a_member_by_hand_beside_the_linked_ones() {
    let mut shell = signed_in("signed-in-hand", gpui::size(px(960.), px(640.)));
    shell.expect_contains("Last read 3 h ago");
    shell.new_member("Bex Hand", "15", "22");
    shell.press("ctrl-s");
    let id = shell.read_app(|app| app.party.by_hand.members()[0].id);
    shell.capture("signed-in__09-hand-beside-linked__960x640");
    shell.click("Conditions");
    shell.scroll_into_view("Poisoned");
    shell.click_through(&["Exhaustion", "Poisoned"]);
    shell.replace_in("Exhaustion level", "2");
    shell.press("ctrl-s");
    shell.screen_reader();
    shell.expect_unclipped("Exhaustion 2");
    shell.expect_accessible_toggle("CheckBox", "Exhaustion 2", "True");
    let card = shell.target_starting("Bex Hand · ");
    let has = |card: &str| ["Poisoned", "Exhaustion (2)"].map(|name| card.contains(name));
    assert_eq!(has(&card), [true; 2], "{card}");
    shell.capture("signed-in__10-hand-conditions__960x640");
    shell.click_through(&["Poisoned", "Poisoned", "Exhaustion 2"]);
    shell.expect_accessible_toggle("CheckBox", "Exhaustion", "False");
    shell.click("Exhaustion");
    let unsaved = shell.read_app(|app| app.party.by_hand.dirty());
    assert!(!unsaved, "off and on again is no change");
    // One level up and back again gives the words of the note.
    let note = shell.read_app(|app| app.party.by_hand.members()[0].path.clone());
    let note = shell.campaign().path.join(note);
    let words = std::fs::read_to_string(&note).unwrap();
    let march = words.replacen("Exhaustion (2)", "Exhaustion (2) from the march", 1);
    splat_campaign::file_batch::outside::write(&note, march.as_bytes()).unwrap();
    shell.reload_from_disk();
    shell.click("Party");
    shell.scroll_into_view("Increase Exhaustion level");
    shell.click("Increase Exhaustion level");
    assert!(shell.read_app(|app| app.party.by_hand.dirty()));
    shell.click("Decrease Exhaustion level");
    let unsaved = shell.read_app(|app| app.party.by_hand.dirty());
    assert!(!unsaved, "the first level has the words of the note");
    // A wider window puts the open conditions beside the fields, and a smaller one puts them back.
    let beside = |shell: &mut Shell| {
        let conditions = shell.expect_bounds("Exhaustion level", "the section stays open");
        conditions.left() > shell.expect_bounds("Name", "the form").right()
    };
    assert!(!beside(&mut shell));
    shell.resize(1200., 800.);
    assert!(beside(&mut shell));
    shell.resize(960., 640.);
    assert!(!beside(&mut shell));
    splat_campaign::file_batch::outside::write(&note, words.as_bytes()).unwrap();
    shell.reload_from_disk();
    shell.click("Party");
    shell.scroll_into_view("Poisoned");
    shell.click_through(&["Exhaustion 2", "Poisoned"]);
    shell.press("ctrl-s");
    let card = shell.target_starting("Bex Hand · ");
    assert_eq!(has(&card), [false; 2], "{card}");
    // A box that is not saved yet shows again after another page.
    shell.click_through(&["Poisoned", "Session", "Party"]);
    shell.scroll_into_view("Poisoned");
    shell.click("Poisoned");
    focus_ribbon(&mut shell);
    shell.press("home enter");
    read_sheet(&mut shell);
    shell.expect_words("Last read 3 h ago");
    focus_ribbon(&mut shell);
    shell.press("end enter");
    let field = keyboard();
    assert!(field.is_some(), "the form has the keyboard");
    assert_ne!(
        field,
        shell.bounds("New character…"),
        "Bex's form has the keyboard"
    );
    for leave in ["Cancel", "Escape"] {
        shell.click("New character…");
        match leave {
            "Cancel" => shell.click(leave),
            _ => shell.press("escape"),
        }
        assert!(shell.read_app(|app| {
            app.party
                .by_hand
                .form
                .as_ref()
                .is_some_and(|f| f.id() == Some(id))
        }));
        assert_eq!(
            keyboard(),
            field,
            "{leave} gives the keyboard back to the field the DM was in"
        );
    }
    shell.expect_words("Bex Hand");
    assert!(!shell.has_text(|s| s.contains("Last read")));
    shell.expect_bounds("Refresh party", "refresh stays on the manual form");
    let id = id.to_string();
    shell.expect_member(&id, "Cancel opens the member again");
    assert!(
        shell.read_app(|app| app.party.combat_for("9100001").unwrap().ready()),
        "the sync of the last sheet goes on"
    );
    shell.update_app(|app| app.sessions.party_bar = Some(true));
    shell.click("Session");
    let item = shell.target_starting("Bex Hand · HP 22/22");
    assert!(
        item.contains("Made by hand") && !item.contains("from the sheet"),
        "manual HP has no linked source: {item}"
    );
    shell.click("Party");
    shell.type_in("New character…", "Ada Hand");
    shell.press("escape");
    shell.expect_unclipped("Unsaved character Ada Hand");
    let field = keyboard();
    assert!(field.is_some(), "the form of Bex has the keyboard");
    shell.click_starting("Unsaved character");
    shell.press("escape");
    assert_eq!(
        keyboard(),
        field,
        "Escape gives the keyboard back to the field"
    );
    shell.replace_in("Level", "3");
    shell = reopened(shell, "signed-in-hand");
    shell.expect_bounds("Delete Bex Hand", "the form is open again");
    shell.click_starting("Unsaved character");
    shell.expect_words("Save or discard this character first.");
    assert_eq!(typed_form(&mut shell).level, "3");
    shell.click("Discard");
    shell.click_starting("Unsaved character");
    assert_eq!(typed_form(&mut shell).name, "Ada Hand");
    shell.click("Discard");
    shell.expect_member(&id, "Discard returns to Bex");
    shell.update(|root, window, cx| {
        assert!(root.pages.party.members.focus_handle(cx).is_focused(window));
    });
    shell.press("ctrl-k");
    starts_at(&mut shell, &id, "a restart");
    to_list(&mut shell);
    shell.press("home enter");
    shell.expect_unclipped("Back to the party");
    let first = shell.expect_unclipped("Stat block");
    for tab in ["Equipment", "Background"] {
        let tab = shell.expect_unclipped(tab);
        assert!(
            tab.top() - first.top() <= first.size.height + crate::gui::theme::S,
            "two rows of tabs at most: {first:?} {tab:?}"
        );
    }
    shell.capture("signed-in__10-lookup-sheet__960x640");
    shell.click("New character…");
    shell.press("escape");
    expect_form_closed(&mut shell);
    shell.click("Background");
    assert_eq!(shell.read(|root| root.pages.party.page), 5);
    // Without a roster the choice of the DM holds too: the save of a member, and an Undo.
    shell.press("ctrl-k escape");
    shell.new_member("Cid Hand", "12", "9");
    shell.press("ctrl-s");
    shell = reopened(shell, "signed-in-hand");
    shell.expect_bounds("Delete Cid Hand", "the saved member is open again");
    shell.replace_in("Level", "3");
    shell.click("Discard");
    focus_ribbon(&mut shell);
    shell.press("home");
    shell.expect_unclipped("id:party-member-9100001");
    shell.click_through(&["id:party-member-9100001", "Undo discard Cid Hand"]);
    shell.replace_in("Level", "1");
    shell = reopened(shell, "signed-in-hand");
    shell.expect_bounds("Delete Cid Hand", "the member of the Undo is open again");

    // A new form can have the very same name as the member the DM is editing.
    shell.block_campaign_drafts();
    shell.type_in("New character…", "Cid Hand");
    shell.replace_in("Class", "Bard");
    let new = typed_form(&mut shell);
    shell.press("escape");
    shell.replace_in("Level", "5");
    let edit = typed_form(&mut shell);
    shell.update_and_notify(|root| root.checkpoint());
    shell.screen_reader();
    shell.click("id:rail-saved-drafts-trigger");
    let held = "New character · Cid Hand · Party";
    let advice = "Finish editing the saved character first.";
    shell.expect_unclipped(Query::menu("Cid Hand · Party"));
    shell.expect_unclipped(Query::menu(held));
    shell.accessible("MenuItem", &format!("{held}. {advice}"));
    shell.capture_step("party-same-name__drafts");
    shell.click(Query::menu(held));
    shell.expect_words(splat_party::members::SAVE_OR_DISCARD);
    assert_eq!(typed_form(&mut shell), edit);
    shell.press("ctrl-q");
    let saved = "“Cid Hand” in Party has unsaved changes.";
    let waiting = format!("“New character · Cid Hand” in Party has unsaved changes. {advice}");
    for line in [saved, waiting.as_str()] {
        shell.expect_unclipped(Query::link(line));
        shell.accessible("Link", line);
    }
    shell.capture_step("party-same-name__close");
    shell.click(Query::link(&waiting));
    assert_eq!(typed_form(&mut shell), edit);
    shell.click("Discard");
    shell.open_draft(held);
    assert_eq!(typed_form(&mut shell), new);
}

#[test]
fn invalid_hit_dice_layout() {
    let views = crate::gui::harness::layouts("rest-hit-dice", Seed::Campaign, |shell| {
        shell.open_linked_party();
        read_sheet(shell);
        shell.click_through(&[STATE, "Short rest…"]);
        shell.replace_in("Fighter (d10)", "12");
        shell.capture_layout("rest-hit-dice");
        shell.expect_words("Enter 0 to 4.");
        let question = "Send this rest for Brannoch Vale to D&D Beyond? You cannot undo it.";
        let target = shell.expect_text(question.into());
        let send = shell.expect_unclipped("Take short rest");
        assert!(target.bottom() <= send.top());
        shell.expect_unclipped("Cancel");
        shell.expect_unclipped("Fighter (d10)").size
    });
    for size in [
        views.narrow,
        views.compact,
        views.desktop,
        views.tall,
        views.full_4k,
    ] {
        assert_eq!(
            views.minimum, size,
            "the whole form fits at the minimum size"
        );
    }
}

/// Every value of the sheet changes where it stands, and the sync has the change: HP, Inspiration,
/// a condition, a coin, an item's charges, and a short rest that is set up and cancelled.
#[test]
fn party_sync_editor_edits() {
    let mut shell = signed_in("signed-in-edits", gpui::size(px(1200.), px(2400.)));
    let [first, second] =
        shell.read_app(|app| [0, 1].map(|at| app.party.reader.members[at].id.clone()));
    shell.read_changed(&first, |sheet| {
        let second_wind = splat_content::combat::Pool {
            name: "Second Wind".to_owned(),
            max: 3,
            initial: None,
            kind: None,
            level: None,
        };
        let pools = &mut sheet.definition.splat_resources;
        pools.insert("feature_1".to_owned(), second_wind);
        sheet.source.raw["inventory"] = serde_json::json!([
            {"id": 4, "quantity": 1, "limitedUse": {"maxUses": 3, "numberUsed": 1},
             "definition": {"name": "Wand of Web"}}
        ]);
        sheet.source.raw["creatures"] = serde_json::json!([
            {"id": 5, "name": "Grit", "removedHitPoints": 2, "definition": {"name": "Mastiff"}}
        ]);
    });
    read_sheet(&mut shell);
    // A wrong amount of Hit Dice cannot go, and neither can the amount before it.
    shell.click_through(&[STATE, "Short rest…", "Increase Fighter (d10)"]);
    shell.replace_in("Fighter (d10)", "12");
    shell.click("Take short rest");
    shell.expect_words("Enter 0 to 4.");
    shell.capture("signed-in-edits__invalid-hit-dice__1200x2400");
    shell.expect_contains("Send this rest for Brannoch Vale to D&D Beyond?");
    assert!(shell.read_app(|app| app.party.combat().unwrap().form_blocker().is_some()));
    shell.click("Fighter (d10)");
    shell.press("escape");
    shell.expect_unclipped("Take short rest");
    let spend = shell.read_app(|app| {
        let sync = app.party.combat().unwrap();
        assert_eq!(sync.form_blocker(), None);
        let Some(splat_party::combat_sync::SheetAction::ShortRest { hit_dice, .. }) = &sync.form
        else {
            panic!("Escape must keep the short rest open");
        };
        hit_dice.get(&sync.hit_dice()[0].class).copied()
    });
    assert_eq!(spend, Some(1), "Escape restores the selected Hit Dice");
    shell.click("Cancel");
    // A malformed number and one beyond the limit queue no edit, also after a step, Enter and
    // leaving the field.
    shell.click("Change HP");
    for (words, warning) in [("99", "Enter 0 to 62."), ("5x", "Enter a whole number.")] {
        shell.replace_in("Current HP", words);
        shell.press("up enter tab");
        shell.expect_words(warning);
        assert_eq!(values(&mut shell, "hp", "removedHitPoints"), 4);
        assert!(!shell.read_app(|app| app.party.combat().unwrap().dirty()));
    }
    shell.replace_in("Current HP", "58");
    shell.press("enter");
    shell.expect_no_target(
        "Decrease Current HP",
        "Enter sets the HP and closes the layer",
    );
    shell.click_through(&["Change HP", "Decrease Current HP"]);
    assert_eq!(values(&mut shell, "hp", "removedHitPoints"), 5);
    let temp = shell.bounds("Temporary HP");
    let to_temp = (0..6).any(|_| {
        shell.press("tab");
        keyboard() == temp
    });
    assert!(to_temp, "Tab reaches Temporary HP");
    shell.type_text("10");
    shell.press("up up down");
    assert_eq!(values(&mut shell, "hp", "temporaryHitPoints"), 11);
    // Scrolling never edits, also with the well focused.
    let well = shell.expect_bounds("Temporary HP", "the well").center();
    for y in [1., -1.] {
        let notch = gpui::ScrollDelta::Lines(gpui::point(0., y));
        shell.scroll(well, notch, gpui::Modifiers::default());
        assert_eq!(values(&mut shell, "hp", "temporaryHitPoints"), 11);
    }
    shell.press("escape");
    shell.click("Change Inspiration");
    assert_eq!(values(&mut shell, "inspiration", "inspiration"), false);
    shell.click_through(&["Change conditions", "Poisoned"]);
    assert!(shell.read_app(|app| {
        let values = app.party.combat().unwrap().values();
        values["conditions"].get("11").is_some()
    }));
    shell.press("escape");
    shell.expect_words("Sheet: Poisoned");
    shell.click_through(&["Change Second Wind", "Increase Second Wind"]);
    let name = shell.read_app(|app| app.party.reader.member_name(&first).to_owned());
    shell.expect_words(&format!("Set Second Wind of {name} to 2."));
    shell.press("escape");
    shell.click_through(&["Change Grit", "Increase Grit damage taken"]);
    assert_eq!(values(&mut shell, "creature/5", "removedHitPoints"), 3);
    shell.press("escape");
    shell.expect_words("3 damage taken");
    shell.click_through(&["Equipment", "Change coins", "Decrease Gold"]);
    shell.press("escape");
    let card = |id: &str| format!("id:party-member-{id}");
    shell.click(&card(&second));
    read_sheet(&mut shell);
    assert_eq!(values(&mut shell, "currency", "gp"), 145);
    shell.click(&card(&first));
    assert_eq!(values(&mut shell, "currency", "gp"), 144);
    // A read between typing and Tab gives the number another meaning: 2 left, then 2 spent. The
    // field starts again, and nothing goes.
    shell.update_app(|app| receive_wand(app, serde_json::json!({"maxUses": 4, "numberUsed": 2})));
    shell.click("Change Wand of Web");
    shell.expect_words("of 4 left");
    shell.replace_in("Wand of Web charges", "1");
    shell.update_app(|app| receive_wand(app, serde_json::json!({"numberUsed": 2})));
    assert!(!shell.shows_text("of 4 left"));
    shell.press("ctrl-a ctrl-c tab");
    assert_eq!(shell.clipboard_text().as_deref(), Some("2"));
    assert_eq!(
        values(&mut shell, "item/4", "charges"),
        2,
        "2 spent, as D&D Beyond says"
    );
    // The same between a change and its Undo: 2 spent, then 2 left. The next change is another
    // act, and the Undo of the first one refuses.
    let charges = |shell: &mut Shell| values(shell, "item/4", "charges");
    shell.update_app(|app| receive_wand(app, serde_json::json!({"numberUsed": 1})));
    shell.replace_in("Wand of Web charges", "2");
    shell.press("tab");
    shell.update_app(|app| receive_wand(app, serde_json::json!({"numberUsed": 2})));
    shell.update_app(|app| receive_wand(app, serde_json::json!({"maxUses": 4, "numberUsed": 2})));
    shell.replace_in("Wand of Web charges", "1");
    shell.press("enter");
    assert_eq!(charges(&mut shell), 3, "1 of 4 left");
    shell.press("ctrl-z");
    assert_eq!(charges(&mut shell), 2, "2 of 4 left");
    shell.press("ctrl-z");
    assert_eq!(charges(&mut shell), 2, "1 spent is not 1 left");
    shell.expect_contains("has another limit for Wand of Web charges now.");
    shell.click("Change Wand of Web");
    read_sheet(&mut shell);
    shell.expect_words("of 3 left");
    shell.click("Decrease Wand of Web charges");
    assert_eq!(values(&mut shell, "item/4", "charges"), 2);
    shell.press("escape");
    // A rest waits until the changes reach D&D Beyond.
    assert_eq!(
        shell.read_app(|app| app.party.combat().unwrap().action_blocker()),
        Some("Wait until your changes reach D&D Beyond.")
    );
    // Off is the whole party's choice. It keeps the edits, and a read does not turn it on.
    shell.click("Combat sync");
    shell.expect_contains("Splat keeps the changes");
    shell.press("escape");
    assert!(shell.read_app(|app| app.party.combat_sync()));
    shell.click_through(&["Combat sync", "Stop sync", "Refresh party"]);
    for member in [&second, &first] {
        shell.click(&card(member));
        shell.wait(std::time::Duration::from_millis(100));
        assert!(shell.read_app(|app| app.party.combat().is_some_and(|sync| !sync.enabled)));
        shell.click("Change HP");
        shell.expect_words("Combat sync is off, so only Splat has these numbers.");
        shell.expect_words("Turn on Combat sync");
        shell.press("escape");
    }
    assert_eq!(values(&mut shell, "hp", "removedHitPoints"), 5);
    assert_eq!(values(&mut shell, "currency", "gp"), 144);
    // Its press turns the party's switch on.
    shell.click_through(&["Change HP", "Turn on Combat sync"]);
    assert!(shell.read_app(|app| app.party.combat_sync()));
}

fn shows_hp(shell: &mut Shell, hp: &str) -> bool {
    let line = shell.expect_bounds("Change HP", "the HP on the page");
    let inside = |text: &str, at: Bounds<Pixels>| text == hp && line.contains(&at.center());
    shell.unique_text(inside).is_some()
}

/// The DM types the HP where it stands. Enter and a press outside send it, Escape takes the typed
/// number back, and one Undo takes back all the steps of one open layer.
#[test]
fn a_value_changes_where_it_stands() {
    for (width, height) in [(960., 640.), (1200., 800.), (1920., 1080.)] {
        let size = format!("{width}x{height}");
        let mut shell = signed_in(
            &format!("party-values-{size}"),
            gpui::size(px(width), px(height)),
        );
        let step = |step: &str| format!("party-values__{step}__{size}");
        read_sheet(&mut shell);
        let name = shell.read_app(|app| {
            let party = &app.party;
            let id = party.selected_sheet().unwrap();
            party.reader.member_name(id).to_owned()
        });
        let removed = |shell: &mut Shell| values(shell, "hp", "removedHitPoints");
        let mut left = |words: &str| shell.text_bounds(|shown| shown == words).unwrap();
        let (spent, skill) = (left("1 spent, limit unknown"), left("Acrobatics"));
        assert!(spent.right() < skill.left() || spent.left() > skill.right());
        shell.capture(&step("01-sheet"));
        // On the card and on the sheet.
        assert!(shell.expect_hp_on_one_line("/62") > 1, "the temporary HP");
        shell.click("Change HP");
        shell.capture(&step("02-hp"));
        // The number has the keyboard and its text is selected.
        shell.type_text("40");
        shell.press("escape");
        shell.expect_no_target("Decrease Current HP", "Escape closes the layer");
        assert_eq!(removed(&mut shell), 4, "Escape takes the typed number back");
        shell.click("Change HP");
        shell.type_text("40");
        shell.press("tab");
        assert_eq!(removed(&mut shell), 22);
        shell.expect_words(&format!("Set Current HP of {name} to 40."));
        shell.replace_in("Current HP", "0");
        let body = shell
            .expect_bounds("party-sheet-body", "the page")
            .bottom_right();
        shell.click_at(body - gpui::point(px(60.), px(20.)));
        shell.expect_no_target("Decrease Current HP", "a press outside closes the layer");
        assert_eq!(removed(&mut shell), 62, "a press outside leaves the field");
        assert!(shows_hp(&mut shell, "0"));
        shell.expect_words(&format!("Set Current HP of {name} to 0."));
        shell.click_through(&["Change conditions", "Poisoned"]);
        // The conditions stand in columns.
        let named = [
            "Blinded",
            "Charmed",
            "Deafened",
            "Exhaustion",
            "Frightened",
            "Grappled",
            "Incapacitated",
        ];
        let named = named.map(|name| shell.expect_unclipped(name));
        let first = named.iter().filter(|at| at.top() == named[0].top()).count();
        assert!(first > 1 && first < named.len(), "{size}: {named:?}");
        for (at, tick) in named.iter().enumerate() {
            assert_eq!(tick.left(), named[at % first].left(), "{size}: {named:?}");
        }
        shell.capture(&step("03-conditions"));
        let line = shell.expect_bounds(&format!("{name} conditions"), "the card's conditions");
        let drawn = shell.drawn_words();
        let whole = |(words, at): &(String, Bounds<Pixels>)| {
            words == "Poisoned" && line.contains(&at.center())
        };
        assert!(drawn.iter().any(whole), "{size}: {line:?} {drawn:?}");
        shell.press("escape");
        shell.click(&format!("Undo Poisoned of {name}"));
        assert!(!shell.shows_text("Sheet: Poisoned"));
        // The two numbers of the one layer go back together. The condition had its own act.
        shell.press("ctrl-z");
        assert_eq!(removed(&mut shell), 4, "one act for one open layer");
        shell.press("ctrl-shift-z");
        assert_eq!(removed(&mut shell), 62);
        shell.click(STATE);
        shell.capture(&step("04-state"));
        shell.press("escape ctrl-z");
        shell.update_app(|app| app.party.request_combat_sync(false));
        shell.click("Change HP");
        shell.capture(&step("05-sync-off"));
        shell.press("escape");
    }
}

/// One open layer is one act, also over two values. A change outside Splat ends it, so its Undo
/// never takes that back. A spent slot that the import has no pool for changes too.
#[test]
fn one_open_layer_is_one_act() {
    let mut shell = signed_in("party-one-act", gpui::size(px(1200.), px(800.)));
    let name = shell.read_app(|app| {
        let id = app.party.selected_sheet().unwrap();
        app.party.reader.member_name(id).to_owned()
    });
    let read = |shell: &mut Shell, [hurt, temp]: [i64; 2]| {
        shell.update_app(|app| {
            let mut sheet = sheet_now(app, serde_json::json!({"maxUses": 3, "numberUsed": 1}));
            sheet["removedHitPoints"] = hurt.into();
            sheet["temporaryHitPoints"] = temp.into();
            sheet["spellSlots"] = serde_json::json!([{"level": 1, "used": 2}]);
            sheet["conditions"] = serde_json::json!([{"id": 4, "level": 2}]);
            app.party.simulate_sheet_read(62, &sheet);
        });
    };
    let health = |shell: &mut Shell| {
        ["removedHitPoints", "temporaryHitPoints"]
            .map(|part| values(shell, "hp", part).as_i64().unwrap())
    };
    let set = |shell: &mut Shell, name: &str, to: &str| {
        shell.replace_in(name, to);
        shell.press("tab");
    };
    // The imported sheet and the combat value read below start at the same level.
    shell.update_app(|app| {
        let id = app.party.selected_sheet().unwrap();
        let mut record = app.party.sheet(id).unwrap().clone();
        record.initial.conditions = vec![serde_json::json!({"name": "Exhaustion", "level": 2})];
        app.party.take_read(record);
    });
    read(&mut shell, [4, 5]);
    shell.click("Change HP");
    set(&mut shell, "Current HP", "40");
    set(&mut shell, "Temporary HP", "9");
    shell.press("escape");
    shell.expect_words(&format!("Changed Current HP and Temporary HP of {name}."));
    shell.capture("party-one-act__01-two-values__1200x800");
    assert_eq!(health(&mut shell), [22, 9]);
    shell.press("ctrl-z");
    assert_eq!(health(&mut shell), [4, 5], "both values go back");
    shell.press("ctrl-shift-z");
    assert_eq!(health(&mut shell), [22, 9]);

    shell.click("Change HP");
    set(&mut shell, "Current HP", "41");
    read(&mut shell, [21, 9]);
    read(&mut shell, [32, 9]);
    set(&mut shell, "Current HP", "25");
    shell.press("escape");
    assert_eq!(health(&mut shell), [37, 9]);
    for why in ["the player’s 30 HP come back", "and nothing replaces them"] {
        shell.press("ctrl-z");
        assert_eq!(health(&mut shell), [32, 9], "{why}");
    }

    shell.expect_words("2 spent, limit unknown");
    shell.click_through(&[
        "Change Spell slots, level 1",
        "Decrease Spell slots, level 1",
    ]);
    shell.press("escape");
    assert_eq!(values(&mut shell, "slots", "level1"), 1);
    shell.expect_words("1 spent, limit unknown");
    // The tick, the level and the summary of the sheet are one value.
    shell.expect_words("Sheet: Exhaustion 2");
    shell.screen_reader();
    shell.click("Change conditions");
    shell.expect_unclipped("Exhaustion 2");
    shell.expect_accessible_toggle("CheckBox", "Exhaustion 2", "True");
    shell.click("Increase Exhaustion level");
    shell.expect_unclipped("Exhaustion 3");
    shell.expect_accessible_toggle("CheckBox", "Exhaustion 3", "True");
    shell.expect_words("Sheet: Exhaustion 3");
    shell.capture("party-one-act__exhaustion__1200x800");
    shell.click("Exhaustion 3");
    shell.expect_accessible_toggle("CheckBox", "Exhaustion", "False");
    shell.press("escape");
    assert_eq!(
        values(&mut shell, "conditions", "4"),
        serde_json::Value::Null
    );
    shell.press("ctrl-z");
    assert_eq!(values(&mut shell, "conditions", "4"), 2);
}

/// The open fight holds the HP of its members, so the sheet gets nothing. After the fight each
/// value stays the fight's until the DM sets that value.
#[test]
fn the_fight_holds_the_values_until_it_ends() {
    let mut shell = Shell::new("party-values-fight", Seed::Campaign);
    shell.open_linked_party();
    shell.update_app(crate::gui::pages::sessions::tests::play_new_session);
    crowded_fight(&mut shell);
    shell.click("Party");
    shell.click_starting("Iselle Marrowind · ");
    shell.wait_until("the editor of the sheet", sheet_ready);
    shell.read_changed("9100002", |sheet| sheet.initial.death_saves.failures = 1);
    shell.update_app(|app| {
        let sheet = serde_json::json!({
            "id": 9100002, "canEdit": true, "removedHitPoints": 0, "temporaryHitPoints": 0,
            "deathSaves": {"successCount": 0, "failCount": 1},
            "inspiration": false, "bonusHitPoints": 0, "conditions": []
        });
        app.party.simulate_sheet_read(38, &sheet);
    });
    let removed = |shell: &mut Shell| values(shell, "hp", "removedHitPoints");
    assert!(shows_hp(&mut shell, "19"), "the fight's HP");
    shell.click("Change HP");
    shell.expect_words("The open fight holds these values.");
    shell.expect_no_target("Decrease Current HP", "the sheet gets no HP of a fight");
    // A number that the DM types for the HP goes nowhere else.
    shell.type_text("22");
    shell.press("tab");
    assert_eq!(values(&mut shell, "hp_bonus", "bonusHitPoints"), 0);
    shell.expect_no_target("Increase Maximum HP modifier", "only the link");
    shell.capture("party-values__06-in-a-fight__1200x800");
    shell.click("Open in the fight");
    assert_eq!(shell.page(), Page::Run);
    shell.expect_unclipped("Current HP");
    // The keyboard is in the HP that the DM pressed. A number there leaves the initiative alone.
    let held = |shell: &mut Shell| {
        shell.read_run(|run| {
            let mut all = run.state().participants.iter();
            let iselle = all.find(|p| p.name == "Iselle Marrowind").unwrap();
            (iselle.hp(), iselle.initiative)
        })
    };
    let (hp, initiative) = held(&mut shell);
    assert_eq!(hp, Some(19));
    shell.type_text("7");
    shell.press("enter");
    assert_eq!(held(&mut shell), (Some(7), initiative));
    shell.click("id:run-undo");
    assert_eq!(held(&mut shell), (Some(19), initiative));
    let run = shell.read_app(|app| app.encounters.run().unwrap().id());
    let fight_ends = |shell: &mut Shell| {
        shell.update_app(|app| {
            let session = app.sessions.current().expect("the session being played");
            app.timeline.move_run_to_session(run, session, "tonight");
        });
        shell.wait_until("the last fight of the session", |root| {
            let party = &root.app.party;
            let iselle = party.sheet("9100002").unwrap().definition.splat_id;
            party.story().fight_of(iselle).is_some()
        });
        shell.click("Party");
    };
    // The DM pauses the fight, sets another number, and the fight goes on. Its HP is newer.
    shell.update_app(|app| {
        let campaign = app.campaigns.active_campaign().unwrap();
        app.encounters.close_shown_run(&campaign, false);
    });
    fight_ends(&mut shell);
    shell.update_app(|app| {
        let member = app.party.sheet("9100002").unwrap().definition.splat_id;
        app.party
            .set_own(member, splat_party::party::Health::Hp, 20);
        app.party.end_edit();
    });
    assert!(shows_hp(&mut shell, "20"));
    shell.update_app(|app| {
        let campaign = app.campaigns.active_campaign().unwrap();
        let path = app
            .encounters
            .saved_files()
            .unique(run)
            .unwrap()
            .path
            .clone();
        app.encounters.open_saved_run(&path, &campaign);
        let run = app.encounters.run_mut().expect("the fight goes on");
        let at = index_in(run, "Iselle Marrowind");
        for hp in [5, 19] {
            run.run_command(crate::encounter_run::Command::Health(
                at,
                Some(hp),
                Some(38),
            ));
        }
    });
    shell.show_page(Page::Run);
    shell.click_through(&["Fight menu", "End fight…"]);
    shell.click_through(&["id:run-end-confirm", "Close fight"]);
    fight_ends(&mut shell);
    assert!(shows_hp(&mut shell, "19"), "the last fight's HP");
    // Another value of the same character leaves the fight's HP on the page.
    shell.click_through(&["Change conditions", "Poisoned"]);
    shell.press("escape");
    assert!(shows_hp(&mut shell, "19"), "the sheet speaks for one value");
    // The sheet has an old failure, which the fight does not. Undo of both saves hides it again.
    let saves = |shell: &mut Shell| {
        shell.read_app(|app| {
            let record = app.party.sheet("9100002").unwrap();
            app.party.death_saves(&Default::default(), record)
        })
    };
    assert_eq!(saves(&mut shell), None);
    let both = ["successes", "failures"].map(|save| format!("Increase Death save {save}"));
    shell.click_through(&["Change HP", &both[0], &both[1]]);
    shell.press("escape");
    let both = Some("Successes 1 · Failures 2".to_owned());
    assert_eq!(saves(&mut shell), both);
    shell.press("ctrl-z");
    assert_eq!(saves(&mut shell), None);
    shell.press("ctrl-shift-z");
    assert_eq!(saves(&mut shell), both);
    shell.press("ctrl-z");
    shell.click("Change HP");
    shell.capture("party-values__07-after-a-fight__1200x800");
    shell.type_text("22");
    shell.press("enter");
    assert!(shows_hp(&mut shell, "22"));
    assert_eq!(removed(&mut shell), 38 - 22);
    // Undo gives the sheet its own old value, and the page the fight's.
    shell.click("Undo Current HP of Iselle Marrowind");
    assert_eq!(removed(&mut shell), 0, "the sheet had 38 HP");
    assert!(shows_hp(&mut shell, "19"), "the page had the fight's HP");
    shell.press("ctrl-shift-z");
    assert!(shows_hp(&mut shell, "22"));
    assert_eq!(removed(&mut shell), 38 - 22);
    // The change did not go. Discard gives the page and the next fight the last fight's HP again.
    let next = |shell: &mut Shell| {
        shell.read_app(|app| {
            let member = app.party.sheet("9100002").unwrap().definition.splat_id;
            let carry = &app.encounters.carry;
            let party = app.party.glances(&Default::default());
            let page = party.iter().find(|one| one.id == "9100002").unwrap().hp;
            (page, carry.hp(member, None).and_then(|([hp, _], _)| hp))
        })
    };
    assert_eq!(next(&mut shell), (Some(22), Some(22)));
    shell.click_through(&["Combat sync", "Stop sync"]);
    shell.click(Query::under("party-review", "Unsent sheet changes"));
    shell.click("Discard changes to Iselle Marrowind");
    assert_eq!(next(&mut shell), (Some(19), Some(19)));
    shell.click("Undo discard Iselle Marrowind");
    assert_eq!(next(&mut shell), (Some(22), Some(22)));
}

/// The first linked character, whose HP the DM and the fights of a campaign change.
struct Hero {
    shell: Shell,
    sheet: String,
    name: String,
    member: uuid::Uuid,
    max: i64,
}

impl Hero {
    /// The DM plays a new session.
    fn in_play(name: &str) -> (Self, uuid::Uuid) {
        let mut shell = signed_in(name, gpui::size(px(1200.), px(800.)));
        let session = shell.update_app(|app| {
            crate::gui::pages::sessions::tests::play_new_session(app);
            app.sessions.gv_selected().unwrap()
        });
        shell.settle();
        let (sheet, name, member, max) = shell.read_app(|app| {
            let sheet = app.party.selected_sheet().unwrap().to_owned();
            let record = app.party.sheet(&sheet).unwrap();
            let name = app.party.reader.member_name(&sheet).to_owned();
            let max = record.stat("max_hp").unwrap();
            (sheet, name, record.definition.splat_id, max)
        });
        let hero = Self {
            shell,
            sheet,
            name,
            member,
            max,
        };
        (hero, session)
    }

    fn hp(&mut self) -> i64 {
        let party = self
            .shell
            .read_app(|app| app.party.glances(&Default::default()));
        let hero = party.iter().find(|one| one.id == self.sheet).unwrap();
        hero.hp.unwrap()
    }

    #[track_caller]
    fn dm_sets(&mut self, hp: i64) {
        set_party_hp(&mut self.shell, self.member, hp);
        assert_eq!(self.hp(), hp, "the DM's number");
    }

    /// The DM makes a new session.
    fn makes_session(&mut self) -> uuid::Uuid {
        let session = self.shell.update_app(|app| {
            crate::gui::pages::sessions::tests::create_default_session(app);
            app.sessions.gv_selected().unwrap()
        });
        self.shell.settle();
        session
    }

    fn rests(&mut self, session: uuid::Uuid) -> String {
        rests(&mut self.shell, session)
    }

    /// A fight of `session` leaves the hero at `hp`, and the session is on the page.
    #[track_caller]
    fn fights(&mut self, session: uuid::Uuid, hp: i64) {
        self.fight(session, hp);
        assert_eq!(self.hp(), hp, "the last fight's HP");
    }

    fn fight(&mut self, session: uuid::Uuid, hp: i64) {
        let run = uuid::Uuid::from_u128(hp.unsigned_abs().into());
        self.shell.update_app(|app| {
            read_fights(app);
            let path = app.encounters.paused_run().unwrap().path.clone();
            let file = std::fs::read(&path).unwrap();
            let mut file: serde_json::Value = serde_json::from_slice(&file).unwrap();
            file["id"] = run.to_string().into();
            let rows = file["state"]["participants"].as_array_mut().unwrap();
            let row = rows
                .iter_mut()
                .find(|row| row["name"] == self.name)
                .unwrap();
            row["hp"] = hp.into();
            if hp > self.max {
                row["max_hp"] = (hp + 2).into();
            }
            let copy = path.with_file_name(format!("{run}.json"));
            splat_campaign::file_batch::outside::write(copy, file.to_string()).unwrap();
            read_fights(app);
            let fact = crate::timeline::RunFact {
                id: run,
                copied_from: None,
                name: format!("Fight {hp}"),
                round: 1,
                state: crate::timeline::RunState::Running,
                act: Default::default(),
                past_outcomes: Default::default(),
            };
            app.timeline.record_run(&fact, Some(session), true);
            app.timeline.save();
        });
        self.shell.settle();
    }

    /// Something else writes this file.
    fn outside(&mut self, path: &std::path::Path, change: impl FnOnce(&str) -> Vec<u8>) {
        let old = std::fs::read(path).unwrap();
        let changed = change(&String::from_utf8_lossy(&old));
        assert_ne!(changed, old, "a change of {}", path.display());
        splat_campaign::file_batch::outside::write(path, changed).unwrap();
        self.shell.update_app(|app| {
            app.sessions.refresh();
            app.timeline.read_if_changed();
        });
        self.shell.settle();
    }

    /// The file and the date of a session.
    fn note_of(&mut self, session: uuid::Uuid) -> (std::path::PathBuf, String) {
        self.shell.update_app(|app| {
            let note = app.sessions.gv_note_of(session).unwrap();
            (note.path.clone(), note.date.clone())
        })
    }

    fn date(&mut self, session: uuid::Uuid, date: &str) {
        let (path, was) = self.note_of(session);
        if was != date {
            self.outside(&path, |text| text.replacen(&was, date, 1).into_bytes());
        }
    }
}

/// The DM records a long rest in `session` and counts it for starting HP.
fn rests(shell: &mut Shell, session: uuid::Uuid) -> String {
    let rest = shell.update_app(|app| {
        let kind = crate::timeline::Kind::LongRest;
        let rest = app.timeline.add(kind, Some(session));
        app.sessions.count_rest(&mut app.timeline, &rest, true);
        app.timeline.save();
        rest
    });
    shell.settle();
    rest
}

/// The HP that the DM set counts until a later fight. A new fight is later than the deleted ones,
/// also after a restart.
#[test]
fn a_new_fight_is_later_than_the_deleted_ones() {
    let name = "party-hp-deleted-fights";
    let (mut hero, tonight) = Hero::in_play(name);
    hero.fights(tonight, 9);
    hero.fights(tonight, 8);
    hero.dm_sets(20);
    hero.shell.update_app(|app| {
        let events = app.timeline.events().iter();
        let fights = events.filter(|event| event.run.is_some());
        let fights: Vec<_> = fights.map(|event| event.id.clone()).collect();
        assert_eq!(fights.len(), 2);
        for fight in fights {
            assert!(app.timeline.remove(&fight, &[]));
        }
        app.timeline.save();
    });
    hero.shell.settle();
    assert_eq!(hero.hp(), 20, "no later fight");
    hero.shell = reopened(hero.shell, name);
    hero.shell
        .update_app(|app| assert!(app.sessions.play_shown(tonight, &app.timeline).is_ok()));
    hero.shell.settle();
    assert_eq!(hero.hp(), 20, "a restart keeps it");
    hero.fights(tonight, 5);
}

#[test]
fn party_and_lookup_use_the_sheet_limit_after_a_fight() {
    let (mut hero, tonight) = Hero::in_play("party-raised-maximum");
    hero.fight(tonight, hero.max + 3);
    let shell = &mut hero.shell;
    let card = shell.target_starting(&format!("{} · ", hero.name));
    assert!(card.contains(&format!("HP {0}/{0}", hero.max)), "{card}");
    shell.press("ctrl-k");
    shell.expect_index();
    read(shell, &hero.name);
    let line = shell.expect_unclipped("Sheet comparisons");
    let full = hero.max.to_string();
    assert!(
        shell
            .unique_text(|word, at| word == full && line.contains(&at.center()))
            .is_some()
    );
}

/// The DM counts a rest in a session that is still to come. It gives no HP before the DM plays that
/// session, and then it is later than all that happened.
#[test]
fn a_rest_gives_its_hp_when_its_session_is_played() {
    let (mut hero, tonight) = Hero::in_play("party-hp-later-rest");
    let sheet = hero.hp();
    assert_ne!(sheet, hero.max);
    hero.fights(tonight, 9);
    hero.dm_sets(12);
    let later = hero.makes_session();
    assert_ne!(later, tonight);
    let rest = hero.rests(later);
    assert_eq!(hero.hp(), 12, "the rest waits for its session");
    hero.fights(tonight, 7);
    hero.dm_sets(11);
    hero.shell.update_app(|app| {
        assert!(app.sessions.gv_end_play());
        assert!(app.sessions.play_shown(later, &app.timeline).is_ok());
    });
    hero.shell.settle();
    assert_eq!(hero.hp(), hero.max, "the DM plays the session of the rest");
    hero.dm_sets(13);
    hero.shell
        .update_app(|app| assert!(app.timeline.remove(&rest, &[])));
    hero.shell.settle();
    assert_eq!(hero.hp(), 13, "nothing later came");

    // That session had no fight. The DM records its rest after play. The next session has no rest,
    // so the sheet speaks again in place of the DM's number.
    hero.shell
        .update_app(|app| assert!(app.sessions.gv_end_play()));
    hero.shell.settle();
    hero.rests(later);
    hero.shell
        .update_app(crate::gui::pages::sessions::tests::play_new_session);
    hero.shell.settle();
    assert_eq!(hero.hp(), sheet, "the rest came after the DM's number");
}

/// What happens in a session of today, after an older session with a fight and the DM's 12 HP.
#[derive(Clone, Copy, Debug)]
enum Step {
    /// Party and a new fight have this HP. 0 is full.
    Is(i64),
    Sheet,
    Rest,
    /// The DM adds a rest on the Timeline page, and it does not count.
    Notes,
    /// The button on the result of that rest.
    Counts,
    RestByHand,
    /// A rest from a session to come goes to this one.
    RestMoves,
    /// A sync brings the Timeline of an earlier Splat, without an order.
    OrderGoes,
    Untick,
    Delete,
    Unassign,
    AssignLater,
    Shorten,
    UndoRest,
    Words,
    Date(&'static str),
    Play,
    UndoPlay,
    EndPlay,
    /// The button on the result of End play.
    Resume,
    /// The DM plays a newer session of today.
    Newer,
    ReplayNewer,
    /// The older session has one more fight.
    OldFight(i64),
    Fight(i64),
    Sets(i64),
    Restart,
    /// Splat cannot read the Timeline.
    Breaks,
    Mended,
    /// Another program writes the Timeline while an edit is not saved.
    Conflict,
    UseDisk,
}

/// The session in play orders its rests, in each way that it came into play. Another session that
/// is over does not, and a rest without an order ends no number of the DM and brings none back.
#[test]
fn each_way_to_a_rest_gives_the_same_hp_on_party_and_in_a_fight() {
    use Step::*;
    const TODAY: &str = "2026-01-01";
    const PAST: &str = "2025-10-01";
    const LATER: &str = "2026-02-01";
    let cases: &[(&str, &[Step])] = &[
        ("planned", &[Rest, Is(0), Play, Is(0)]),
        ("words before play", &[Rest, Words, Is(0), Play, Is(0)]),
        (
            "a past date of the newest session",
            &[Rest, Date(PAST), Is(0), Play, Is(0)],
        ),
        (
            "a wrong past date",
            &[
                Rest,
                Date(LATER),
                Newer,
                Is(12),
                Date(PAST),
                Is(12),
                Date(LATER),
                Is(12),
                Play,
                Is(0),
            ],
        ),
        ("made in play", &[Play, Rest, Is(0)]),
        ("made after play", &[Play, EndPlay, Rest, Is(0)]),
        ("moved in play", &[Play, RestMoves, Is(0)]),
        ("moved after play", &[Play, EndPlay, RestMoves, Is(0)]),
        ("by hand after play", &[Play, EndPlay, RestByHand, Is(12)]),
        (
            "by hand after play and a restart",
            &[Play, EndPlay, Restart, RestByHand, Is(12)],
        ),
        (
            "by hand after play, played again",
            &[Play, EndPlay, RestByHand, Play, Is(0)],
        ),
        ("by hand in play", &[Play, RestByHand, Is(0)]),
        ("sync in play", &[Rest, Play, Is(0), OrderGoes, Is(0)]),
        (
            "deleted before play",
            &[Rest, Delete, Play, Is(12), UndoRest, Is(0)],
        ),
        ("a restart", &[Rest, Play, Restart, Play, Is(0)]),
        (
            "a file that Splat cannot read",
            &[Rest, Breaks, Play, Mended, Is(0)],
        ),
        (
            "that file until play ended",
            &[Rest, Breaks, Play, EndPlay, Mended, Is(0)],
        ),
        (
            "a restart with that file",
            &[Rest, Breaks, Play, Restart, Mended, Play, Is(0)],
        ),
        (
            "a conflict",
            &[Rest, Conflict, Play, Is(0), Words, Is(0), UseDisk, Is(0)],
        ),
        (
            "a conflict until play ended",
            &[Rest, Conflict, Play, EndPlay, UseDisk, Is(0)],
        ),
        (
            "counted in the result after play ended",
            &[Notes, Is(12), Play, EndPlay, Counts, Is(0)],
        ),
        (
            "by hand in an old session, and play of a newer one goes on",
            &[
                Date(PAST),
                Newer,
                RestByHand,
                Is(12),
                EndPlay,
                Is(12),
                Resume,
                Is(12),
            ],
        ),
        (
            "by hand after a fight",
            &[Play, Fight(7), RestByHand, Is(7)],
        ),
        (
            "by hand, with a fight after the number",
            &[Play, EndPlay, OldFight(7), RestByHand, Is(0)],
        ),
        (
            "a number after a rest without an order, and its delete",
            &[Play, EndPlay, RestByHand, Sets(13), Is(13), Delete, Is(13)],
        ),
        (
            "the same without its tick",
            &[Play, EndPlay, RestByHand, Sets(13), Untick, Is(13)],
        ),
        (
            "a number on a wrong date",
            &[
                Rest,
                Date(PAST),
                Sets(13),
                Date(TODAY),
                Is(13),
                Play,
                Is(13),
            ],
        ),
        (
            "the next day the DM starts the newer session again",
            // The test clock stays still. Give the older note yesterday’s date.
            &[
                Rest,
                Newer,
                Is(12),
                EndPlay,
                Date("2025-12-31"),
                Is(12),
                ReplayNewer,
                Sheet,
            ],
        ),
        (
            "unticked before play",
            &[Rest, Untick, Play, EndPlay, Is(12), UndoRest, Is(0)],
        ),
        (
            "deleted until after play",
            &[Rest, Delete, Play, EndPlay, Is(12), UndoRest, Is(0)],
        ),
        (
            "unassigned before play",
            &[Rest, Unassign, Play, EndPlay, Is(12), UndoRest, Is(0)],
        ),
        (
            "assigned to a later session before play",
            &[Rest, AssignLater, Play, EndPlay, Is(12), UndoRest, Is(0)],
        ),
        (
            "a short rest during play",
            &[Rest, Shorten, Play, EndPlay, Is(12), UndoRest, Is(0)],
        ),
        (
            "the rest came before its session’s fight",
            &[Rest, Delete, Play, Fight(7), EndPlay, UndoRest, Is(7)],
        ),
        (
            "a later fight still comes after the rest when its tick returns",
            &[
                Rest,
                Untick,
                Play,
                EndPlay,
                OldFight(7),
                Sets(13),
                UndoRest,
                Is(13),
            ],
        ),
        (
            "taking back the start keeps the deleted rest waiting",
            &[Rest, Delete, Play, UndoPlay, UndoRest, Newer, Is(12)],
        ),
        (
            "the rest returned and went again before the DM took the start back",
            &[
                Rest,
                Delete,
                Play,
                UndoRest,
                Is(0),
                Delete,
                UndoPlay,
                UndoRest,
                Newer,
                Is(12),
            ],
        ),
        (
            "play of a newer session while the older rest is deleted",
            &[Rest, Delete, Date(PAST), Newer, EndPlay, UndoRest, Sheet],
        ),
        (
            "the DM only took back the delete of a rest written by hand",
            &[Play, EndPlay, RestByHand, Delete, UndoRest, Is(12)],
        ),
    ];
    let mut wrong = Vec::new();
    for (at, (case, steps)) in cases.iter().enumerate() {
        let name = format!("party-hp-each-rest-{at}");
        let (mut hero, old) = Hero::in_play(&name);
        let sheet = hero.hp();
        hero.fights(old, 9);
        hero.dm_sets(12);
        let ends = |hero: &mut Hero| {
            hero.shell
                .update_app(|app| assert!(app.sessions.gv_end_play()));
            hero.shell.settle();
        };
        ends(&mut hero);
        hero.date(old, "2025-12-01");
        let tonight = hero.makes_session();
        hero.date(tonight, TODAY);
        let timeline = hero
            .shell
            .read_app(|app| app.timeline.path().unwrap().to_owned());
        let (mut rest, mut whole) = (String::new(), String::new());
        let mut newer = None;
        for (nth, step) in steps.iter().enumerate() {
            match *step {
                Is(_) | Sheet => {
                    let hp = match *step {
                        Is(0) => hero.max,
                        Is(hp) => hp,
                        _ => sheet,
                    };
                    let party = hero.hp();
                    let member = hero.member;
                    let fight = hero
                        .shell
                        .read_app(|app| app.encounters.carry.hp(member, None));
                    let shown = (Some(party), fight.and_then(|([hp, _], _)| hp));
                    if shown != (Some(hp), Some(hp)) {
                        wrong.push((*case, nth, hp, shown));
                    }
                }
                Rest => rest = hero.rests(tonight),
                Notes => {
                    hero.shell
                        .click_through(&["Timeline", "Add long rest to Timeline"]);
                    let own = hero.shell.read_app(|app| {
                        let id = app.timeline_page.selected.as_ref().unwrap();
                        app.timeline.events()[app.timeline.position(id).unwrap()].session
                    });
                    assert_eq!(own, Some(tonight));
                }
                Counts => hero.shell.click("Start at full HP"),
                RestByHand | RestMoves => {
                    let from = match step {
                        RestMoves => {
                            let next = hero.makes_session();
                            hero.date(next, LATER);
                            next
                        }
                        _ => tonight,
                    };
                    let kind = crate::timeline::Kind::LongRest;
                    rest = (hero.shell).update_app(|app| app.timeline.add(kind, Some(from)));
                    hero.shell.update_app(|app| {
                        let (sessions, book) = (&app.sessions, &mut app.timeline);
                        if from == tonight {
                            book.edit_event(&rest, |event| event.restores = true);
                        } else {
                            book.set_restores(&rest, true, true);
                            let to_come = sessions.is_to_come(Some(tonight), book);
                            book.set_session(&rest, Some(tonight), to_come);
                        }
                        book.save();
                    });
                }
                OrderGoes => hero.outside(&timeline, |text| {
                    let (before, after) = text.split_once(" hp_order=").unwrap();
                    let after = after.trim_start_matches(|c: char| c.is_ascii_digit());
                    format!("{before}{after}").into_bytes()
                }),
                Untick => hero
                    .shell
                    .update_app(|app| app.timeline.set_restores(&rest, false, false)),
                Delete => hero
                    .shell
                    .update_app(|app| assert!(app.timeline.remove(&rest, &[]))),
                Unassign => hero
                    .shell
                    .update_app(|app| app.timeline.set_session(&rest, None, false)),
                AssignLater => {
                    let later = hero.makes_session();
                    hero.date(later, LATER);
                    hero.shell
                        .update_app(|app| app.timeline.set_session(&rest, Some(later), true));
                }
                Shorten => hero.shell.update_app(|app| {
                    app.timeline
                        .set_kind(&rest, crate::timeline::Kind::ShortRest)
                }),
                UndoRest => hero.shell.update_app(|app| {
                    let act = app.timeline.acts.of(&rest).unwrap().id;
                    assert!(app.timeline.undo(act));
                }),
                Words => {
                    let (path, _) = hero.note_of(tonight);
                    hero.outside(&path, |text| {
                        let title = "## What happened\n";
                        let words = format!("{title}\nThey met at dawn.\n");
                        text.replacen(title, &words, 1).into_bytes()
                    });
                }
                Date(date) => hero.date(tonight, date),
                Play => hero.shell.update_app(|app| {
                    assert!(app.sessions.play_shown(tonight, &app.timeline).is_ok())
                }),
                UndoPlay => hero.shell.click_through(&["Session", "Undo start of play"]),
                EndPlay => ends(&mut hero),
                Resume => hero.shell.click_through(&["Session", "Resume play"]),
                Newer | ReplayNewer => {
                    if matches!(step, Newer) {
                        let next = hero.makes_session();
                        hero.date(next, TODAY);
                        newer = Some(next);
                    }
                    let next = newer.unwrap();
                    (hero.shell).update_app(|app| {
                        assert!(app.sessions.play_shown(next, &app.timeline).is_ok())
                    });
                }
                OldFight(hp) => hero.fight(old, hp),
                Fight(hp) => hero.fight(tonight, hp),
                Sets(hp) => hero.dm_sets(hp),
                Restart => hero.shell = reopened(hero.shell, &name),
                Breaks => hero.outside(&timeline, |text| {
                    whole = text.to_owned();
                    [text.as_bytes(), &[0xff]].concat()
                }),
                Mended => hero.outside(&timeline, |_| whole.clone().into_bytes()),
                Conflict => {
                    (hero.shell).update_app(|app| {
                        let edit = |event: &mut crate::timeline::Event| event.title = "Camp".into();
                        app.timeline.edit_event(&rest, edit);
                    });
                    hero.outside(&timeline, |text| {
                        text.replacen("Fight 9", "Ford", 1).into_bytes()
                    });
                    let conflict = |app: &mut crate::Splat| {
                        app.timeline.save();
                        assert!(app.timeline.conflict());
                    };
                    hero.shell.update_app(conflict);
                }
                UseDisk => hero.shell.update_app(|app| app.timeline.use_disk()),
            }
            hero.shell.settle();
        }
    }
    assert_eq!(
        wrong,
        [],
        "the case, the step, the HP, and Party with a fight"
    );
}

#[test]
fn a_rest_taken_back_before_play_can_count_again_after_it() {
    let (mut hero, old) = Hero::in_play("party-rest-undo-after-play");
    hero.fights(old, 9);
    hero.dm_sets(12);
    assert!(hero.shell.update_app(|app| app.sessions.gv_end_play()));
    hero.date(old, "2025-12-01");
    let session = hero.makes_session();
    hero.date(session, "2026-01-01");
    hero.shell.click_through(&[
        "Timeline",
        "Add long rest to Timeline",
        "Start at full HP",
        "Party starts at full HP",
    ]);
    let rest = hero
        .shell
        .read_app(|app| app.timeline_page.selected.clone().unwrap());
    hero.shell
        .click_through(&["Session", "Play session", "End play", "Timeline"]);
    assert_eq!(hero.hp(), 12);
    hero.shell.click("Add Travel");
    hero.shell.type_in("Title", "Ride to the mill");
    hero.shell.press("enter");
    hero.shell.click(&format!("id:timeline-row-{rest}"));
    let undo = |shell: &mut Shell| {
        let action = "Undo change to starting HP";
        if !shell.has_target(action) {
            shell.click("Recent actions");
        }
        shell.click(action);
    };
    undo(&mut hero.shell);
    assert_eq!(hero.hp(), hero.max, "Undo counts the rest after play");
    hero.shell.press("ctrl-shift-z");
    assert_eq!(hero.hp(), 12, "Redo clears the tick");
    undo(&mut hero.shell);
    assert_eq!(hero.hp(), hero.max, "Undo restores it again");
    hero.shell.press("ctrl-s");
    let path = hero
        .shell
        .read_app(|app| app.timeline.path().unwrap().to_owned());
    let file = std::fs::read_to_string(path).unwrap();
    let saved = crate::timeline::parse(&file).unwrap();
    let restored = saved.iter().find(|event| event.id == rest).unwrap();
    assert!(restored.restores && restored.hp_order > 0);
    assert!(saved.iter().any(|event| event.title == "Ride to the mill"));
}

/// A party with the member Nim Tansy, made by hand, and three sessions. The second one shows.
fn nim_and_sessions(name: &str) -> (Shell, uuid::Uuid, [uuid::Uuid; 3]) {
    use crate::sessions::page::FormField;
    let mut shell = party(name);
    shell.new_member("Nim Tansy", "14", "41");
    shell.press("ctrl-s");
    let nim = shell.read_app(|app| app.party.by_hand.members()[0].id);
    let sessions = ["2025-12-30", "2026-01-01", "2026-02-01"].map(|date| {
        let session = shell.update_app(|app| {
            app.sessions.gv_start_new_session().unwrap();
            app.sessions.gv_form_set(FormField::Date, date);
            app.sessions
                .gv_form_create(&app.timeline, app.lookup.index().as_deref());
            app.sessions.gv_selected().unwrap()
        });
        shell.settle();
        session
    });
    (shell, nim, sessions)
}

/// Starts a fight, or opens this saved one, in Setup.
fn open_setup(shell: &mut Shell, saved: Option<&std::path::Path>) {
    shell.update_app(|app| match saved {
        Some(path) => {
            let campaign = app.campaigns.active_campaign().unwrap();
            app.encounters.open_saved_run(path, &campaign);
        }
        None => app.start_fight_with(&crate::world::StartFight {
            name: "Rats".into(),
            creature: None,
            npc: None,
            count: 1,
        }),
    });
    shell.settle();
    let phase = shell.read_app(|app| app.encounters.run().unwrap().state().phase.clone());
    assert!(matches!(phase, crate::encounter_run::Phase::Setup));
}

/// The setup goes to its file, which this gives.
fn close_setup(shell: &mut Shell) -> std::path::PathBuf {
    use crate::encounter_run::Command;
    let path = shell.update_app(|app| {
        let run = app.encounters.run_mut().unwrap();
        for row in 0..run.state().participants.len() {
            run.apply(Command::Initiative(row, Some(10))).unwrap();
        }
        run.save().unwrap();
        let path = run.path().unwrap().to_owned();
        let campaign = app.campaigns.active_campaign().unwrap();
        app.encounters.close_shown_run(&campaign, false);
        path
    });
    shell.settle();
    path
}

/// The row and the HP of the member in the open fight.
fn in_setup(shell: &mut Shell, name: &str) -> (usize, Option<i64>) {
    shell.read_app(|app| {
        let rows = &app.encounters.run().unwrap().state().participants;
        let row = rows.iter().position(|p| p.name == name).unwrap();
        (row, rows[row].hp())
    })
}

/// The app opens again and has read the linked members.
#[track_caller]
fn reopened(shell: Shell, name: &str) -> Shell {
    let mut shell = shell.reopen(name);
    shell.wait_until("the linked members on restart", |root| {
        !root.app.party.reader.loading() && !root.app.party.reader.sheets.is_empty()
    });
    shell
}

fn set_party_hp(shell: &mut Shell, member: uuid::Uuid, hp: i64) {
    shell.update_app(|app| {
        let value = splat_party::party::Health::Hp;
        app.party.set_own(member, value, hp);
        app.party.end_edit();
    });
    shell.settle();
}

/// A setup has the HP that Party shows, in the window and when it opens again. A number that the DM
/// sets in it stays until something newer gives that player HP.
#[test]
fn a_setup_follows_party_until_the_dm_sets_its_hp() {
    use crate::encounter_run::Command;
    let (mut shell, nim, [_, page, _]) = nim_and_sessions("party-setup-follows");
    let hp = |shell: &mut Shell| in_setup(shell, "Nim Tansy").1.unwrap();
    set_party_hp(&mut shell, nim, 12);
    open_setup(&mut shell, None);
    let mut seen = vec![("the DM's number", 12, hp(&mut shell))];
    let saved = close_setup(&mut shell);
    set_party_hp(&mut shell, nim, 13);
    open_setup(&mut shell, Some(&saved));
    seen.push(("a newer number on Party", 13, hp(&mut shell)));
    let rest = rests(&mut shell, page);
    seen.push(("a rest beside the open setup", 41, hp(&mut shell)));
    // The Undo brings back the number of Party, which is none of the DM's.
    let (row, _) = in_setup(&mut shell, "Nim Tansy");
    let in_run = |shell: &mut Shell, act: fn(&mut crate::encounter_run::Run, usize)| {
        shell.update_app(|app| act(app.encounters.run_mut().unwrap(), row));
        shell.settle();
    };
    in_run(&mut shell, |run, row| {
        run.apply(Command::Damage(row, 1)).unwrap();
    });
    in_run(&mut shell, |run, _| run.undo());
    let counts = |shell: &mut Shell, counts: bool| {
        shell.update_app(|app| {
            app.sessions.count_rest(&mut app.timeline, &rest, counts);
        });
        shell.settle();
    };
    counts(&mut shell, false);
    seen.push(("the rest does not count, after an Undo", 13, hp(&mut shell)));
    counts(&mut shell, true);
    close_setup(&mut shell);
    open_setup(&mut shell, Some(&saved));
    seen.push(("that setup opens again", 41, hp(&mut shell)));
    close_setup(&mut shell);
    set_party_hp(&mut shell, nim, 15);
    open_setup(&mut shell, Some(&saved));
    seen.push(("a number on Party after the rest", 15, hp(&mut shell)));
    let (row, _) = in_setup(&mut shell, "Nim Tansy");
    shell.update_app(|app| {
        let run = app.encounters.run_mut().unwrap();
        run.apply(Command::Health(row, Some(20), Some(41))).unwrap();
    });
    shell.settle();
    close_setup(&mut shell);
    // The rest waits, so a number of another member gives it a later order.
    let [(_, other, _), (sheet, _, name)] = shell.read_app(|app| {
        let all = app.party.reader.members.iter();
        let mut sheets = all.filter_map(|member| {
            let sheet = app.party.sheet(&member.id)?.definition.clone();
            Some((member.id.clone(), sheet.splat_id, member.name.clone()))
        });
        std::array::from_fn(|_| sheets.next().unwrap())
    });
    set_party_hp(&mut shell, other, 3);
    open_setup(&mut shell, Some(&saved));
    seen.push(("the DM's number in the setup", 20, hp(&mut shell)));
    shell.capture("party-setup-follows__saved");
    // Party shows the number of a sheet when nothing in Splat gives one.
    counts(&mut shell, false);
    let (row, _) = in_setup(&mut shell, &name);
    shell.update_app(|app| {
        let run = app.encounters.run_mut().unwrap();
        let max = run.rows()[row].max_hp;
        run.apply(Command::Health(row, Some(20), max)).unwrap();
    });
    shell.settle();
    close_setup(&mut shell);
    shell.read_changed(&sheet, |sheet| sheet.initial.hp = 18);
    shell.settle();
    open_setup(&mut shell, Some(&saved));
    let now = in_setup(&mut shell, &name).1.unwrap();
    seen.push(("a newer number of the sheet", 18, now));
    let wrong: Vec<_> = seen.iter().filter(|(_, want, has)| want != has).collect();
    assert_eq!(
        wrong,
        [] as [&(&str, i64, i64); 0],
        "what happened, Party, the setup"
    );
}

/// Party, a saved setup, the setup of a fight that starts without Play, Play and the fight have one
/// number for one session.
#[test]
fn party_setup_and_play_give_one_number() {
    use crate::encounter_run::Command;
    let nim_in = |shell: &mut Shell| in_setup(shell, "Nim Tansy").1;
    let mut wrong = Vec::new();
    for (at, (rest_in, hp)) in [
        ("the same session", 41),
        ("an older one", 41),
        ("an older one that was played", 41),
        ("a newer one", 12),
        (
            "an older one, after a rest of the session and the DM's number",
            12,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let (mut shell, nim, [older, page, newer]) =
            nim_and_sessions(&format!("party-one-number-{at}"));
        if at == 4 {
            rests(&mut shell, page);
        }
        shell.update_app(|app| {
            if rest_in == "an older one that was played" {
                assert!(app.sessions.play_shown(older, &app.timeline).is_ok());
                assert!(app.sessions.gv_end_play());
            }
        });
        set_party_hp(&mut shell, nim, 12);
        assert_eq!(shell.read_app(|app| app.sessions.current()), Some(page));
        let on_page = |shell: &mut Shell| {
            let party = shell.read_app(|app| app.party.glances(&Default::default()));
            let nim = party.iter().find(|one| one.id == nim.to_string());
            nim.unwrap().hp
        };
        assert_eq!(on_page(&mut shell), Some(12), "the DM's number");
        open_setup(&mut shell, None);
        let saved = close_setup(&mut shell);
        rests(&mut shell, [page, older, older, newer, older][at]);
        let before = on_page(&mut shell);
        let [setup, reopened] = [None, Some(&*saved)].map(|saved| {
            open_setup(&mut shell, saved);
            let hp = nim_in(&mut shell);
            close_setup(&mut shell);
            hp
        });
        shell.update_app(|app| assert!(app.sessions.play_shown(page, &app.timeline).is_ok()));
        shell.settle();
        let played = on_page(&mut shell);
        open_setup(&mut shell, Some(&saved));
        shell.update_app(|app| {
            let run = app.encounters.run_mut().unwrap();
            run.apply(Command::Begin).unwrap();
        });
        let fight = nim_in(&mut shell);
        let all = [before, setup, reopened, played, fight];
        if all != [Some(hp); 5] {
            wrong.push((rest_in, hp, all));
        }
    }
    assert_eq!(wrong, [], "Party, setup, saved setup, Play, fight");
}

/// A rule of a common action opens under its name and the page stands still. The DM's own words
/// about a character are a World note, which the first press makes.
#[test]
fn a_rule_and_the_dms_note_about_a_character() {
    let mut shell = signed_in("party-notes", gpui::size(px(1200.), px(800.)));
    shell.expect_index();
    let (id, member, name) = shell.read_app(|app| {
        let party = &app.party;
        let id = party.selected_sheet().unwrap();
        let member = party.sheet(id).unwrap().definition.splat_id;
        let name = party.reader.member_name(id).to_owned();
        (id.to_owned(), member, name)
    });
    // A note of the DM has the title and nothing to do with the character.
    let taken = format!("Notes/{name} notes.md");
    let words = format!("# {name} notes\n\nA list of shops.\n");
    let root = shell.campaign().path;
    std::fs::create_dir_all(root.join("Notes")).unwrap();
    splat_campaign::file_batch::outside::write(root.join(&taken), &words).unwrap();
    shell.reload_index(None);
    let ribbon = shell.expect_unclipped("Party members");
    shell.click("Dash");
    shell.expect_contains("you gain extra movement for the current turn");
    assert!(!shell.has_text(|text| text.contains("Original layout")));
    assert_eq!(
        shell.expect_unclipped("Party members"),
        ribbon,
        "the page stands still"
    );
    shell.expect_unclipped("Dash");
    shell.capture("party-notes__01-dash__1200x800");
    shell.click("Dash");
    assert!(!shell.has_text(|text| text.contains("you gain extra movement")));

    shell.click(&format!("Add notes about {name}"));
    shell.expect_contains(&format!("{name} notes"));
    let note =
        |shell: &mut Shell, member| match shell.read_app(|app| app.lookup.member_note(member)) {
            Some(crate::lookup::card::Destination::Object { path, .. }) => path,
            other => panic!("the note about {name}: {other:?}"),
        };
    let made = note(&mut shell, member);
    assert_ne!(made, taken, "only the title is the same");
    let text = std::fs::read_to_string(root.join(&made)).unwrap();
    assert!(text.contains(&format!("About [[{name}]].")), "{text}");
    shell.capture("party-notes__02-note__1200x800");
    shell.press("ctrl-k escape");
    shell.expect_index();
    shell.click(&format!("Notes about {name}"));
    shell.expect_contains(&format!("{name} notes"));
    assert_eq!(
        note(&mut shell, member),
        made,
        "the second press opens the same note"
    );

    // Another character of the same name has a note of its own.
    shell.press("ctrl-k escape");
    shell.new_member(&name, "15", "41");
    shell.press("ctrl-s");
    shell.expect_index();
    shell.click(&format!("Add notes about {name}"));
    let twin = shell.read_app(|app| app.party.by_hand.members()[0].id);
    let other = note(&mut shell, twin);
    assert!(other != made && other != taken, "{other}");
    assert_eq!(note(&mut shell, member), made);
    let text = std::fs::read_to_string(root.join(&other)).unwrap();
    let index = shell.read_app(|app| app.lookup.index().unwrap());
    let link = index.link_to(index.position(twin).unwrap());
    assert!(text.contains(&format!("About {link}.")), "{text}");
    shell.press("ctrl-k escape");
    shell.click(&format!("id:party-member-{id}"));
    shell.click(&format!("Notes about {name}"));
    shell.expect_contains(&format!("{name} notes 2"));
}

/// Whether a line goes under all the first words of a value.
fn underlined(shell: &mut Shell, value: &str) -> bool {
    let place = shell.expect_unclipped(value);
    let mut texts = shell.texts().into_iter().map(|(_, at)| at);
    let words = texts.find(|at| place.contains(&at.center()));
    let words = words.expect("the words of the value");
    let shot = shell.screenshot();
    let scale = shot.width() as f32 / f32::from(shell.size().width);
    let pixel = |at: gpui::Pixels| (f32::from(at) * scale) as u32;
    let ground = shot.get_pixel(pixel(place.left()), pixel(words.top()))[0];
    let inked = |x, y| shot.get_pixel(x, y)[0].abs_diff(ground) > 40;
    let mut lines = pixel(words.center().y)..pixel(words.bottom() + px(2.));
    let across = pixel(words.left() + px(2.))..pixel(words.right() - px(2.));
    lines.any(|y| across.clone().all(|x| inked(x, y)))
}

/// Between two fights Splat keeps the HP of a character whose sheet cannot change now, and of one
/// made by hand. It stays through a restart, the next fight starts with it, and the sheet can have
/// it later.
#[test]
fn splat_keeps_the_hp_that_no_sheet_can_have() {
    let name = "party-own-hp";
    let mut shell = signed_in(name, gpui::size(px(1200.), px(800.)));
    let connect = |shell: &mut Shell, account| {
        shell.update_app(|app| app.settings.simulate(account));
        shell.settle();
    };
    let conditions = "Change conditions";
    assert!(underlined(&mut shell, conditions));
    connect(&mut shell, crate::settings::Account::NotConnected);
    assert!(!underlined(&mut shell, conditions), "nobody can change it");
    assert!(underlined(&mut shell, "Change HP"), "Splat keeps the HP");
    let (id, linked, sheet, max) = shell.read_app(|app| {
        let party = &app.party;
        let id = party.selected_sheet().unwrap().to_owned();
        let record = party.sheet(&id).unwrap();
        let name = party.reader.member_name(&id).to_owned();
        (id, name, record.initial.hp, record.stat("max_hp").unwrap())
    });
    // Only the sheet can have a condition: its words say so, and a press gives the way there.
    let at = shell.expect_unclipped(conditions).center();
    shell.hint_at(at, "Connect D&D Beyond to change these values.");
    shell.capture("party-own-hp__00-conditions-wait__1200x800");
    shell.click(conditions);
    shell.expect_unclipped("id:party-value-connect");
    shell.press("escape");
    shell.click("Change HP");
    shell.expect_contains("Until you connect, only Splat has these numbers.");
    shell.type_text("-9");
    shell.capture("party-own-hp__01-offline__1200x800");
    shell.press("enter");
    let mine = sheet - 9;
    assert!(shows_hp(&mut shell, &mine.to_string()));
    shell.expect_words(&format!("Set Current HP of {linked} to {mine}."));
    assert!(
        !shell.read_app(|app| app.party.unconfirmed()),
        "nothing waits for the sheet"
    );
    shell.press("ctrl-z");
    assert!(shows_hp(&mut shell, &sheet.to_string()));
    shell.press("ctrl-shift-z");
    assert!(shows_hp(&mut shell, &mine.to_string()));

    shell.new_member("Nim Tansy", "15", "41");
    shell.press("ctrl-s");
    shell.press("ctrl-k");
    shell.expect_contains("HP is the maximum");
    shell.press("escape");
    assert!(shows_hp(&mut shell, "41"));
    shell.click("Change HP");
    shell.type_text("-9");
    shell.capture("party-own-hp__02-by-hand__1200x800");
    shell.press("enter");
    assert!(shows_hp(&mut shell, "32"));
    shell.target_starting("Nim Tansy · ");
    // With no ribbon, the form must show Nim’s own source even if the page status is cut.
    shell.press("ctrl-k");
    shell.expect_unclipped("Change HP");
    let heading = shell.expect_unclipped("party-hand-heading");
    let words = shell.drawn_in(heading);
    assert!(words.contains("HP from the Party page"), "{words}");
    shell.capture("party-own-hp__02a-narrow-form__1200x800");
    shell.press("escape");
    let hp = |shell: &mut Shell| {
        let party = shell.read_app(|app| app.party.glances(&Default::default()));
        let of = |name: &str| party.iter().find(|glance| glance.name == name).unwrap().hp;
        (of(&linked), of("Nim Tansy"))
    };
    assert_eq!(hp(&mut shell), (Some(mine), Some(32)));
    let next = shell.read_app(|app| {
        let member = app.party.sheet(&id).unwrap().definition.splat_id;
        let nim = app.party.by_hand.members()[0].id;
        [(member, Some(mine)), (nim, Some(32))]
    });

    shell = reopened(shell, name);
    assert_eq!(
        hp(&mut shell),
        (Some(mine), Some(32)),
        "a restart keeps them"
    );
    let carried = shell.read_app(|app| {
        let carry = &app.encounters.carry;
        next.map(|(member, _)| (member, carry.hp(member, None).and_then(|([hp, _], _)| hp)))
    });
    assert_eq!(carried, next, "each member has its own number");

    // The sheet can change again: the DM chooses which number both have.
    connect(&mut shell, crate::settings::Account::Connected);
    shell.click("Party");
    shell.click(&format!("id:party-member-{id}"));
    shell.wait_until("the editor of the sheet", sheet_ready);
    shell.update_app(|app| {
        let sheet = serde_json::json!({
            "id": id.parse::<u64>().unwrap(), "canEdit": true,
            "removedHitPoints": max - sheet, "temporaryHitPoints": 5
        });
        app.party.simulate_sheet_read(max, &sheet);
    });
    shell.click("Change HP");
    shell.expect_words(&format!(
        "Only Splat has {mine} HP. The sheet has {sheet} HP."
    ));
    shell.capture("party-own-hp__03-connected__1200x800");
    let removed = |shell: &mut Shell| values(shell, "hp", "removedHitPoints");
    shell.click("Use D&D Beyond’s value");
    shell.expect_no_target("Send Splat’s value", "both have the sheet's number");
    shell.press("escape");
    assert!(shows_hp(&mut shell, &sheet.to_string()));
    shell.press("ctrl-z");
    assert!(shows_hp(&mut shell, &mine.to_string()));
    shell.click_through(&["Change HP", "Send Splat’s value"]);
    assert_eq!(removed(&mut shell), max - mine);
    shell.expect_no_target("Send Splat’s value", "both have the number");
    shell.press("escape");
    // D&D Beyond does not take it. The number stays, and Undo makes it Splat's own again.
    shell.update_app(|app| app.party.simulate_send_error("No reply from this sheet."));
    assert!(shows_hp(&mut shell, &mine.to_string()));
    shell.press("ctrl-z");
    assert_eq!(
        removed(&mut shell),
        max - sheet,
        "nothing waits for the sheet"
    );
    assert!(shows_hp(&mut shell, &mine.to_string()));
    let only = shell.read_app(|app| app.party.splat_only(next[0].0));
    assert!(only, "Splat has the number again");

    // The encounter and the fight have the same number as this page.
    shell.click("Encounters");
    shell.update_and_notify(|root| {
        let active = root.app.campaigns.active_campaign().unwrap();
        let path = "Encounters/Shrine of Cinders.md".to_owned();
        let edit = splat_encounters_ui::encounters::ListAction::Edit(path);
        root.app.encounters.list_act(edit, &active);
    });
    shell.settle();
    let row = shell.read(|root| {
        let app = &root.app;
        let lines = app.encounters.roster_lines(&root.ctx, Some(&app.party));
        let line = lines.into_iter().find(|line| line.name == linked).unwrap();
        let facts = line.facts.iter().map(|fact| fact.0.replace('\u{a0}', " "));
        facts.collect::<Vec<_>>()
    });
    assert!(row.contains(&format!("HP {mine}/{max}")), "{row:?}");
    shell.capture("party-own-hp__04-encounter__1200x800");
    shell.click_through(&["Start fight", "Add Nim Tansy to this fight"]);
    let started = shell.read_run(|run| {
        next.map(|(member, _)| {
            let mut rows = run.rows().iter();
            let row = rows.find(|row| row.definition.id == member);
            (member, row.and_then(|row| row.hp()))
        })
    });
    assert_eq!(started, next, "the fight starts with them");
}

/// One HP less on the open sheet.
fn lose_one(shell: &mut Shell) {
    shell.click_through(&["Change HP", "Decrease Current HP"]);
    shell.press("escape");
}

fn more_temp(shell: &mut Shell) {
    shell.click_through(&["Change HP", "Increase Temporary HP"]);
    shell.press("escape");
}

#[test]
fn keep_a_conflict_and_unsent_sheet_together() {
    use crate::gui::pages::sessions::tests::{new_session_on_page, note_words};
    let name = "party-keep-conflict";
    let mut shell = signed_in(name, gpui::size(px(1200.), px(800.)));
    read_sheet(&mut shell);
    lose_one(&mut shell);
    shell.click_through(&["Combat sync", "Stop sync"]);
    new_session_on_page(&mut shell, "Bridge");
    shell.update_and_notify(|root| root.app.sessions.simulate_conflict());
    let mine = note_words(&mut shell);
    let size = shell.size();
    shell.press("ctrl-q");
    shell.expect_unclipped("id:close-editor-0");
    assert!(shell.click_to_close("Close now"));
    let mut shell = shell.restart_after_close(name, size);
    shell.show_page(Page::Sessions);
    assert_eq!(note_words(&mut shell), mine, "restore the conflict");
    assert!(
        shell.read_app(|app| app.party.unconfirmed()),
        "the sheet is still unsent"
    );
    shell.press("ctrl-q");
    let local = shell.read_app(|app| app.ui_store.draft_path(app.campaigns.active_id()).unwrap());
    splat_campaign::file_batch::outside::write(local, "outside").unwrap();
    assert!(
        !shell.click_to_close("Close now"),
        "refuse a replaced backup with a sheet"
    );
}

/// All three entry points use the same pending values, including when no live
/// sheet can be opened. A review never selects or submits anything by itself.
#[test]
fn party_sheet_review() {
    use crate::rests::Who;
    use crate::settings::Account;
    let name = "party-sheet-review";
    let mut shell = signed_in(name, gpui::size(px(960.), px(1080.)));
    let [(a, first), (b, second), (c, _)] = shell.read_app(|app| {
        [0, 1, 2].map(|at| {
            let m = &app.party.reader.members[at];
            (m.id.clone(), m.name.clone())
        })
    });
    shell.update_app(|app| {
        crate::gui::pages::sessions::tests::play_new_session(app);
        app.sessions.party_bar = Some(true);
    });
    shell.click("Party");
    read_sheet(&mut shell);
    lose_one(&mut shell);
    shell.click("Session");
    shell.click_starting(&format!("{second} · HP "));
    assert_eq!(shell.page(), Page::Party);
    shell.expect_member(&b, "selected member");
    assert!(shell.read_app(|app| app.party.combat().unwrap().values().is_empty()));
    read_sheet(&mut shell);
    more_temp(&mut shell);
    shell.click("Combat sync");
    for name in [&first, &second] {
        shell.expect_words(&crate::combat_sync::unsent(name));
    }
    shell.click_through(&["Stop sync", "DM screen"]);
    for (id, held) in [(&a, true), (&b, true), (&c, false)] {
        let why = shell.update_app(|app| app.rest_blocker(&Who::One(id.clone())));
        assert_eq!(
            why.is_some_and(|why| why.contains("Turn on Combat sync")),
            held
        );
    }
    shell.outside_change(PARTY_TILE);
    shell.expect_unclipped("tile Party");
    shell.press("alt-1 down shift-f10 enter");
    assert_eq!(shell.page(), Page::Party);
    shell.expect_member(&a, "selected member");
    assert_eq!(values(&mut shell, "hp", "removedHitPoints"), 5);
    shell.expect_unclipped(Query::under("party-review", "Unsent sheet changes"));
    let from_session = |shell: &mut Shell| {
        shell.click("Session");
        assert!(shell.read_app(|app| app.party.connected()));
        shell.expect_unclipped(Query::under("rail", "Unsent sheet changes"));
        shell.click("Unsent sheet changes");
        assert_eq!(shell.page(), Page::Party);
        shell.expect_unclipped("Back to the party");
    };
    from_session(&mut shell);
    shell.click(&format!("Discard changes to {first}"));
    shell.expect_no_target(
        &format!("Discard changes to {first}"),
        "only the second waits",
    );
    shell.expect_words("HP: 58/62 HP, 6 temporary HP");
    shell.click(&format!("Undo discard {first}"));
    shell.expect_words("HP: 57/62 HP, 5 temporary HP");
    shell.click("Back to the party");
    shell.press("ctrl-q");
    assert!(shell.has_text(|text| text.contains(&first) && text.contains("HP: 57/62 HP")));
    assert!(shell.has_text(|text| text.contains(&second) && text.contains("6 temporary HP")));
    shell.capture("party-sheet-review__01-close__960x1080");
    let resume = "Turn on Combat sync in Party to review the unsent changes.";
    shell.expect_words(resume);
    shell.click("id:close-editor-1");
    shell.expect_words(resume);
    shell.expect_words("HP: 57/62 HP, 5 temporary HP");
    shell.expect_words("HP: 58/62 HP, 6 temporary HP");
    shell.expect_unclipped(&format!("Open sheet of {second}"));
    shell.capture("party-sheet-review__02-both__960x1080");
    let cached = shell.update_app(|app| app.party.reader.sheets.remove(&b).unwrap());
    shell.expect_words("Choose Refresh party to read this sheet.");
    shell.expect_no_target(&format!("Open sheet of {second}"), "no copy to open");
    shell.expect_unclipped(&format!("Open sheet of {first}"));
    shell.update_app(|app| app.party.take_read(cached));
    shell.click(&format!("Open sheet of {second}"));
    assert!(!shell.read_app(|app| app.party.combat().unwrap().enabled));
    shell.update_app(|app| app.settings.simulate(Account::NotConnected));
    shell.click(Query::under("party-review", "Unsent sheet changes"));
    shell.expect_words("HP: 57/62 HP, 5 temporary HP");
    shell.click(&format!("Discard changes to {first}"));
    shell.click(&format!("Undo discard {first}"));
    // Two sheets with one name show their numbers.
    let campaign = shell.read_app(|app| app.party.selected_owner().unwrap().campaign);
    let twin = |id: &str| format!("{first} · D&D Beyond campaign {campaign} · Character {id}");
    shell.read_changed(&b, |sheet| sheet.definition.splat_name.clone_from(&first));
    shell.expect_unclipped(&format!("Discard changes to {}", twin(&a)));
    shell.capture("party-sheet-review__02-twins__960x1080");
    shell.expect_contains("Connect to D&D Beyond");
    shell.click(&format!("Discard changes to {}", twin(&b)));
    shell.click(&format!("Undo discard {}", twin(&b)));
    shell.read_changed(&b, |sheet| sheet.definition.splat_name.clone_from(&second));
    shell.expect_words("HP: 57/62 HP, 5 temporary HP");
    shell.click("Connect D&D Beyond");
    assert_eq!(shell.page(), Page::Settings);
    // Recover over the same local files with no session. A still needs a
    // choice after permission changes. Its reply cannot end B's edit.
    let mut shell = shell.restart(name, crate::gui::harness::Exit::Crash);
    shell.click("Party");
    assert_eq!(shell.read_app(|app| app.party.pending_sheets().count()), 2);
    shell.click(Query::under("party-review", "Unsent sheet changes"));
    // The row of a new character opens its form over the review.
    shell.click_through(&["Session", "Party", "id:party-add"]);
    shell.type_in("Name", "Taryn");
    shell.click_through(&["Session", "Unsent sheet changes"]);
    shell.expect_words("HP: 57/62 HP, 5 temporary HP");
    shell.open_draft("Taryn · Party");
    shell.expect_unclipped("id:party-hand-discard");
    shell.click("Name");
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("Taryn", "the form is on screen");
    shell.click("id:party-hand-discard");
    shell.click_through(&["Session", "Unsent sheet changes"]);
    assert_eq!(shell.page(), Page::Party);
    // An empty offline cache does not prove a character left the party.
    shell.update_app(|app| app.party.reader.sheets.clear());
    shell.expect_words("HP: 57/62 HP, 5 temporary HP");
    shell.expect_words("HP: 58/62 HP, 6 temporary HP");
    shell.update_app(|app| app.settings.simulate(Account::Connected));
    shell.wait_until("the party is available again", |root| {
        root.app.party.reader.sheets.contains_key(&a)
    });
    shell.click(&format!("Open sheet of {first}"));
    assert!(
        !shell.read_app(|app| app.party.combat_sync()),
        "recovery must keep sync off"
    );
    shell.click("Combat sync");
    assert!(
        shell.read_app(|app| [&a, &b].iter().all(|id| {
            app.party
                .combat_for(id)
                .is_some_and(|sync| sync.enabled && !sync.ready())
        })),
        "both wait for fresh reads"
    );
    shell.update_app(|app| {
        let id = a.parse::<u64>().unwrap();
        app.party.simulate_sheet_read(
            70,
            &serde_json::json!({
                "id":id, "canEdit":false,"removedHitPoints":2,"temporaryHitPoints":1
            }),
        );
    });
    assert_eq!(values(&mut shell, "hp", "removedHitPoints"), 70 - 57);
    assert!(shell.read_app(|app| app.party.combat().unwrap().read_only()));
    shell.click(STATE);
    shell.expect_words("HP conflict");
    shell.expect_words("57 HP, 5 temporary HP");
    shell.expect_words("68/70 HP, 1 temporary HP");
    let card = shell.target_starting(&format!("{first} · Conflict · "));
    assert!(card.ends_with(" · HP from the last full sheet"), "{card}");
    shell.capture("party-sheet-review__04-permission__960x1080");
    let choice = shell.target_starting(&format!("{first} · HP conflict · Use "));
    shell.click(&choice);
    assert_eq!(values(&mut shell, "hp", "removedHitPoints"), 2);
    shell.press("escape");
    assert_eq!(shell.read_app(|app| app.party.pending_sheets().count()), 1);
    shell.click(&format!("id:party-member-{b}"));
    assert!(shell.read_app(|app| app.party.combat().unwrap().enabled));
    shell.click_through(&["Combat sync", "Stop sync"]);
    shell.click(Query::under("party-review", "Unsent sheet changes"));
    shell.click(&format!("Discard changes to {second}"));
    let undo = format!("Undo discard {second}");
    shell.click("Refresh party");
    shell.click(&undo);
    shell.click(Query::under("party-review", "Unsent sheet changes"));
    shell.expect_words("HP: 58/62 HP, 6 temporary HP");
    shell.click(&format!("Discard changes to {second}"));
    shell.expect_unclipped(&undo);
    shell.click_through(&[&format!("id:party-member-{b}"), "Combat sync"]);
    read_sheet(&mut shell);
    lose_one(&mut shell);
    shell.expect_no_target(&undo, "the next edit of the sheet ends it");
    shell.update_app(|app| {
        let reader = &mut app.party.reader;
        reader.simulate_roster(
            reader
                .members
                .iter()
                .filter(|m| m.id != b)
                .cloned()
                .collect(),
        );
    });
    let c = shell.read_app(|app| app.party.reader.members[1].id.clone());
    shell.expect_member(&c, "the neighbour of the member that left");
    from_session(&mut shell);
    shell.expect_contains("no longer in this party");
    shell.click("Back to the party");
    shell.click(Query::under("party-review", "Unsent sheet changes"));
    assert!(!shell.has_target(&format!("Open sheet of {second}")));
    shell.click("Refresh party");
    shell.expect_words("HP: 57/62 HP, 5 temporary HP");
    shell.capture("party-sheet-review__05-removed__960x1080");
    shell.expect_contains("no longer in this party");
    shell.click(&format!("Discard changes to {second}"));
    assert!(!shell.read_app(|app| app.party.unconfirmed()));
    shell.expect_no_target(
        "Unsent sheet changes",
        "the final discard clears both links",
    );
    shell.expect_words(&format!("Discarded unsent sheet changes for “{second}”."));
}

#[test]
fn party_sheet_campaigns() {
    use crate::fixtures::{CAMPAIGN, QUIET_CAMPAIGN, REMOTE_CAMPAIGN};
    let name = "party-sheet-campaigns";
    let mut shell = signed_in(name, gpui::size(px(960.), px(1080.)));
    let (id, record, other) = shell.read_app(|app| {
        let id = app.party.selected_sheet().unwrap().to_owned();
        let other = app
            .campaigns
            .all()
            .iter()
            .find(|c| c.name == QUIET_CAMPAIGN)
            .unwrap()
            .id;
        (id.clone(), app.party.sheet(&id).unwrap().clone(), other)
    });
    read_sheet(&mut shell);
    lose_one(&mut shell);
    // The same remote character can move to a second local campaign.
    // Leave the first with no link and switch before its next timer.
    shell.update_app(|app| app.campaigns.link(None).unwrap());
    shell.click(Query::under("party-review", "Unsent sheet changes"));
    shell.expect_words("HP: 57/62 HP, 5 temporary HP");
    shell.expect_words("Link the original D&D Beyond campaign to compare these values.");
    shell.expect_unclipped("Open Link and folder");
    shell.capture("party-sheet-campaigns__01-unlinked__960x1080");
    let cache = crate::hermetic::character_cache().unwrap();
    cache.save(other, &record).unwrap();
    cache
        .save_roster(other, REMOTE_CAMPAIGN, std::slice::from_ref(&id))
        .unwrap();
    shell.click_through(&["id:active-campaign", QUIET_CAMPAIGN]);
    shell.update_app(|app| app.campaigns.link(Some(REMOTE_CAMPAIGN.into())).unwrap());
    shell.wait_until("same character in a different local campaign", sheet_ready);
    shell.expect_member(&id, "the same character");
    assert!(!shell.read_app(|app| app.party.unconfirmed()));
    read_sheet(&mut shell);
    more_temp(&mut shell);
    shell.click_through(&["id:active-campaign", CAMPAIGN]);
    shell.click(Query::under("party-review", "Unsent sheet changes"));
    shell.expect_words("HP: 57/62 HP, 5 temporary HP");
    assert!(!shell.shows_text("HP: 58/62 HP, 6 temporary HP"));
    shell.click_through(&["id:active-campaign", QUIET_CAMPAIGN]);
    shell.click(Query::under("party-review", "Unsent sheet changes"));
    shell.expect_words("HP: 58/62 HP, 6 temporary HP");
    assert!(!shell.shows_text("HP: 57/62 HP, 5 temporary HP"));
    shell.capture("party-sheet-campaigns__02-returned__960x1080");
    shell.press("ctrl-q");
    assert!(shell.click_to_close("Close now"));
}

/// The sheet's numbers roll: an ability's modifier, a save and a skill ask for their roll,
/// which the frame logic makes a preview away from the run.
#[test]
fn sheet_numbers_roll() {
    use crate::gui::kit::probe;
    let mut shell = party("party-rolls");
    let [check, bonus] = shell.read_app(|app| {
        let sheet = app
            .party
            .sheet(app.party.selected_sheet().unwrap())
            .unwrap();
        ["strength_modifier", "skill_survival"].map(|name| sheet.stat(name).unwrap())
    });
    let number = format!("Strength {}", crate::design::signed(check));
    let score = shell.expect_unclipped("party-score-strength");
    shell.right_click(&number);
    shell.expect_unclipped("Roll with advantage");
    shell.press("escape");
    shell.expect_no_target("Roll result", "closing the mode menu keeps the dice still");
    shell.click_at(score.center());
    expect_answer(&mut shell, "Brannoch Vale: Strength check", check);
    shell.expect_words("Dwarf · Fighter · Level 6");
    shell.capture("party-rolls__02-check__1200x800");
    let skill = format!("Survival {}", crate::design::signed(bonus));
    // Another member rolls in Lookup: the answer names them, and it leaves the sheet of the page.
    shell.press("ctrl-k");
    shell.expect_index();
    read(&mut shell, "Sable Harrowgate");
    let prepared = |shell: &mut Shell| {
        shell.read(|root| {
            let sheets = &root.app.party.reader.sheets;
            let sheets = sheets
                .values()
                .map(|sheet| super::sheet::entries(root, sheet, 2));
            sheets.collect::<Vec<_>>()
        })
    };
    let first = prepared(&mut shell);
    shell.update(|_, _, cx| cx.notify());
    let again = prepared(&mut shell);
    let mut pairs = first.iter().zip(&again);
    assert!(first.len() > 1 && pairs.all(|(a, b)| std::sync::Arc::ptr_eq(a, b)));
    let arcana = shell.read_app(|app| {
        let mut sheets = app.party.reader.sheets.values();
        let sable = sheets.find(|sheet| sheet.definition.splat_name == "Sable Harrowgate");
        sable.unwrap().stat("skill_arcana").unwrap()
    });
    let number = format!("Arcana {}", crate::design::signed(arcana));
    shell.click(&number);
    expect_answer(&mut shell, "Sable Harrowgate: Arcana", arcana);
    shell.capture("party-rolls__04-lookup__1200x800");
    shell.press("escape");
    shell.click("World");
    assert!(shell.read_app(|app| app.number_preview().is_none()));
    // A refresh can put another member under an open menu, even with the same
    // name, label and bonus. A later read can change the roll on that same sheet.
    shell.click("Party");
    shell.wait_until("back on the first sheet", sheet_ready);
    let (member, another) = shell.read_app(|app| {
        let roster = &app.party.reader.members;
        (roster[0].id.clone(), roster[1].id.clone())
    });
    shell.expect_member(&member, "the roll starts with Brannoch");
    let strength = format!("Strength {}", crate::design::signed(check));
    let set_check = |sheet: &mut EntitySnapshot, value| {
        sheet.definition.splat_name = "Brannoch Vale".into();
        sheet
            .definition
            .splat_stats
            .get_mut("strength_modifier")
            .unwrap()
            .value = value;
    };
    shell.read_changed(&another, |sheet| set_check(sheet, check));
    shell.right_click(&strength);
    shell.expect_unclipped("Roll with advantage");
    shell.update_app(|app| {
        let reader = &mut app.party.reader;
        reader.simulate_roster(vec![reader.members[1].clone()]);
    });
    shell.wait_until("the next member", sheet_ready);
    shell.expect_member(&another, "the first member left the party");
    shell.expect_unclipped(&strength);
    shell.expect_no_target(
        "Roll with advantage",
        "the menu belonged to the first sheet",
    );
    assert!(shell.read_app(|app| app.number_preview().is_none()));

    shell.right_click(&strength);
    shell.expect_unclipped("Roll with advantage");
    shell.read_changed(&another, |sheet| set_check(sheet, check + 1));
    let changed = format!("Strength {}", crate::design::signed(check + 1));
    shell.expect_unclipped(&changed);
    shell.expect_no_target("Roll with advantage", "the roll changed on the same sheet");
    assert!(shell.read_app(|app| app.number_preview().is_none()));
    shell.right_click(&changed);
    shell.update_and_notify(|_| {});
    shell.expect_unclipped("Roll with advantage");
    shell.click("Roll");
    expect_answer(&mut shell, "Brannoch Vale: Strength check", check + 1);
    // On a short screen the keyboard must reveal the last skill, including its focus ring.
    let mut shell = Shell::sized("party-rolls", Seed::Campaign, 960.0, 640.0);
    shell.click("Party");
    shell.wait_until("the first sheet", sheet_ready);
    let (bounds, view) = (0..60)
        .find_map(|_| {
            shell.press("tab");
            probe::focused().filter(|(focus, _)| Some(*focus) == probe::find(&skill))
        })
        .expect("Tab reaches Survival");
    assert_eq!(bounds.intersect(&view), bounds, "Tab shows the whole roll");
    shell.screen_reader();
    shell.capture("party-rolls__04-skill-hint__960x640");
    let mode = "Right-click or press Shift+F10 for advantage or disadvantage.";
    let roll = format!("Brannoch Vale · Roll 1d20 + {bonus}: Survival.");
    shell.expect_accessible_focus(&roll);
    let button = shell.accessible("Button", &roll);
    let description = button["description"].as_str().expect("the menu command");
    assert!(description.ends_with(mode));
    assert_eq!(description.matches("Shift+F10").count(), 1);
    assert!(!description.contains("Roll 1d20"));
    assert!(shell.has_text(|text| text.ends_with(mode) && text.matches("Shift+F10").count() == 1));
    shell.press("shift-f10");
    shell.expect_unclipped("Roll with disadvantage");
    shell.capture("party-rolls__04-skill-menu__960x640");
    shell.press("escape");
    shell.expect_focus(&skill);
    shell.press("enter");
    expect_answer(&mut shell, "Brannoch Vale: Survival", bonus);
    shell.capture("party-rolls__03-skill__960x640");
    assert_eq!(probe::focused().map(|(at, _)| at), Some(bounds));
    shell.expect_focus(&skill);
    let first = shell.read_app(|app| app.number_preview().unwrap().clone());
    shell.press("enter");
    assert!(shell.read_app(|app| !std::sync::Arc::ptr_eq(&first, app.number_preview().unwrap())));
    expect_answer(&mut shell, "Brannoch Vale: Survival", bonus);
    shell.expect_focus(&skill);
    assert_eq!(shell.expect_unclipped(&skill), bounds);
}

/// The party bar on the Session page during the fixture's fight. The fight's HP and conditions
/// show in the bar, the list and the sheet, and leave them with the fight.
#[test]
fn the_party_shows_the_fights_values_until_it_ends() {
    let mut shell = party("party-bar-crowded");
    shell.new_member("Brenna", "14", "26");
    shell.click("Guest");
    shell.press("ctrl-s");
    shell.settle();
    crowded_fight(&mut shell);
    shell.capture("party-bar-crowded__01-three-bloodied__1200x800");
    shell.update_app(|app| {
        use crate::encounter_run::Command;
        let guest = app.party.by_hand.members()[0].id;
        app.encounters.run_reads(Default::default());
        let run = app.encounters.run_mut().unwrap();
        run.type_in(&guest.to_string(), crate::encounter_run::Field::Total, "12");
        run.member_joins(guest, &Default::default());
        let [brannoch, iselle, brenna] =
            ["Brannoch Vale", "Iselle Marrowind", "Brenna"].map(|name| index_in(run, name));
        run.run_command(Command::TempHp(brannoch, 0));
        run.run_command(Command::Condition(iselle, "Prone".into()));
        run.fixture_state().participants[brenna].armor_class = Some(16);
        run.fixture_state().participants[iselle].armor_class = Some(21);
        run.run_command(Command::Condition(brenna, "Dazed".into()));
        run.run_command(Command::Health(brenna, Some(17), Some(24)));
        let mut sheet = app.party.sheet("9100002").unwrap().clone();
        sheet.initial.conditions = vec![serde_json::json!({"name": "Frightened"})];
        app.party.take_read(sheet);
    });
    shell.click_starting("Iselle Marrowind · HP ");
    let card = shell.target_starting("Iselle Marrowind · ");
    assert!(
        card.contains("Fight: Prone") && card.contains("Sheet: Frightened"),
        "{card}"
    );
    assert!(card.contains("HP 19/38"), "Iselle has fight HP: {card}");
    assert!(card.contains("AC 21"), "{card}");
    let brannoch = shell.target_starting("Brannoch Vale · ");
    assert!(
        !brannoch.contains("Temp HP"),
        "cleared fight HP must not return from the sheet"
    );
    shell.expect_words("Offline · 3 h ago · Sync paused · HP from the open fight");
    assert!(
        !shell.shows_text("HP from the open fight"),
        "no card repeats the source of them all"
    );
    shell.expect_words("Wizard 6");
    shell.expect_words("Spell slots: not read from the sheet");
    shell.capture("party-bar-crowded__02-open-sheet__1200x800");
    // Without sync the read sheet keeps its HP. The fight's 0 HP must bring the saves.
    use crate::encounter_run::Command;
    let of_iselle = |shell: &mut Shell, command: fn(usize) -> Command| {
        shell.update_app(|app| {
            let run = app.encounters.run_mut().unwrap();
            let at = index_in(run, "Iselle Marrowind");
            run.run_command(command(at));
        });
        let mut words = shell.visible_words();
        let saves = words.find(|words| words.starts_with("Death saves: "));
        saves.map(|words| words.replace('\u{a0}', " "))
    };
    let down = of_iselle(&mut shell, |at| Command::Health(at, Some(0), Some(38)));
    let none_marked = "Death saves: Successes 0 · Failures 0";
    assert_eq!(down.as_deref(), Some(none_marked));
    let marked = of_iselle(&mut shell, |at| Command::DeathSaves(at, 1, 2));
    let one = "Death saves: Successes 1 · Failures 2";
    assert_eq!(marked.as_deref(), Some(one));
    shell.capture("party-bar-crowded__03-at-zero__1200x800");
    let back = of_iselle(&mut shell, |at| Command::Health(at, Some(19), Some(38)));
    assert_eq!(back, None, "HP above 0 ends them");
    // Lookup has the same HP and conditions of the fight, from the same place. The DM's own notes
    // follow the sheet.
    shell.show_page(Page::Sessions);
    shell.press("ctrl-k");
    shell.expect_index();
    let note = shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        let mut items = index.items.iter();
        let iselle = items.find(|item| item.entry.name == "Iselle Marrowind");
        iselle.unwrap().entry.path.clone()
    });
    let note = shell.campaign().path.join(note);
    let copy = std::fs::read_to_string(&note).unwrap();
    let copy = copy + "\nIselle owes the smith.\n";
    splat_campaign::file_batch::outside::write(&note, copy.as_bytes()).unwrap();
    shell.reload_index(None);
    read(&mut shell, "Iselle Marrowind");
    let shows = |shell: &mut Shell, words: &str| {
        let line = shell.expect_bounds("Sheet comparisons", "the member's numbers");
        let inside = |text: &str, at: gpui::Bounds<_>| text == words && line.contains(&at.center());
        shell.unique_text(inside).is_some()
    };
    assert!(shows(&mut shell, "19"), "the fight's HP");
    assert!(shows(&mut shell, "AC 21"), "the fight's AC");
    shell.expect_words("HP from the open fight · Sheet last read 3 h ago");
    shell.expect_words("Fight: Prone");
    shell.expect_words("Sheet: Frightened");
    shell.capture("party-bar-crowded__03-lookup__1200x800");
    // The fight goes on while Lookup is open.
    shell.update_app(|app| {
        let run = app.encounters.run_mut().unwrap();
        let iselle = index_in(run, "Iselle Marrowind");
        run.run_command(crate::encounter_run::Command::Health(
            iselle,
            Some(7),
            Some(38),
        ));
        app.party.choose("9100001".into());
    });
    assert!(shows(&mut shell, "7"), "the HP follows the fight");
    shell.press("ctrl-f");
    shell.type_text("owes the smith");
    shell.expect_contains("Iselle owes the smith.");
    shell.press("escape");
    // The search has no HP of a copy.
    shell.press("ctrl-k");
    shell.type_text("temporary hp");
    assert!(!shell.has_text(|words| words.contains("temporary HP: ")));
    // The DM changes the copy itself: the search finds the words, and the reader shows the whole
    // file, says that its numbers are old, and adds no second block of its own.
    let edited = copy.replacen("HP: 27;", "HP: 27 before Emberfall;", 1);
    assert_ne!(edited, copy);
    splat_campaign::file_batch::outside::write(&note, edited.as_bytes()).unwrap();
    shell.reload_index(None);
    let line = "Level 6 Elf · Wizard. HP: 27 before Emberfall; temporary HP: 0.";
    shell.press("ctrl-k ctrl-a");
    shell.type_text("before emberfall");
    shell.expect_contains(line);
    read(&mut shell, "Iselle Marrowind");
    shell.press("ctrl-f");
    shell.type_text("before emberfall");
    let words = shell.unique_text(|text, _| text == line);
    let at = words.expect("the words of the DM").1.center();
    shell.expect_words(
        "The numbers below are from the last save of this note. Now: HP 7/38 · Bloodied · from the open fight.",
    );
    shell.expect_words("Modifier");
    assert!(!shell.shows_text("STR"), "the file has its own table");
    shell.capture("party-bar-crowded__04-edited-copy__1200x800");
    shell.press("escape");
    let up = gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(9000.)));
    shell.scroll(at, up, Default::default());
    shell.expect_words("HP from the open fight · Sheet last read 3 h ago");
    shell.click("Open in Party");
    assert_eq!(shell.page(), Page::Party);
    shell.expect_member("9100002", "the member that Lookup showed");
    assert!(!shell.read_app(|app| app.lookup.open));
    // Only a character made by hand has commands that change it.
    let card = shell.target_starting("Iselle Marrowind · ");
    shell.expect_no_target(&format!("More actions for {card}"), "nothing to choose");
    shell.right_click(&card);
    shell.capture("party-bar-crowded__05-linked-menu__1200x800");
    shell.expect_words(
        "Remove this character from the D&D Beyond campaign, then refresh the party.",
    );
    shell.click("Open on D&D Beyond");
    shell.expect_no_target("Copy sheet details", "the menu closes");
    shell.right_click(&card);
    shell.click("Copy sheet details");
    let details = shell.clipboard_text().unwrap();
    assert!(details.contains("Character check:"), "{details}");
    shell.expect_copied_on(&card);
    shell.expect_no_target("Find a party member", "every card is in view");
    // Beside Lookup no card is in view. Find a member by a condition of the fight.
    shell.press("ctrl-k");
    shell.click("Find a party member");
    shell.type_in("Find a character, class or condition", "dazed");
    shell.press("down enter");
    shell.expect_words("Made by hand");
    shell.press("ctrl-k escape");
    let brenna = shell.target_starting("Brenna · Guest · ");
    shell.expect_unclipped(&format!("More actions for {brenna}"));
    assert!(
        brenna.contains("HP 17/24") && brenna.contains("the open fight"),
        "{brenna}"
    );
    assert!(brenna.contains("AC 16"), "{brenna}");
    shell.expect_contains("In this fight: AC 16");
    shell.capture("party-guest__fight__1200x800");
    // Before Enter, the row and its accessible name follow changes under the same query.
    shell.press("ctrl-k");
    shell.expect_index();
    shell.replace_in(crate::lookup::SEARCH_NAME, "Brenna");
    shell.press("down");
    let result = |shell: &mut Shell, stats: &str| {
        shell.settle();
        assert!(shell.read_app(|app| app.lookup.results_shown()));
        let row = shell.target_starting("Brenna · ");
        assert!(row.contains(stats), "{row}");
        let area = shell.expect_unclipped(&row);
        assert!(shell.drawn_in(area).contains(stats), "{stats}");
    };
    let before = "Fight AC 16 · HP 17/24";
    result(&mut shell, before);
    shell.capture("party-guest__lookup-result__1200x800");
    shell.update_app(|app| {
        let run = app.encounters.run_mut().unwrap();
        let brenna = index_in(run, "Brenna");
        run.run_command(Command::Health(brenna, Some(9), Some(24)));
    });
    result(&mut shell, "Fight AC 16 · HP 9/24");
    shell.update_app(|app| app.encounters.run_mut().unwrap().undo());
    result(&mut shell, before);
    shell.update_app(|app| {
        app.encounters
            .run_mut()
            .unwrap()
            .run_command(crate::encounter_run::Command::End("Victory".into()));
    });
    result(&mut shell, "AC 14 · HP 26/26");
    shell.press("escape");
    assert!(shell.target_starting("Brenna · Guest · ").contains("AC 14"));
    let card = shell.target_starting("Iselle Marrowind · ");
    assert!(!card.contains("AC 21"));
    assert!(
        !card.contains("Fight:") && card.contains("Sheet: Frightened"),
        "{card}"
    );
    assert!(
        !card.contains("the open fight"),
        "ending the fight retires the fight source"
    );
    shell.press("ctrl-k");
    read(&mut shell, "Iselle Marrowind");
    shell.expect_words("HP from the sheet · Sheet last read 3 h ago");
    assert!(
        shows(&mut shell, "27"),
        "the fight's HP goes with the fight"
    );
    // A later correction in Party can replace just the temporary HP in the open reader.
    shell.update_app(|app| {
        let member = app.party.sheet("9100002").unwrap().definition.splat_id;
        app.party
            .set_own(member, splat_party::party::Health::Temp, 5);
        app.party.end_edit();
    });
    shell.settle();
    shell.expect_words(
        "HP from the sheet · Temp HP 5 from the Party page · Sheet last read 3 h ago",
    );
    shell.capture("party-guest__lookup-split-hp__1200x800");
}
/// Asks Find in Lookup for these words. The first match is the current one.
fn finds(shell: &mut Shell, words: &str) -> bool {
    let find = shell.read(|root| root.pages.lookup.jump.find.clone());
    shell.finds(&find, words)
}

fn reader_scroll(shell: &mut Shell) -> gpui::ScrollHandle {
    shell.update(|root, _, _| {
        let id = root.app.lookup.current_id().expect("an open entry");
        root.pages.lookup.jump.scroll(id)
    })
}

/// Each text that the open reader draws, from its top to its end.
fn reader_texts(shell: &mut Shell) -> std::collections::BTreeSet<String> {
    // The buttons of the panel are not words of the character.
    const BUTTONS: [&str; 2] = ["Open in Party", "Pin…"];
    let scroll = reader_scroll(shell);
    let (mut texts, mut top) = (std::collections::BTreeSet::new(), px(0.));
    loop {
        scroll.set_offset(gpui::point(px(0.), -top));
        shell.update(|_, _, cx| cx.notify());
        shell.settle();
        let view = scroll.bounds();
        let here = shell.texts().into_iter();
        let here = here.filter(|(_, at)| view.contains(&at.center()));
        texts.extend(here.map(|(words, _)| words));
        let end = scroll.max_offset().y;
        if top >= end {
            break;
        }
        top = (top + view.size.height / 2.).min(end);
    }
    texts.retain(|words| !BUTTONS.contains(&&**words));
    texts
}

fn not_found(shell: &mut Shell, texts: &std::collections::BTreeSet<String>) -> Vec<String> {
    let scroll = reader_scroll(shell);
    let find = shell.read(|root| root.pages.lookup.jump.find.clone());
    shell.not_found(&find, &scroll, texts)
}

/// Find has each text that a member's reader draws, with its folds open and closed. It opens the
/// fold that has the match, and the fold closes with Find or when the DM closes it.
#[test]
fn find_knows_every_word_of_a_member() {
    let mut shell = Shell::sized("party-find", Seed::Campaign, 960., 640.);
    shell.wait_until("the sheet", |root| {
        root.app.party.sheet("9100002").is_some()
    });
    shell.read_changed("9100002", |wizard| {
        wizard.initial.conditions = vec![serde_json::json!({"name": "Frightened"})];
        add_cantrip(wizard);
        let spells = wizard.source.raw["spells"]["class"].as_array_mut().unwrap();
        let ash = &mut spells.last_mut().unwrap()["definition"]["description"];
        // Longer than the pane, with the last words behind a link.
        let more = "<p>The ash turns in the wind.</p>".repeat(30);
        let link = "<p>Call <a href=\"https://example.org/pack\">the wolf</a> to help.</p>";
        *ash = format!("{}{more}{link}", ash.as_str().unwrap()).into();
        let long = "Someone in most towns remembers you. ".repeat(12);
        let long = format!("<p>{long}</p><p>They ask a favor.</p>");
        wizard.source.raw["background"]["definition"]["featureDescription"] = long.into();
    });
    shell.click("Party");
    shell.new_member("Ana Brightwater", "16", "28");
    for (field, words) in [
        ("Level", "3"),
        ("Class", "Fighter"),
        ("Initiative modifier", "+2"),
    ] {
        shell.replace_in(Query::under("party-hand-scroll:new", field), words);
    }
    shell.press("ctrl-s");
    let ana = shell.campaign().path.join("Characters/Ana Brightwater.md");
    let note = std::fs::read_to_string(&ana).unwrap() + "\nAna owes **the ferryman** a coin.\n";
    splat_campaign::file_batch::outside::write(&ana, note.as_bytes()).unwrap();
    shell.reload_index(None);
    shell.show_page(Page::Encounters);
    shell.press("ctrl-k");
    shell.expect_index();

    const SECTIONS: [&str; 2] = ["Automatic and manual rules", "File and source"];
    for (name, folds, some) in [
        (
            "Iselle Marrowind",
            &["Equipped Quarterstaff", "Fire Bolt", "Ash Veil"][..],
            &[
                "Sheet: Frightened",
                "They ask a favor.",
                "Call the wolf to help.",
            ][..],
        ),
        (
            "Ana Brightwater",
            &[],
            &["Fighter · Level 3", "Ana owes the ferryman a coin."],
        ),
    ] {
        read(&mut shell, name);
        let folds: Vec<_> = folds.iter().chain(&SECTIONS).collect();
        for fold in &folds {
            shell.click(**fold);
        }
        let texts = reader_texts(&mut shell);
        for words in some {
            assert!(texts.contains(*words), "{words} among {texts:?}");
        }
        // The name stands over the text that scrolls. Find marks it there.
        assert!(!texts.contains(name), "{name} among {texts:?}");
        assert!(finds(&mut shell, name));
        assert_eq!(shell.marks_miss(name), None);
        assert_eq!(not_found(&mut shell, &texts), Vec::<String>::new(), "open");
        // A mark over the first word of a line or of the title is not a mark over all of it.
        for words in some
            .iter()
            .filter(|words| words.contains(" · "))
            .chain([&name])
        {
            assert!(finds(&mut shell, words.split(' ').next().unwrap()));
            let missed = shell.marks_miss(words).unwrap_or_default();
            assert!(missed.contains("are not over"), "{words}: {missed:?}");
        }
        shell.press("escape");
        for fold in &folds {
            shell.click(**fold);
        }
        let closed = reader_texts(&mut shell);
        let hidden: Vec<_> = texts.difference(&closed).collect();
        assert!(hidden.len() >= folds.len(), "closed: {hidden:?}");
        assert_eq!(
            not_found(&mut shell, &texts),
            Vec::<String>::new(),
            "closed"
        );
        shell.press("escape");
        assert_eq!(
            reader_texts(&mut shell),
            closed,
            "the folds close with Find"
        );
        assert_eq!(quiet_frame(&mut shell, name), Ok(()));
        assert!(finds(&mut shell, name));
        assert_eq!(quiet_frame(&mut shell, name), Ok(()), "with Find");
        shell.press("escape");
    }

    // New words behind a closed fold are read when the fold opens, not before.
    read(&mut shell, "Iselle Marrowind");
    let read_words = || {
        use splat::content::work::{EntryWork, entry_work_done};
        entry_work_done()[EntryWork::Text as usize]
    };
    let before = read_words();
    shell.read_changed("9100002", |sheet| {
        let mut items = sheet.inventory.iter_mut();
        let staff = items.find(|item| item.name == "Quarterstaff").unwrap();
        staff.definition["description"] = "<p>A pale knot marks the grip.</p>".into();
    });
    shell.settle();
    shell.expect_target("Equipped Quarterstaff", "the fold is there");
    assert_eq!(read_words(), before, "a closed fold reads no words");
    shell.click("Equipped Quarterstaff");
    shell.expect_words("A pale knot marks the grip.");
    assert_eq!(read_words(), before + 1, "an open fold reads them once");
    shell.click("Equipped Quarterstaff");
    shell.read_changed("9100002", |sheet| {
        let mut items = sheet.inventory.iter_mut();
        let staff = items.find(|item| item.name == "Quarterstaff").unwrap();
        staff.definition["description"] = "Versatile (1d8). Topple mastery.".into();
    });

    assert!(finds(&mut shell, "the wolf to help"));
    shell.expect_unclipped("Current match");
    shell.capture("party-find__01-in-a-long-spell__960x640");
    assert!(!finds(&mut shell, "example.org"), "a hidden target");
    shell.press("escape");
    for (words, fold, open) in [
        (
            "topple",
            "Equipped Quarterstaff",
            "Versatile (1d8). Topple mastery.",
        ),
        ("mote of fire", "Fire Bolt", "Close Fire Bolt"),
        ("grey ash", "Ash Veil", "Close Ash Veil"),
    ] {
        let shown = |shell: &mut Shell| shell.has_target(open) || shell.shows_text(open);
        assert!(!shown(&mut shell), "{fold} is closed");
        shell.press("ctrl-f");
        shell.type_text(words);
        shell.expect_unclipped("Current match");
        shell.press("escape");
        assert!(!shown(&mut shell), "{fold} closes with Find");
        shell.press("ctrl-f");
        shell.click(fold);
        assert!(!shown(&mut shell), "a press closes {fold}");
        shell.press("ctrl-f escape");
    }

    // Equal words in two spells: each press goes to the next ones, and only their spell is open.
    assert!(finds(&mut shell, "within range"));
    let scroll = reader_scroll(&mut shell);
    let find = shell.read(|root| root.pages.lookup.jump.find.clone());
    let seen = |shell: &mut Shell| {
        let found = shell.current_match().expect("a match");
        assert!(scroll.bounds().intersect(&found) == found, "{found:?}");
        let open = ["Close Mage Hand", "Close Ash Veil"].map(|close| shell.has_target(close));
        (find.current(), open)
    };
    let mut there = vec![seen(&mut shell)];
    loop {
        shell.press("enter");
        let now = seen(&mut shell);
        if now == there[0] {
            break;
        }
        there.push(now);
    }
    for open in [[true, false], [false, true]] {
        let here = there.iter().filter(|(_, now)| *now == open);
        assert_eq!(here.count(), 1, "{there:?}");
    }
    let mut back: Vec<_> = there
        .iter()
        .map(|_| {
            shell.press("shift-enter");
            seen(&mut shell)
        })
        .collect();
    back.reverse();
    assert_eq!(back, there);
}
/// The fixture's saved run open with three of five players Bloodied and two with temporary HP,
/// then the Session page with the party bar shown and its fight's hold made.
fn crowded_fight(shell: &mut Shell) {
    shell.update(|root, _, cx| {
        resume_saved(&mut root.app, crate::fixtures::RUN);
        root.app.sessions.party_bar = Some(true);
        // Kestrel is already Bloodied. Two more make three of five; two keep temporary HP.
        let run = root.app.encounters.run_mut().expect("the run");
        for (name, damage) in [("Iselle Marrowind", 8), ("Oren Thistlewick", 23)] {
            let at = index_in(run, name);
            let p = &run.state().participants[at];
            let (hp, max) = (p.hp().map(|hp| hp - damage), p.max_hp);
            run.run_command(crate::encounter_run::Command::Health(at, hp, max));
        }
        root.show_page(Page::Run, cx);
    });
    shell.click("Session");
    shell.expect_bounds("party-bar-items", "the party bar shows");
}

/// A character that joins the party after the DM prepared a fight: the list counts them, and the
/// setup names them with the one step that brings them in.
#[test]
fn a_new_character_and_the_prepared_fights() {
    const NIM: &str = "Nim Tansy is not in this fight.";
    let mut shell = party("party-new-in-fight");
    shell.new_member("Nim Tansy", "15", "41");
    shell.press("ctrl-s");
    shell.click("Encounters");
    shell.expect_contains("5 of 6 party");
    shell.capture("party-new-in-fight__01-list__1200x800");
    shell.click("Start fight for Shrine of Cinders");
    shell.expect_words(NIM);
    for (width, height) in [(960., 640.), (1200., 800.)] {
        shell.resize(width, height);
        shell.expect_unclipped("Add Nim Tansy to this fight");
        shell.capture_step("party-new-in-fight__02-setup");
    }
    shell.click("Add Nim Tansy to this fight");
    assert!(!shell.shows_text(NIM));
    let rows = |shell: &mut Shell| {
        shell.read_app(|app| {
            let rows = app.encounters.run().unwrap().rows().iter();
            let rows = rows.filter(|p| p.name == "Nim Tansy");
            rows.map(|p| p.initiative).collect::<Vec<_>>()
        })
    };
    assert_eq!(rows(&mut shell), [None], "the player says the initiative");
}

#[test]
fn setup_add_checks_every_missing_member_and_undo_takes_them_back_together() {
    use crate::encounter_run::{Field, Run};
    let mut shell = party("party-add-together");
    let names = ["Ana Hand", "Bex Hand"];
    for name in names {
        shell.new_member(name, "15", "22");
        shell.press("ctrl-s");
    }
    shell.click_through(&["Encounters", "Start fight for Shrine of Cinders"]);
    let add = "Add Ana Hand and Bex Hand to this fight";
    shell.expect_unclipped(add);
    let first = shell.read_run(Run::participant_count);
    let steps = shell.read_run(Run::step_count);
    let path = shell.read_run(|run| run.path().unwrap().to_owned());
    let before = std::fs::read(&path).unwrap();
    shell.press("ctrl-g escape");
    let field = |name| format!("Initiative total for {name}");
    for (bad, totals) in [(0, ["x", "12"]), (1, ["15", "x"])] {
        for (name, total) in names.into_iter().zip(totals) {
            shell.replace_in(&field(name), total);
        }
        shell.click(add);
        assert_eq!(
            shell.read_run(Run::participant_count),
            first,
            "no partial add"
        );
        assert_eq!(shell.read_run(Run::step_count), steps);
        assert_eq!(std::fs::read(&path).unwrap(), before);
        shell.expect_contains(&format!(
            "Initiative for {}: Enter a whole number",
            names[bad]
        ));
        shell.read_run(|run| {
            let missing = run.members_to_join();
            assert_eq!(missing.len(), 2);
            for (join, total) in missing.iter().zip(totals) {
                let key = join.member.entry.id.to_string();
                assert_eq!(run.typed(&key, Field::Total), Some(total));
            }
        });
    }
    shell.capture_step("party-add-together__01-refused");
    shell.replace_in(&field(names[1]), "12");
    shell.click(add);
    assert_eq!(shell.read_run(Run::step_count), steps + 1);
    let joined = |shell: &mut Shell| {
        shell.read_run(|run| {
            assert_eq!(run.rows().len(), first + 2);
            for (name, total) in names.into_iter().zip([15, 12]) {
                let at = index_in(run, name);
                assert_eq!(run.rows()[at].initiative, Some(total));
                assert!(run.marks().any(|(row, _)| row == at));
            }
        });
    };
    joined(&mut shell);
    assert_ne!(std::fs::read(&path).unwrap(), before);
    shell.press("ctrl-z");
    assert_eq!(shell.read_run(Run::participant_count), first);
    shell.expect_unclipped(add);
    let totals = |shell: &mut Shell| {
        shell.read_run(|run| {
            let missing = run.members_to_join();
            assert_eq!(missing.len(), 2);
            [0, 1].map(|at| {
                let key = missing[at].member.entry.id.to_string();
                run.typed(&key, Field::Total).map(str::to_owned)
            })
        })
    };
    assert_eq!(totals(&mut shell), [Some("15".into()), Some("12".into())]);
    shell.press("ctrl-shift-z");
    joined(&mut shell);
    shell.press("ctrl-z");
    for (name, total) in names.into_iter().zip(["15", "12"]) {
        shell.click(&field(name));
        shell.press("ctrl-a ctrl-c");
        assert_eq!(shell.clipboard_text().as_deref(), Some(total));
    }
    shell.click("Add Ana Hand to the initiative list");
    assert_eq!(shell.read_run(Run::participant_count), first + 1);
    assert_eq!(shell.read_run(|run| run.rows()[first].initiative), Some(15));
    shell.replace_in(&field(names[1]), "19");
    shell.click("id:run-undo");
    assert_eq!(totals(&mut shell), [Some("15".into()), Some("19".into())]);
}

/// One view answers a question about the whole party. A press on a member goes back to the sheet.
#[test]
fn compare_the_party() {
    let mut shell = party("party-compare");
    shell.new_member("Nim Tansy", "15", "41");
    shell.replace_in("Passive perception", "31");
    shell.press("ctrl-s");
    let words = shell.read(|root| {
        splat_party_page::compare(&root.app.party, &crate::gui::pages::party::glances(root))
    });
    let nim = words
        .lines()
        .find(|line| line.starts_with("| Nim Tansy"))
        .unwrap();
    let start = "| Nim Tansy | **31** | — | — |";
    assert!(
        nim.starts_with(start),
        "the best Perception is bold: {words}"
    );
    assert_eq!(words.matches("**31**").count(), 1);
    shell.click("Compare");
    for (width, height) in [(960., 640.), (1200., 800.), (1920., 1080.)] {
        shell.resize(width, height);
        shell.expect_words("Passive scores and saves");
        shell.expect_words("Investigation");
        let more = crate::gui::kit::markdown::table::MORE_COLUMNS;
        shell.expect_no_target(more, "each column is in view");
        let tables = crate::gui::kit::probe::find_all("Markdown table");
        let [numbers, words] = tables[..] else {
            panic!("two tables: {tables:?}");
        };
        assert_eq!(numbers.size.width, words.size.width, "one width");
        if height > 640. {
            shell.expect_words("Languages");
        }
        shell.capture_step("party-compare__01-tables");
    }
    shell.press("ctrl-n");
    shell.expect_no_target(
        "Party comparison",
        "the form of a new character took its place",
    );
    shell.expect_unclipped("Cancel");
    shell.press("escape");
    shell.click("Compare");
    shell.expect_unclipped("Party comparison");
    shell.click_starting("Iselle Marrowind · ");
    shell.expect_unclipped("Stat block");
    shell.expect_no_target("Party comparison", "the sheet took its place");
    shell.resize(960., 640.);
    shell.screen_reader();
    focus_ribbon(&mut shell);
    shell.tab_into("Compare", 4);
    shell.expect_accessible_focus("Compare");
    let button = shell.expect_unclipped("id:party-compare");
    assert!(button.size.width < button.size.height, "icon alone");
    shell.capture("party-compare__02-keyboard__960x640");
    let hint = shell.expect_text("Compare".into());
    assert!(!button.intersects(&hint));
    shell.press("enter");
    shell.expect_words("Passive scores and saves");
    assert_eq!(button, shell.expect_unclipped("id:party-compare"));
    focus_ribbon(&mut shell);
    assert!(!shell.shows_text("Compare"));
    shell.hint_at(button.center(), "Compare");
}

/// The party's rest from the header says where it goes and what stops it. Its Undo gives each
/// member the HP of before.
#[test]
fn party_rest_from_the_header() {
    use crate::gui::pages::sessions::tests::play_new_session;
    const LONG: &str = "Rest party (long, full HP)";
    const ASKED: &str = "Rest party (long)…";
    const UNDO: &str = "Undo add Long rest";
    let mut shell = Shell::sized("party-rest", Seed::Campaign, 960., 640.);
    shell.click("Party");
    shell.wait_until("every sheet", |root| {
        let reader = &root.app.party.reader;
        sheet_ready(root) && reader.members.iter().all(|m| reader.sheet(&m.id).is_some())
    });
    let rests = |shell: &mut Shell| {
        shell.read_app(|app| {
            let events = app.timeline.events().iter();
            let rests = events.filter(|event| event.kind == crate::timeline::Kind::LongRest);
            rests.count()
        })
    };
    let before = rests(&mut shell);
    let place = shell.expect_unclipped("Rest party");
    let rule = |shell: &mut Shell| shell.bounds("Page header rule").unwrap().top();
    let one_line = rule(&mut shell);
    let stopped = |shell: &mut Shell, item: &str, why: &str| {
        shell.click_through(&["Party", "Rest party"]);
        let items = shell.visible_words().filter(|words| words == why);
        assert_eq!(items.count(), 2, "each rest says {why}");
        let rested = rests(shell);
        shell.click(item);
        assert_eq!(rests(shell), rested, "{why}");
        shell.press("escape");
    };
    shell.update_app(|app| _ = app.sessions.gv_end_play());
    let why = "Press Play session first, or add the rest on Timeline.";
    stopped(&mut shell, LONG, why);
    // With a session to come, the menu has the way out.
    shell.update_app(|app| {
        play_new_session(app);
        assert!(app.sessions.gv_end_play());
    });
    shell.click_through(&["Party", "Rest party"]);
    shell.capture("party-rest__00-no-play__960x640");
    shell.click("Play Session 1");
    shell.expect_bounds("End play", "the session is in play on the DM screen");
    assert!(shell.update_app(|app| app.sessions.gv_played()).is_some());

    // With no connection the rest goes on the Timeline at once. A form keeps its words.
    shell.update_app(play_new_session);
    shell.click("Party");
    shell.new_member("Ana Brightwater", "15", "22");
    let hp = |shell: &mut Shell| {
        shell.read_app(|app| {
            let members = app.party.glances(&Default::default());
            let hp = members.iter().map(|member| (member.hp, member.max_hp));
            hp.collect::<Vec<_>>()
        })
    };
    let hurt = hp(&mut shell);
    assert!(hurt.iter().any(|(hp, max)| hp < max), "{hurt:?}");
    shell.click("Rest party");
    let goes = shell.visible_words().filter(|words| words == "Splat only");
    assert_eq!(goes.count(), 2);
    shell.capture("party-rest__01-menu__960x640");
    shell.click(LONG);
    assert_eq!(rests(&mut shell), before + 1);
    let full = hp(&mut shell);
    assert_eq!(full.len(), hurt.len());
    assert!(full.iter().all(|(hp, max)| hp == max), "{full:?}");
    shell.expect_unclipped(UNDO);
    assert_eq!(shell.expect_unclipped("Rest party"), place);
    shell.capture("party-rest__02-result__960x640");
    shell.press("ctrl-z");
    assert_eq!(
        (rests(&mut shell), hp(&mut shell)),
        (before, hurt),
        "Ctrl+Z"
    );
    shell.expect_no_target(UNDO, "the rest is off the Timeline");
    let form = |app: &crate::Splat| app.party.by_hand.form.as_ref().unwrap().form.name.clone();
    assert_eq!(shell.read_app(form), "Ana Brightwater");

    // The next act on the event ends the line of the rest.
    shell.click_through(&["Rest party", LONG]);
    shell.update_and_notify(|root| {
        let timeline = &mut root.app.timeline;
        let mut events = timeline.events().iter();
        let rest = events.rfind(|event| event.kind == crate::timeline::Kind::LongRest);
        let id = rest.unwrap().id.clone();
        timeline.edit_event(&id, |event| event.notes = "We camp.".into());
    });
    shell.expect_no_target(UNDO, "it would take the DM's words");

    // The sheets get the rest only after an answer. Ana has no sheet.
    let before = rests(&mut shell);
    shell.press("ctrl-s");
    // Six members bring the search. Signed out, the header still has one line.
    shell.expect_unclipped("Find a party member");
    shell.expect_unclipped("Connect D&D Beyond");
    shell.capture("party-rest__02b-signed-out-six__960x640");
    assert_eq!(rule(&mut shell), one_line);
    shell.update_app(|app| app.settings.simulate(crate::settings::Account::Connected));
    shell.wait_until("the party's sheets", |root| {
        let reader = &root.app.party.reader;
        let mut members = reader.members.iter();
        !reader.loading()
            && members.len() == 5
            && members.all(|member| reader.sheets.contains_key(&member.id))
    });
    const ASKS: &str = "Take a long rest for the party? It goes to 5 sheets on D&D Beyond, which \
        cannot undo it. The rest skips Ana Brightwater on D&D Beyond. Everyone starts the next fight at full HP in Splat.";
    shell.click("Rest party");
    shell.expect_contains("D&D Beyond and Splat");
    shell.capture("party-rest__03-menu-connected__960x640");
    shell.click(ASKED);
    shell.expect_contains(ASKS);
    let from = "HP from the long rest";
    let needs = shell.read_window(|window, _| {
        crate::gui::kit::measure::width(window, crate::gui::theme::Type::Small, from)
    });
    let shown = shell.text_bounds(|text| text == from).expect("the source");
    assert!(shown.size.width + px(1.) >= needs, "it is not cut");
    shell.capture("party-rest__04-asks__960x640");
    shell.click("Cancel");
    assert!(!shell.has_text(|text| text.contains("Take a long rest")));
    assert_eq!(rests(&mut shell), before, "nothing was taken");

    crowded_fight(&mut shell);
    stopped(&mut shell, ASKED, "Close the open fight before a rest.");
}

/// The bar and the DM screen's tile leave out the same values, and passive Perception last.
#[test]
fn passive_perception_stays_in_a_narrow_bar_and_tile() {
    const STATS: [&str; 4] = ["PP", "AC", "Ins", "DC"];
    // Two of the players cast no spells.
    const PLAYERS: [(&str, usize); 5] = [
        ("Iselle Marrowind", 4),
        ("Brannoch Vale", 3),
        ("Kestrel Dunmoor", 3),
        ("Oren Thistlewick", 4),
        ("Sable Harrowgate", 4),
    ];
    // How many values each player shows, the first ones first.
    let shown = |shell: &mut Shell| {
        for bloodied in ["Iselle Marrowind", "Kestrel Dunmoor", "Oren Thistlewick"] {
            shell.expect_unclipped(&format!("{bloodied} state"));
        }
        let [most, others @ ..] = PLAYERS.map(|(name, has)| {
            let shown = STATS.map(|stat| shell.bounds(&format!("{name} {stat}")));
            let count = shown.iter().flatten().count();
            assert!(shown[..count].is_sorted_by_key(|at| at.map(|at| at.left())));
            for stat in &STATS[..count] {
                shell.expect_unclipped(&format!("{name} {stat}"));
            }
            (name, count, has)
        });
        for (name, count, has) in others {
            // On the tile a condition takes the place of the player's own last values.
            let own = name == "Kestrel Dunmoor" && shell.page() == Page::Screen;
            let least = if own { 1 } else { most.1.min(has) };
            assert!(
                (least..=most.1.min(has)).contains(&count),
                "{name}: {count}"
            );
        }
        most.1
    };
    // The temporary HP of Brannoch and Sable, with or without its word.
    let temps = |shell: &mut Shell| {
        for (name, temp) in [("Brannoch Vale", "+5"), ("Sable Harrowgate", "+3")] {
            shell.expect_unclipped(&format!("{name} temporary HP"));
            let words = [temp.to_owned(), format!("{temp} temp")];
            assert!(shell.has_text(|text| words.iter().any(|word| word == text)));
        }
    };
    let tile = |shell: &mut Shell, cols: usize, rows: usize| {
        let grid = String::from_utf8_lossy(PARTY_TILE);
        let grid = grid.replace("\"cols\":12", &format!("\"cols\":{cols}"));
        let grid = grid.replace("\"rows\":6", &format!("\"rows\":{rows}"));
        shell.outside_change(grid.as_bytes());
        shell.expect_unclipped("tile Party");
    };
    let steps = |shell: &mut Shell| {
        crowded_fight(shell);
        shell.capture_layout("party-bar-narrow");
        let bar = shown(shell);
        temps(shell);
        shell.click("DM screen");
        tile(shell, 2, 3);
        assert!(
            shell.has_text(|text| text.starts_with("Poiso")),
            "a condition comes before passive Perception"
        );
        let [small, tile] = [2, 4].map(|cols| {
            tile(shell, cols, 6);
            shell.capture_layout(&format!("party-tile-{cols}-columns"));
            for name in ["Brannoch", "Iselle", "Kestrel", "Oren", "Sable"] {
                shell.expect_words(name);
            }
            temps(shell);
            let name = shell.text_bounds(|text| text == "Brannoch").unwrap();
            let line = f32::from(name.size.height) as usize;
            (shown(shell), line)
        });
        shell.expect_words("+5 temp");
        ([bar, small.0, tile.0], [small.1, tile.1])
    };
    let both = crate::gui::harness::layouts("party-bar-narrow", Seed::Campaign, steps);
    let (sizes, lines) = (both.map(|size| size.0), both.map(|size| size.1));
    // The bar has one line. In a taller window the tile has taller rows, with a line for values.
    for (low, high) in [(sizes.minimum, sizes.narrow), (sizes.desktop, sizes.tall)] {
        assert_eq!(low[0], high[0], "the height gives the bar no value");
        assert!(
            low[1] <= high[1] && low[2] <= high[2],
            "a taller tile keeps its values"
        );
    }
    assert_eq!(
        sizes.narrow[1], 2,
        "a tall tile of two columns shows passive Perception and AC"
    );
    assert!(
        lines.minimum[0] < lines.desktop[0]
            && lines.desktop[0] < lines.full_4k[0]
            && lines.compact[1] < lines.desktop[1]
            && lines.desktop[1] <= lines.full_4k[1],
        "the type grows with the window, before the portraits come: {:?}",
        [lines.minimum, lines.compact, lines.desktop, lines.full_4k]
    );
    // At one height a wider tile keeps each value, also where a table takes the place of the lines.
    let widths = [960., 1040., 1120., 1200., 1360., 1520., 1720., 1920.].map(|width| {
        let mut shell = Shell::sized("party-bar-narrow", Seed::Campaign, width, 1080.);
        crowded_fight(&mut shell);
        shell.click("DM screen");
        let [small, tall] = [2, 4].map(|cols| {
            tile(&mut shell, cols, 6);
            shown(&mut shell)
        });
        // In a short tile the rows can scroll: the values of the first player, and the whole rows.
        tile(&mut shell, 2, 2);
        let short = STATS.map(|stat| shell.bounds(&format!("Brannoch Vale {stat}")));
        let values = short.iter().flatten().count();
        (
            [small, tall],
            (
                short[0].is_some(),
                values,
                shell.whole_rows("screen-row-press-table-"),
            ),
        )
    });
    for at in [0, 1] {
        let counts = widths.map(|(counts, _)| counts[at]);
        assert!(counts.is_sorted(), "a wider tile lost values: {counts:?}");
    }
    let short = widths.map(|(_, short)| short);
    let values = short.map(|(pp, values, _)| (pp, values));
    assert!(
        short.iter().all(|(.., rows)| *rows == PLAYERS.len()) && values.is_sorted() && values[7].0,
        "a short tile shows each player, then passive Perception, then the others: {short:?}"
    );
    // Two long names have no room beside passive Perception, on one line or on two. So two lines
    // win nothing, and the rests in the foot stay.
    let pair = |width: f32, height: u16, names: [&str; 2]| {
        let mut shell = Shell::sized("party-bar-narrow", Seed::Campaign, width, 1080.);
        crowded_fight(&mut shell);
        shell.update_app(|app| {
            app.screen_kept.row_height = Some(height);
            let reader = &mut app.party.reader;
            reader
                .members
                .retain(|m| m.name.starts_with("Iselle") || m.name.starts_with("Oren"));
            for (member, name) in reader.members.iter_mut().zip(names) {
                member.name = name.into();
            }
            reader.glances_changed();
        });
        shell.click("DM screen");
        tile(&mut shell, 2, 2);
        let last = names[1].split(' ').next().unwrap();
        shell.capture(&format!("party-tile-{last}-{height}__{width}x1080"));
        assert_eq!(shell.whole_rows("screen-row-press-table-"), 2);
        for name in names {
            shell.expect_unclipped(&format!("{name} PP"));
        }
        shell
    };
    // A first name of one letter has no shorter form. The tile has the width of both rests.
    let long = "Chrysanthemum-of-the-Long-Valley Vale";
    let feet = ["Rumpelstiltskin-the-Much-Younger Dunmoor", "R Dunmoor"].map(|last| {
        [80, 84, 104].map(|height| {
            let mut shell = pair(1720., height, [long, last]);
            if height == 80 {
                let hp = shell.expect_text("19".into());
                let words = shell.drawn_words();
                let name = words
                    .iter()
                    .find(|(word, _)| word.starts_with("Chrys"))
                    .unwrap();
                assert!(
                    name.1.right() + crate::gui::theme::XS <= hp.left(),
                    "the cut name keeps its gap: {name:?} {hp:?}"
                );
            }
            ["Short rest", "Long rest"].map(|rest| shell.has_target(rest))
        })
    });
    assert_eq!(
        feet, [[[true; 2]; 3]; 2],
        "a higher row takes no rests away"
    );
    // One of the two names has room on two lines. It stays whole at each width. In the lower rows
    // the other one ends in `…` beside passive Perception.
    let whole = [(1080., 84), (1080., 104), (1150., 104), (1200., 104)].map(|(width, height)| {
        let mut shell = pair(width, height, ["Chrysanthemum Vale", "Oren Thistlewick"]);
        shell.shows_text("Oren")
    });
    assert_eq!(whole, [true; 4], "a name that has room is whole");
    // Kestrel's 100/200, 15 temporary HP and Bloodied mark must all fit together.
    let mut shell = Shell::sized("party-bar-narrow", Seed::Campaign, 960., 1080.);
    crowded_fight(&mut shell);
    shell.update_app(|app| {
        let run = app.encounters.run_mut().expect("the run");
        let kestrel = index_in(run, "Kestrel Dunmoor");
        run.run_command(crate::encounter_run::Command::Health(
            kestrel,
            Some(100),
            Some(200),
        ));
        run.run_command(crate::encounter_run::Command::TempHp(kestrel, 15));
    });
    shell.click("DM screen");
    tile(&mut shell, 2, 6);
    shell.capture("party-tile-long-hp__960x1080");
    let temp = shell.expect_unclipped("Kestrel Dunmoor temporary HP");
    let plus = shell.expect_text("+15".into());
    let hp = shell.expect_text("/200".into());
    assert!(temp.contains(&plus.center()) && hp.right() <= plus.left());
    assert!((hp.center().y - plus.center().y).abs() < px(8.));
    assert_eq!(shown(&mut shell), 2, "a long HP line takes no value");
    temps(&mut shell);
    // Two players named Kestrel have longer names. The rests in the foot take no line from them.
    let widths = [960., 1040., 1120., 1200.].map(|width| {
        let mut shell = Shell::sized("party-bar-narrow", Seed::Campaign, width, 1080.);
        crowded_fight(&mut shell);
        shell.update_app(|app| {
            app.screen_kept.row_height = Some(76);
            let reader = &mut app.party.reader;
            reader.members[3].name = "Kestrel Thistlewick".into();
            reader.glances_changed();
        });
        shell.click("DM screen");
        tile(&mut shell, 2, 6);
        shell.capture(&format!("party-tile-two-kestrels__{width}x1080"));
        for (name, _) in PLAYERS {
            let name = name.replace("Oren", "Kestrel");
            shell.expect_unclipped(&format!("{name} PP"));
        }
        shell.whole_rows("screen-row-press-table-")
    });
    assert_eq!(widths, [PLAYERS.len(); 4], "the rests take no line");
    // Beside Notes, passive Perception and the condition have just the room of their line.
    let mut shell = Shell::sized("party-bar-narrow", Seed::Campaign, 960., 1080.);
    crowded_fight(&mut shell);
    shell.click("DM screen");
    tile(&mut shell, 2, 6);
    shell.click("Notes");
    // The narrowest page with a grid: a narrower one has the tiles in one column.
    let mut width = 960.;
    while shell.expect_bounds("tile Party", "the tile").size.width > px(200.) {
        width += 8.;
        shell.resize(width, 1080.);
    }
    shell.capture(&format!("party-tile-beside-notes__{width}x1080"));
    assert!(
        shown(&mut shell) >= 1,
        "a gap before the first value takes no room"
    );
    let pp = shell.expect_unclipped("Kestrel Dunmoor PP");
    let condition = shell.target_starting("conditions ");
    let condition = shell.expect_unclipped(&condition);
    // The name can end in `…`. A mark or a hover alone is not enough.
    let words = shell.text_bounds(|text| text.starts_with("Poiso"));
    let words = words.expect("the name of the condition");
    assert!(
        condition.contains(&words.center()) && words.right() <= condition.right() + gpui::px(1.),
        "{condition:?} {words:?}"
    );
    let apart = (pp.center().y - condition.center().y).abs();
    assert!(
        !pp.intersects(&condition) && apart < gpui::px(40.),
        "the condition shows beside passive Perception: {pp:?} {condition:?}"
    );
    let sizes = [sizes.minimum, sizes.compact, sizes.desktop, sizes.full_4k];
    let four = sizes.map(|counts| counts[2]);
    assert_eq!(
        four,
        [2, 4, 4, 4],
        "four columns show each value. The least window has larger type in place of the last two"
    );
    // In a tile of two columns the values give way last to the name and the HP.
    for (place, from) in [(0, 0), (1, 1)] {
        let counts = sizes.map(|counts| counts[place]);
        assert!(
            counts.is_sorted() && counts[from] > 0 && counts[1] < counts[3] && counts[3] == 4,
            "a wider window shows more values: {counts:?}"
        );
    }
    let ac = [1, 2].map(|size| sizes[size][1] >= 2);
    assert_eq!(ac, [true; 2], "AC shows from the default window: {sizes:?}");
}

/// When the window is too narrow for every player, `N more` holds the rest.
#[test]
fn party_bar_more_takes_keyboard_focus() {
    let mut shell = Shell::sized("party-bar-crowded", Seed::Campaign, 640., 640.);
    crowded_fight(&mut shell);
    let more = (1..=5)
        .map(|n| format!("{n} more"))
        .find(|words| shell.has_target(words))
        .expect("a narrow bar hides a player behind `N more`");
    let to_more = |shell: &mut Shell| {
        let reached = (0..60).any(|_| {
            shell.press("tab");
            crate::gui::kit::probe::focused().map(|(at, _)| at) == shell.bounds(&more)
        });
        assert!(reached, "Tab reaches `{more}`");
    };
    to_more(&mut shell);
    shell.press("shift-tab");
    shell.target_starting("Oren Thistlewick · HP ");
    shell.press("space");
    assert_eq!(shell.page(), Page::Party);
    shell.expect_words("Oren Thistlewick");
    // The list draws here for the first time.
    shell.click("Back to the party");
    shell.press("up enter");
    shell.expect_member(
        "9100003",
        "the list has the keyboard, on the member that was open",
    );
    shell.click("Session");
    shell.click(&more);
    let last = shell.read_app(|app| app.party.reader.members.last().unwrap().clone());
    shell.expect_unclipped(&last.name);
    shell.capture("party-bar-crowded__04-hidden-menu__640x640");
    shell.press("escape");
    to_more(&mut shell);
    shell.press("space end enter");
    assert_eq!(shell.page(), Page::Party);
    shell.expect_member(&last.id, "the menu opens the member");
}

fn bag_of(change: &splat_party::inventory::Change) -> Option<u64> {
    match change {
        splat_party::inventory::Change::Add(_, _, bag) => bag.as_ref().map(|bag| bag.id),
        splat_party::inventory::Change::Leave(..) => None,
    }
}

/// The counts wait half a second for more presses. Then they go to D&D Beyond.
#[track_caller]
fn count_goes(shell: &mut Shell, words: &str) {
    shell.wait_until("the count went", |root| {
        !root.app.party.reader.inventory.writing()
    });
    shell.expect_words(words);
}

fn shared_inventory(shell: &mut Shell) {
    shell.open_linked_party();
    shell.update_app(|app| {
        let mut names = vec![
            "Chalk",
            "Hempen rope",
            "Lantern",
            "Piton",
            "Potion of Healing",
            "Rations",
            "Tinderbox",
        ];
        let scrolls = (1..=80)
            .map(|n| format!("Spell scroll {n}"))
            .collect::<Vec<_>>();
        names.extend(scrolls.iter().map(String::as_str));
        app.party.reader.inventory.simulate_containers(&names, 0);
    });
    shell.click("id:party-shared");
    shell.settle();
}

#[test]
fn shared_inventory_layout() {
    let sizes = crate::gui::harness::layout(
        "party-inventory",
        Seed::Campaign,
        shared_inventory,
        |shell| {
            let search = shell.expect_unclipped("Filter party inventory");
            let count = shell.expect_text("88 stacks · 4 containers".into());
            let texts = shell.texts();
            let mut titles = texts.iter().filter(|(words, _)| words == "Party inventory");
            let title = titles.find(|(_, at)| at.left() <= search.left());
            let title = title.expect("the pane starts with its title").1;
            let add = shell.expect_unclipped("Add item");
            let one_line = |a: &gpui::Bounds<gpui::Pixels>, b: &gpui::Bounds<gpui::Pixels>| {
                a.right() < b.left() && a.top() < b.center().y && b.center().y < a.bottom()
            };
            // The title and the words beside it are one line each, above the search.
            let heading = |title: &_, words: &_, search: &gpui::Bounds<gpui::Pixels>| {
                let above = |text: &gpui::Bounds<gpui::Pixels>, line: Type| {
                    text.size.height <= line.line_px() && text.bottom() <= search.top()
                };
                one_line(title, words) && above(title, Type::Title) && above(words, Type::Small)
            };
            assert!(heading(&title, &count, &search), "{title:?} {count:?}");
            assert!(one_line(&search, &add));
            let first = shell.expect_unclipped("id:inventory-row-10");
            let sheet = shell.expect_unclipped("party-sheet-body");
            if shell.size().width >= px(1920.) {
                assert!(sheet.right() <= first.left(), "inventory on the right");
            } else {
                assert!(first.right() <= sheet.left(), "inventory in place of stats");
            }
            let bag = shell.expect_unclipped("id:inventory-row-201");
            let lantern = shell.expect_unclipped("id:inventory-row-12");
            assert!(
                lantern.top() >= bag.bottom(),
                "the lantern belongs under its backpack"
            );
            let count = shell.whole_rows("inventory-row-");
            shell.click("id:inventory-row-201");
            shell.press("shift-f10");
            shell.click("Add item to Backpack #201…");
            shell.expect_unclipped("id:inventory-row-definition-2-1");
            let bag = shell.expect_text("Adding to Backpack #201".into());
            let search = shell.expect_unclipped("Search D&D Beyond items");
            let title = shell.expect_text("Add item".into());
            assert!(heading(&title, &bag, &search), "{title:?} {bag:?}");
            shell.capture_step("party-inventory-catalog__layout");
            shell.click("Back to inventory");
            count
        },
    );
    assert!(
        sizes.minimum >= 13
            && sizes.narrow > sizes.minimum
            && sizes.compact > sizes.minimum
            && sizes.desktop > sizes.compact
            && sizes.tall == 92,
        "a taller inventory shows more complete rows: {sizes:?}"
    );
}

/// Closing Lookup gives the sheet room for the equipment, so its tab goes, with or without the
/// keyboard.
#[test]
fn a_tab_that_goes_gives_its_keyboard_to_the_chosen_one() {
    let mut shell = Shell::sized("party-tab-goes", Seed::Campaign, 1920., 1080.);
    shell.open_linked_party();
    shell.click_starting("Iselle Marrowind · ");
    shell.press("ctrl-k");
    let equipment = "id:party-sheet-pages-Equipment";
    shell.click("Stat block");
    shell.press("right");
    assert_eq!(shell.read(|root| root.pages.party.page), 3);
    shell.press("escape");
    shell.expect_no_target(equipment, "the equipment stands beside the actions");
    shell.press("right");
    assert_eq!(shell.read(|root| root.pages.party.page), 5, "Background");
    // The search keeps its words and the keyboard when the room or the tab changes.
    let lookup = |shell: &mut Shell, open| shell.update_app(|app| app.lookup.open = open);
    let words = |shell: &mut Shell| {
        shell.click("Filter this page");
        shell.press("ctrl-a ctrl-c");
        shell.clipboard_text().unwrap()
    };
    lookup(&mut shell, true);
    shell.click("Equipment");
    shell.type_in("Filter this page", "da");
    lookup(&mut shell, false);
    shell.expect_no_target(equipment, "the equipment stands beside the actions");
    shell.type_text("gg");
    lookup(&mut shell, true);
    shell.type_text("er");
    assert_eq!(words(&mut shell), "dagger");
    shell.click("Stat block");
    shell.expect_unclipped("Dagger");
    shell.expect_no_target("Fire Bolt", "the words filter this tab too");
    assert_eq!(words(&mut shell), "dagger");
    // Background joins the stat block. Words typed there keep that page when it leaves again.
    let mut shell = Shell::sized("party-background-goes", Seed::Campaign, 2400., 1080.);
    shell.open_linked_party();
    lookup(&mut shell, true);
    shell.click("Background");
    lookup(&mut shell, false);
    shell.expect_no_target(
        "id:party-sheet-pages-Background",
        "it stands beside the rest",
    );
    shell.type_in("Filter this page", "da");
    lookup(&mut shell, true);
    shell.type_text("gg");
    assert_eq!(words(&mut shell), "dagg");
}

/// The list keeps the DM's stack, search and bag while Lookup and a sheet take its place.
#[test]
fn shared_inventory_keeps_its_place() {
    // Opening Lookup narrows the available space from two item columns to one.
    let mut shell = Shell::sized("party-resize", Seed::Campaign, 1920., 1080.);
    shared_inventory(&mut shell);
    shell.click("id:inventory-row-57");
    shell.press("end");
    let end = shell.expect_unclipped("id:inventory-row-96");
    shell.press("ctrl-k");
    let moved = shell.expect_unclipped("id:inventory-row-96");
    assert!(moved.size.width > end.size.width, "two columns became one");
    shell.click_starting("Iselle Marrowind · ");
    shell.click("id:party-shared");
    shell.press("delete");
    assert!(
        shell.shows_text("Remove Spell scroll 80 from party inventory?"),
        "the next key acts on the same stack after returning from a sheet"
    );
    shell.press("escape home");
    let bag = shell.expect_unclipped("id:inventory-row-201").center();
    shell.pointer_batch(vec![pointer::hover(bag)]);
    shell.click("Add item to Backpack #201");
    shell.type_in("Search D&D Beyond items", "scroll 7");
    shell.press("down down");
    shell.click_starting("Iselle Marrowind · ");
    shell.press("alt-left enter");
    shell.read_app(|app| {
        let inventory = &app.party.reader.inventory;
        let change = &inventory.question().unwrap().change;
        assert_eq!(
            (change.name(), bag_of(change)),
            ("Spell scroll 70", Some(201))
        );
        assert_eq!(inventory.query(), "scroll 7");
    });
    shell.press("escape");
    // The pane has the keyboard, so Escape leaves its forms first: the question, the catalogue, the
    // inventory. Lookup stays until the last one.
    shell.expect_unclipped("Search D&D Beyond items");
    shell.press("escape");
    shell.expect_no_target("Search D&D Beyond items", "the stock list is back");
    shell.expect_unclipped("Filter party inventory");
    assert!(shell.read_app(|app| app.lookup.drawn()));
    shell.press("escape");
    shell.expect_no_target("Filter party inventory", "the inventory is closed");
    assert!(shell.read_app(|app| app.lookup.drawn()));
    shell.press("escape");
    assert!(!shell.read_app(|app| app.lookup.drawn()));
}

#[test]
fn shared_inventory_changes() {
    use crate::gui::pages::trackers::tests::{race_in_play, value};
    let mut shell = Shell::new("party-inventory-changes", Seed::Campaign);
    shared_inventory(&mut shell);
    race_in_play(&mut shell);
    shell.click("id:inventory-row-12");
    shell.press("left left");
    shell.expect_unclipped("Expand Backpack #201");
    shell.expect_no_target("id:inventory-row-12", "Left folds the lantern’s backpack");
    shell.press("right right");
    shell.expect_unclipped("Collapse Backpack #201");
    shell.expect_unclipped("Lantern count in Backpack #201");
    shell.click("Collapse Scroll case");
    shell.expect_no_target("id:inventory-row-17", "hide the scrolls");
    shell.expect_unclipped("Expand Scroll case");
    shell.capture("party-inventory__collapsed__1200x800");
    shell.click("Expand Scroll case");
    shell.expect_unclipped("id:inventory-row-17");
    shell.type_in("Filter party inventory", "rope");
    assert_eq!(
        shell.read_app(|app| app.party.reader.inventory.visible()),
        2
    );
    shell.capture("party-inventory__filtered__1200x800");
    shell.click("Add item");
    shell.type_in("Search D&D Beyond items", "rope");
    shell.capture("party-inventory__catalog__1200x800");
    shell.press("down enter");
    shell.expect_unclipped("Add 1");
    shell.capture("party-inventory__add__1200x800");
    shell.press("escape");
    shell.expect_no_target("Add 1", "Escape cancels the add");
    shell.click("id:inventory-row-definition-2-2");
    shell.replace_in("Quantity", "12");
    shell.press("tab");
    shell.expect_words("Enter 1 to 10.");
    shell.click("id:inventory-send");
    shell.replace_in("Quantity", "1");
    shell.click_through(&["Increase Quantity", "Add 2"]);
    shell.settle();
    assert!(
        shell.shows_text("Added 2 × Hempen rope."),
        "the add was confirmed"
    );
    shell.expect_unclipped("Back to inventory");
    shell.press("escape");
    assert_eq!(
        shell.read_app(|app| app.party.reader.inventory.query().to_owned()),
        "rope",
        "restore the inventory filter"
    );
    shell.click("Filter party inventory");
    shell.click("id:inventory-row-11");
    let day = shell.add_day_to_undo();
    shell.replace_in("Hempen rope count in Loose items", "4");
    shell.press("enter");
    count_goes(&mut shell, "Set Hempen rope in Loose items to 4.");
    let first = |app: &crate::Splat| app.party.reader.inventory.stack(0).unwrap().quantity;
    shell.click("Refresh party");
    shell.settle();
    assert_eq!(shell.read_app(first), 4);
    let fail = shell.update_app(|app| app.party.reader.inventory.hold_refresh());
    shell.undo_hidden_write(&day, "Party");
    assert!(shell.read_app(|app| app.party.reader.inventory.writing()));
    shell.click("id:nav-Timeline");
    fail();
    shell.settle();
    assert!(!shell.read_app(|app| app.party.reader.inventory.writing()));
    shell.undo_day_after_refusal(&day);
    shell.click("Party");
    shell.expect_contains("Refresh the party to check the inventory.");
    assert_eq!(shell.read_app(first), 4);
    shell.click("Undo set Hempen rope");
    assert!(!shell.read_app(|app| app.party.reader.inventory.writing()));
    shell.click("Refresh party");
    shell.settle();
    shell.click("Undo set Hempen rope");
    count_goes(&mut shell, "Set Hempen rope in Loose items to 5.");
    assert_eq!(shell.read_app(first), 5, "Undo puts the count back");
    // A failed Redo says why. It cannot return as a button after a new act.
    let fail = shell.update_app(|app| app.party.reader.inventory.hold_refresh());
    shell.press("ctrl-shift-z");
    assert!(shell.read_app(|app| app.party.reader.inventory.writing()));
    fail();
    shell.settle();
    shell.expect_contains("Lost connection.");
    shell.click("Refresh party");
    shell.settle();
    shell.add_day_to_undo();
    shell.expect_no_target("Undo set Hempen rope", "the count already went back");
    assert_eq!(shell.read_app(first), 5);
    // A tracker press between the count and its reply comes back first.
    shell.press("ctrl-t");
    shell.update_app(|app| {
        let inventory = &mut app.party.reader.inventory;
        let rope = inventory.stack(0).unwrap().clone();
        inventory.set_count(&rope, 3);
    });
    shell.click("Enter room");
    count_goes(&mut shell, "Elapsed race time changed to 10.");
    shell.click("Recent actions");
    shell.expect_words("Set Hempen rope in Loose items to 3.");
    shell.press("ctrl-z");
    let after = (value(&mut shell, "race_clock", None), shell.read_app(first));
    shell.press("ctrl-t ctrl-z");
    shell.wait_until("the undone count went", |root| {
        !root.app.party.reader.inventory.writing()
    });
    assert_eq!(
        (after, shell.read_app(first)),
        ((0, 3), 5),
        "press order survives a late reply"
    );
    shell.expect_no_target(
        "Undo set Hempen rope",
        "taking a count back adds no count step",
    );
    shell.click("id:inventory-row-11");
    shell.press("delete");
    assert!(shell.shows_text(super::inventory::WARNING));
    shell.capture("party-inventory__remove__1200x800");
    shell.press("enter");
    shell.expect_no_target("Remove all 5", "Enter starts on Keep the item");
    shell.right_click("id:inventory-row-11");
    shell.click_through(&["Remove…", "Remove all 5"]);
    shell.settle();
    assert!(
        shell.shows_text("Removed 5 × Hempen rope."),
        "the whole stack was removed"
    );
    assert_eq!(
        shell.read_app(first),
        2,
        "the copy inside the other bag survived"
    );
    shell.update_app(|app| app.party.reader.inventory.lose_reply());
    shell.click("Add item");
    shell.type_in("Search D&D Beyond items", "rope");
    shell.click_through(&["id:inventory-row-definition-2-2", "Add 1"]);
    shell.settle();
    let warning = "Check the quantity before trying again.";
    shell.expect_contains(warning);
    shell.wait(std::time::Duration::from_secs(9));
    shell.expect_contains(warning);
    shell.press("escape");
    shell.expect_no_target("Add item", "Escape returns to the roster");
    shell.update_app(|app| {
        app.settings
            .simulate(crate::settings::Account::NotConnected)
    });
    shell.settle();
    assert!(
        shell.read_app(|app| app.party.reader.inventory.count().is_none()),
        "a sign-out clears the list"
    );
}

#[test]
fn shared_inventory_container_actions() {
    let mut shell = Shell::sized("party-bags", Seed::Campaign, 960., 640.);
    shared_inventory(&mut shell);
    // `Party` goes back to the members, also when the inventory was open beside the sheet.
    shell.click_starting("Iselle Marrowind · ");
    shell.press("ctrl-k");
    shell.click("Back to the party");
    shell.expect_no_target("Filter party inventory", "the members show");
    shell.press("down enter");
    shell.expect_member("9100003", "the list has the keyboard");
    shell.press("ctrl-k escape");
    // A sheet remembered by Back must not take the inventory's place.
    shell.click("id:party-shared");
    // A look at the members leaves the inventory as it was, by Escape and by the way back.
    let scrolled = |shell: &mut Shell| {
        let query = shell.read_app(|app| app.party.reader.inventory.query().to_owned());
        assert_eq!(query, "scroll", "the filter stays");
        shell.expect_bounds("id:inventory-row-66", "the stack stays in view")
    };
    shell.type_in("Filter party inventory", "scroll");
    shell.click("id:inventory-row-17");
    shell.press("end");
    // Up from the end, so a higher page beside Lookup does not reach it.
    shell.press(&["up"; 30].join(" "));
    let before = scrolled(&mut shell);
    shell.press("escape");
    shell.expect_no_target("Filter party inventory", "Escape closes the inventory");
    shell.click("id:party-shared");
    assert_eq!(scrolled(&mut shell), before);
    shell.click_starting("Iselle Marrowind · ");
    shell.press("ctrl-k");
    shell.click_through(&["Back to the party", "id:party-shared"]);
    scrolled(&mut shell);
    shell.press("ctrl-k escape");
    assert_eq!(scrolled(&mut shell), before);
    shell.click("Filter party inventory");
    shell.press("ctrl-a backspace");
    let hover = |shell: &mut Shell, id: &str| {
        let at = shell.expect_unclipped(id).center();
        shell.pointer_batch(vec![pointer::hover(at)]);
    };
    shell.click("id:inventory-row-201");
    shell.press("shift-f10 enter");
    shell.expect_unclipped("Expand Backpack #201");
    shell.press("shift-f10 enter");
    shell.expect_unclipped("Collapse Backpack #201");
    shell.press("shift-f10");
    shell.capture("party-inventory__bag-menu__960x640");
    shell.click("Add item to Backpack #201…");
    shell.expect_words("Adding to Backpack #201");
    shell.press("escape");
    let facts = |shell: &mut Shell| {
        shell.read_app(|app| {
            let change = &app.party.reader.inventory.question()?.change;
            change.only_facts().then(|| change.name().to_owned())
        })
    };
    let destination = |shell: &mut Shell| {
        shell.expect_unclipped("Put in");
        shell.read_app(|app| bag_of(&app.party.reader.inventory.question().unwrap().change))
    };
    hover(&mut shell, "id:inventory-row-201");
    shell.capture("party-inventory__bag-hover__960x640");
    shell.click("Add item to Backpack #201");
    shell.expect_words("Adding to Backpack #201");
    shell.type_in("Search D&D Beyond items", "backpack");
    shell.expect_words("Loose items only");
    shell.press("down enter");
    shell.expect_words("Containers and packs go in Loose items.");
    shell.press("escape");
    shell.replace_in("Search D&D Beyond items", "rope");
    shell.press("down enter");
    assert_eq!(destination(&mut shell), Some(201));
    shell.click("Add 1");
    shell.settle();
    shell.expect_words("Added 1 × Hempen rope to Backpack #201.");
    shell.click("Back to inventory");
    hover(&mut shell, "id:inventory-row-16");
    shell.expect_words("This item is in use");
    assert!(!shell.has_text(|s| s.contains("Release it on")));
    shell.expect_no_target(
        "Increase Tinderbox count in Backpack #202",
        "the item is in use",
    );
    shell.click("id:inventory-row-16");
    assert_eq!(facts(&mut shell).as_deref(), Some("Tinderbox"));
    shell.click("Close");
    shell.press("enter");
    assert_eq!(facts(&mut shell).as_deref(), Some("Tinderbox"));
    shell.expect_words("This item is in use. Release it on D&D Beyond first.");
    shell.capture("party-inventory__blocked-facts__960x640");
    shell.press("escape");
    shell.click("id:inventory-row-12");
    assert_eq!(facts(&mut shell), None, "a click leaves the count to use");
    shell.press("enter");
    assert_eq!(facts(&mut shell).as_deref(), Some("Lantern"));
    shell.press("escape");
    hover(&mut shell, "id:inventory-row-12");
    shell.click("Increase Lantern count in Backpack #201");
    shell.click("Collapse Backpack #201");
    shell.expect_no_target("id:inventory-row-12", "closed bag hides the item");
    count_goes(&mut shell, "Set Lantern in Backpack #201 to 4.");
    shell.click("Expand Backpack #201");
    hover(&mut shell, "id:inventory-row-12");
    shell.replace_in("Lantern count in Backpack #201", "17x");
    shell.press("tab");
    shell.expect_words("Enter a whole number.");
    assert!(shell.read_app(|app| !app.party.reader.inventory.writing()));
    shell.click("Add item");
    shell.click("id:inventory-row-definition-2-2");
    assert_eq!(destination(&mut shell), None, "the general Add is loose");
    shell.click("Put in");
    shell.capture("party-inventory__destination__960x640");
    shell.click_through(&["Backpack #201", "Add 1"]);
    shell.settle();
    shell.expect_words("Added 1 × Hempen rope to Backpack #201.");
    shell.click("Back to inventory");
    shell.type_in("Filter party inventory", "Backpack #201");
    assert_eq!(
        shell.read_app(|app| app.party.reader.inventory.visible()),
        5,
        "a bag search includes its four stacks"
    );
    shell.capture("party-inventory__bag-search__960x640");
    shell.click("Filter party inventory");
    shell.press("ctrl-a backspace");
    // The result of the last addition lies over this row.
    shell.click("Dismiss this message");
    shell.click("id:inventory-row-203");
    shell.press("delete");
    shell.click("Remove item");
    shell.settle();
    shell.expect_no_target("id:inventory-row-203", "the empty pouch was removed");
    shell.type_in("Filter party inventory", "absent");
    shell.expect_words("No items match “absent”.");
}

#[test]
fn play_from_the_rest_menu_goes_on_at_the_saved_section() {
    use crate::gui::pages::sessions::tests::{play_new_session, set_note};
    let name = "party-rest-saved-section";
    let mut shell = Shell::new(name, Seed::Campaign);
    shell.update_app(play_new_session);
    set_note(
        &mut shell,
        "## Wharf\n\nThe anchor.\n\n## Ferry\n\nThe boat.\n",
    );
    shell.click("DM screen");
    shell.choose_menu("Sections", "Ferry");
    let mut shell = shell.reopen(name);
    let waits = shell.read_app(|app| {
        let place = app.sessions.resume_offer()?;
        Some(place.section.as_ref()?.words.clone())
    });
    assert_eq!(waits.as_deref(), Some("Ferry"), "play waits there");
    shell.click("Party");
    shell.wait_until("the party", |root| root.app.party.has_members());
    shell.click("Rest party");
    shell.click("Play Session 1");
    let plays = shell.read_app(|app| {
        let place = app.sessions.live_place()?;
        Some(place.section.as_ref()?.words.clone())
    });
    assert_eq!(
        plays.as_deref(),
        Some("Ferry"),
        "play goes on at the section where the DM stopped"
    );
}

/// While the inventory cannot change, Enter in the catalog opens no other item.
#[test]
fn a_blocked_catalog_opens_no_other_stack() {
    let mut shell = Shell::new("party-blocked-catalog", Seed::Campaign);
    shared_inventory(&mut shell);
    shell.click("Add item");
    shell.type_in("Search D&D Beyond items", "scroll 7");
    shell.press("down down");
    let fail = shell.update_app(|app| app.party.reader.inventory.hold_refresh());
    fail();
    shell.settle();
    shell.expect_contains("Lost connection.");
    shell.expect_unclipped("Back to inventory");
    shell.press("enter");
    let opened = shell.read_app(|app| {
        let question = app.party.reader.inventory.question();
        question.map(|review| review.change.name().to_owned())
    });
    assert!(
        opened
            .as_deref()
            .is_none_or(|name| name == "Spell scroll 70"),
        "the DM chose Spell scroll 70, so no other item opens: {opened:?}"
    );
}
