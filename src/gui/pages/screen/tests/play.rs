//! The grid in Play: the fight and the party, the states with no grid, the scene, grids and keys.
use super::*;
use crate::encounter_run::Command;
use crate::fixtures::{RUN, RUN_12, RUN_20};
use crate::gui::kit;
use crate::gui::pages::sessions::tests::{new_session, new_session_on_page};
use crate::lookup::Place;

/// The lines of the Fight tile from top to bottom: the name, and what the line shows.
fn turns(shell: &mut Shell) -> Vec<(String, String)> {
    let mut lines = Vec::new();
    kit::probe::for_each_target(|name, bounds| {
        if let Some(name) = name.strip_prefix("turn of ") {
            lines.push((bounds, name.to_owned()));
        }
    });
    lines.sort_by(|a, b| a.0.top().partial_cmp(&b.0.top()).unwrap());
    let lines = lines.into_iter();
    lines
        .map(|(bounds, name)| (name, words_in_box(shell, bounds)))
        .collect()
}

#[test]
fn play_shows_the_party_and_the_fight() {
    let mut shell = playing_screen("screen-play", SIZES[1], NO_LOOKUP);
    let fight = tile(&mut shell, "Fight");
    shell.expect_painted("Next: ", "who is next");
    let marker = shell.target_starting("conditions ");
    let condition = marker.trim_start_matches("conditions ");
    shell.expect_tile_text("party", condition, "a player's condition");
    shell.press("alt-1 down down down");
    let last = row_press(&mut shell, "table", "party", 4);
    shell.expect_unclipped(&last);
    shell.capture("screen-play__01-conditions__1920x1080");
    let temp = |shell: &mut Shell, name: &str, amount| {
        let row = shell.expect_unclipped(&format!("turn of {name}"));
        let drawn = shell.drawn_in(row);
        assert!(
            drawn.contains(&format!("+{amount} temp")),
            "{name}: {drawn}"
        );
    };
    temp(&mut shell, "Sable Harrowgate", 3);
    shell.update_app(|app| {
        let run = app.encounters.run_mut().unwrap();
        run.run_command(Command::TempHp(run.current().unwrap(), 7));
    });
    temp(&mut shell, "Cinder Wolf 2", 7);
    shell.update_app(|app| {
        let run = app.encounters.run_mut().unwrap();
        run.run_command(Command::Damage(run.current().unwrap(), 4));
    });
    temp(&mut shell, "Cinder Wolf 2", 3);
    shell.update_app(|app| app.encounters.run_mut().unwrap().undo());
    temp(&mut shell, "Cinder Wolf 2", 7);
    temp(&mut shell, "Sable Harrowgate", 3);
    shell.update_app(|app| app.encounters.run_mut().unwrap().undo());
    shell.press("shift-f10");
    let rest = shell.expect_unclipped(Query::menu("Rest party"));
    let open = shell.expect_unclipped(Query::menu("Open in Party"));
    assert!(open.top() < rest.top(), "the sheet comes first");
    for rest in ["Short rest", "Long rest"] {
        let rest = format!("{rest} for Kestrel Dunmoor…");
        shell.expect_no_target(&rest, "the fight stops it");
    }
    shell.capture("screen-play__02-player-menu__1920x1080");
    shell.press("escape");

    // One reminder on the strip and one on the tile. The list names each owner.
    shell.update_app(|app| {
        let run = app.encounters.run_mut().unwrap();
        let (turn, other) = (run.current().unwrap(), run.next_up().unwrap());
        run.run_command(Command::Condition(turn, "Bless 10 rounds".into()));
        let words = "Frightened 10 rounds, end of Cinder Wolf 2’s turn";
        run.run_command(Command::Condition(other, words.into()));
    });
    shell.click("id:screen-table-5:fight-view-reminders");
    assert!(shell.has_text(|words| words.contains("Iselle Marrowind: Frightened")));
    shell.press("escape");
    assert_eq!(shell.page(), Page::Screen);

    shell.click("id:screen-table-5:fight-view-open-fight");
    assert_eq!(shell.page(), Page::Run, "Back to fight");
    shell.click("DM screen");
    // The turns in order, each with its HP, and one mark that goes on with the turn.
    let hurt = shell.update_app(|app| {
        let run = app.encounters.run_mut().unwrap();
        let next = run.next_up().unwrap();
        let max = run.rows()[next].max_hp.unwrap();
        run.run_command(Command::Health(next, Some(max / 2), Some(max)));
        next
    });
    let hurt = shell.read_run(|run| {
        let row = &run.rows()[hurt];
        (
            row.shown_name().to_owned(),
            row.hp().unwrap(),
            row.max_hp.unwrap(),
        )
    });
    let first = turns(&mut shell);
    let words = &first.iter().find(|(name, _)| *name == hurt.0).unwrap().1;
    let hp = [hurt.1.to_string(), format!("/{}", hurt.2)];
    for part in &hp {
        assert!(words.contains(part), "{part:?} in {words:?}");
    }
    shell.expect_unclipped(&*format!("Bloodied mark of {}", hurt.0));
    let marked = || {
        let mut marked = Vec::new();
        kit::probe::for_each_target(|name, _| {
            marked.extend(name.strip_prefix("Turn mark of ").map(str::to_owned));
        });
        marked
    };
    let current = |shell: &mut Shell| shell.read_run(|run| run.current_name().unwrap());
    assert_eq!(marked(), [current(&mut shell)]);
    let next_mark =
        |shell: &mut Shell, who: &str| {
            let mark = shell.expect_unclipped(&format!("Next mark of {who}"));
            assert!(
                shell
                    .expect_unclipped(&format!("turn of {who}"))
                    .contains(&mark.center())
            );
            // The chevron is thin enough for every pixel to be antialiased.
            let image = shell.screenshot();
            let c = crate::gui::theme::colors();
            assert!([1., 0.9, 0.8, 0.7].into_iter().any(|alpha| {
                shell.paints(&image, mark, c.page.blend(c.turn.next.opacity(alpha)))
            }));
        };
    next_mark(&mut shell, &hurt.0);
    shell.update_app(|app| app.encounters.run_mut().unwrap().next_turn());
    let second = turns(&mut shell);
    assert_eq!(marked(), std::slice::from_ref(&hurt.0), "the mark goes on");
    assert_eq!(
        second[0].0, hurt.0,
        "a small tile starts at the current turn"
    );
    let names = |turns: &[(String, String)]| {
        turns
            .iter()
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>()
    };
    let kept = first.len() - 1;
    assert_eq!(
        names(&first)[1..],
        names(&second)[..kept],
        "the others move up"
    );
    next_mark(&mut shell, &second[1].0);
    let (last, _) = second.last().unwrap();
    let summary = shell.expect_unclipped(&*format!("turn of {last}")).center();
    assert!(fight.contains(&summary));
    shell.click_at(summary);
    assert_eq!(shell.page(), Page::Run, "the summary opens the fight");
    shell.click("DM screen");
    let player = row_press(&mut shell, "table", "party", 1);
    shell.expect_index();
    shell.click(&player);
    assert_eq!(shell.page(), Page::Screen, "the tiles stay");
    let name = shell.read_app(|app| app.party.reader.members[1].name.clone());
    assert_eq!(
        shell.lookup_entry_name(),
        Some(name),
        "the sheet is in Lookup"
    );
    shell.expect_unclipped(&player);
    shell.capture("screen-play__03-player-in-lookup__1920x1080");
    shell.right_click(&player);
    shell.click(Query::menu("Pin…"));
    shell.expect_unclipped("Pin here");
    shell.press("escape");
    shell.right_click(&player);
    shell.click(Query::menu("Open in Party"));
    assert_eq!(shell.page(), Page::Party);
}

#[test]
fn fight_tile_keeps_the_copy_number_and_the_condition() {
    let narrow = NO_LOOKUP.replace(r#""cols": 3, "rows": 2"#, r#""cols": 2, "rows": 3"#);
    let views = crate::gui::harness::layouts("screen-fight", Seed::Campaign, |shell| {
        playing(shell);
        write_screen(shell, &narrow);
        shell.capture_layout("screen-fight");
        let words = shell.drawn_words();
        for number in ["1", "2"] {
            let name = format!("Cinder Wolf {number}");
            let row = shell.expect_unclipped(&format!("turn of {name}"));
            let drawn = words
                .iter()
                .find(|(word, at)| row.contains(&at.center()) && word.starts_with('C'));
            let (shown, _) = drawn.unwrap_or_else(|| panic!("{name} has no name in {row:?}"));
            assert!(
                shown.ends_with(&format!(" {number}")),
                "{name} reads {shown:?}"
            );
        }
        let row = shell.expect_unclipped("turn of Kestrel Dunmoor");
        let drawn = shell.drawn_in(row);
        assert!(
            drawn.contains("Kestrel") && drawn.contains("Poisoned") && drawn.contains("11/41"),
            "{drawn}"
        );
        shell.expect_unclipped("Bloodied mark of Kestrel Dunmoor");
        let sable = shell.expect_unclipped("turn of Sable Harrowgate");
        assert!(shell.drawn_in(sable).contains("+3"));
        let short = NO_LOOKUP.replace(r#""cols": 3"#, r#""cols": 2"#);
        write_screen(shell, &short);
        shell.capture_layout("screen-fight-short");
        let rows = turns(shell).len();
        let one = short.replace(r#""rows": 2"#, r#""rows": 1"#);
        write_screen(shell, &one);
        shell.update_app(|app| app.screen_kept.row_height = Some(112));
        shell.capture_layout("screen-fight-next");
        let tile = tile_box(shell, "fight");
        let footer = shell.drawn_in(tile);
        assert!(footer.contains("6 more"), "missing count in {footer}");
        if shell.size().width == px(960.) {
            let labels = shell.drawn_words();
            for (prefix, whole) in [
                ("Round 2 · ", "Round 2 · Cinder Wolf 2’s turn"),
                ("Next: ", "Next: Iselle Marrowind"),
            ] {
                let (short, at) = labels
                    .iter()
                    .find(|(text, at)| tile.contains(&at.center()) && text.starts_with(prefix))
                    .unwrap();
                assert!(short.contains('…'), "{short}");
                if prefix.starts_with("Round") {
                    assert!(short.ends_with(" 2"), "{short}");
                }
                // The strip can already have the full Next line.
                let count =
                    |shell: &mut Shell| shell.visible_words().filter(|s| s == whole).count();
                let before = count(shell);
                shell.hint_at(at.center(), whole);
                assert_eq!(count(shell), before + 1, "hint for {short}");
            }
            shell.update_app(|app| {
                let run = app.encounters.run_mut().unwrap();
                let wolf = crate::gui::pages::run::tests::index_in(run, "Cinder Wolf 1");
                for _ in 0..run.rows().len() {
                    if run.next_up() == Some(wolf) {
                        break;
                    }
                    run.next_turn();
                }
                assert_eq!(run.next_up(), Some(wolf));
            });
            shell.settle();
            let footer = shell.drawn_in(tile);
            assert!(
                footer.contains("Next: C") && footer.contains("… 1 "),
                "{footer}"
            );
            assert!(
                footer.contains("6 more") || footer.ends_with("+6"),
                "{footer}"
            );
        }
        (
            drawn.contains("Kestrel Dunmoor"),
            rows,
            footer.contains("Iselle Marrowind"),
        )
    });
    assert!(
        !views.narrow.2 && views.desktop.2,
        "the count leaves room for the full name"
    );
    assert!(
        !views.narrow.0 && views.desktop.0,
        "a wider row gives Kestrel her surname"
    );
    assert!(views.minimum.1 < views.desktop.1);
    assert!(views.desktop.1 < views.tall.1);
    assert_eq!((views.tall.1, views.full_4k.1), (8, 8), "the entire fight");
}

#[test]
fn the_next_turn_stays_in_the_tile_as_it_grows() {
    let short = NO_LOOKUP.replace(r#""cols": 3"#, r#""cols": 2"#);
    let sizes = crate::gui::harness::layouts("screen-fight-current", Seed::Campaign, |shell| {
        playing(shell);
        write_screen(shell, &short);
        shell.update_app(|app| {
            app.screen_kept.row_height = Some(60);
            let run = app.encounters.run_mut().unwrap();
            run.next_turn();
            run.next_turn();
            assert_eq!(run.current_name().as_deref(), Some("Kestrel Dunmoor"));
        });
        shell.capture_layout("screen-fight-current");
        let tile = tile_box(shell, "fight");
        let drawn = shell.drawn_in(tile);
        for part in ["11/41", "Poisoned", "Next: O", "6 more"] {
            assert!(drawn.contains(part), "missing {part} in {drawn}");
        }
        shell.expect_unclipped("Bloodied mark of Kestrel Dunmoor");
        let full = drawn.contains("Kestrel Dunmoor");
        shell.update_app(|app| app.screen_kept.row_height = None);
        shell.capture_layout("screen-fight-current-roomy");
        (full, turns(shell).len())
    });
    assert!(!sizes.narrow.0 && sizes.desktop.0, "the whole name fits");
    assert!(sizes.desktop.1 < sizes.tall.1, "more turns fit");

    let one = NO_LOOKUP.replace(r#""rows": 2"#, r#""rows": 1"#);
    let mut shell = playing_screen("screen-next-turn", SIZES[1], &one);
    for (step, extra) in [("open", 0), ("reminder", 32), ("advanced", 0)] {
        if step == "reminder" {
            shell.update_app(|app| {
                let run = app.encounters.run_mut().unwrap();
                let now = run.current().unwrap();
                run.run_command(Command::Condition(now, "Bless 10 rounds".into()));
            });
            shell.expect_unclipped("id:screen-table-5:fight-view-reminders");
        } else if step == "advanced" {
            shell.update_app(|app| {
                let run = app.encounters.run_mut().unwrap();
                run.undo();
                run.next_turn();
            });
        }
        let next = shell.read_run(|run| run.rows()[run.next_up().unwrap()].shown_name());
        for (height, rows) in [(112, 0), (116, 1), (140, 2)] {
            shell.update_app(|app| app.screen_kept.row_height = Some(height + extra));
            shell.settle();
            let tile = tile_box(&mut shell, "fight");
            let drawn = shell.drawn_in(tile);
            assert!(
                drawn.contains(&next),
                "{step} {height}: missing {next} in {drawn}"
            );
            assert_eq!(turns(&mut shell).len(), rows);
            assert!(drawn.contains("6 more"), "{step} {height}: {drawn}");
            shell.capture_step(&format!("screen-next-turn__{step}-{height}"));
        }
    }
    // Only two left. When one sits out, the same participant has both turns.
    shell.update_app(|app| {
        app.screen_kept.row_height = Some(112);
        let run = app.encounters.run_mut().unwrap();
        let keep = [run.current().unwrap(), run.next_up().unwrap()];
        for at in run.state().listed() {
            if !keep.contains(&at) {
                run.run_command(Command::Remove(at));
            }
        }
    });
    shell.settle();
    let tile = tile_box(&mut shell, "fight");
    let next = shell.read_run(|run| run.next_words().unwrap());
    let drawn = shell.drawn_in(tile);
    assert!(drawn.contains(&next) && !drawn.contains("more"), "{drawn}");
    shell.update_app(|app| {
        let run = app.encounters.run_mut().unwrap();
        run.run_command(Command::Presence(run.next_up().unwrap(), false));
        assert_eq!(run.current(), run.next_up());
    });
    shell.settle();
    let next = shell.read_run(|run| run.next_words().unwrap());
    let drawn = shell.drawn_in(tile);
    assert!(drawn.contains(&format!("{next} · 1 more")), "{drawn}");
}

/// A hit and three conditions on one player change only that player's row. The conditions have
/// names, and take the place of that player's last scores where the row is short.
#[test]
fn one_players_state_changes_one_row() {
    use super::super::tiles::party::MEASURED;
    for (size, cols, conditions) in [
        ((960., 640.), 2, "Bless +2"),
        ((960., 640.), 4, "Bless · Prone +1"),
        ((1200., 800.), 3, "Bless · Prone · Poisoned"),
        ((1920., 1080.), 4, "Bless · Prone · Poisoned"),
        ((1920., 1080.), 6, "Bless 10 · Prone · Poisoned"),
    ] {
        let name = format!("screen-one-row-{}-{cols}", size.0);
        let file = NARROW.replace(r#""cols": 2"#, &format!(r#""cols": {cols}"#));
        let mut shell = playing_screen(&name, size, &file);
        let row = row_press(&mut shell, "table", "party", 0);
        let others = |shell: &mut Shell| {
            let (tile, row) = (tile_box(shell, "party"), shell.expect_unclipped(&row));
            let texts = shell.texts().into_iter();
            let below =
                |at: &Bounds<Pixels>| tile.contains(&at.center()) && at.top() > row.bottom();
            let texts = texts.filter(|(_, at)| below(at));
            texts.collect::<Vec<_>>()
        };
        let before = others(&mut shell);
        MEASURED.set(0);
        shell.update_and_notify(|_| {});
        assert_eq!(MEASURED.get(), 0, "a quiet frame laid out the whole party");
        for name in ["Iselle", "Kestrel", "Oren", "Sable"] {
            let shown = before.iter().any(|(words, _)| words == name);
            assert!(shown, "{name} is in another row: {before:?}");
        }
        shell.update_app(|app| {
            let first = app.party.reader.members[0].name.clone();
            let run = app.encounters.run_mut().unwrap();
            let mut rows = run.rows().iter();
            let at = rows.position(|one| one.shown_name() == first).unwrap();
            run.run_command(Command::Damage(at, 40));
            for condition in ["Bless 10 rounds", "Prone", "Poisoned"] {
                run.run_command(Command::Condition(at, condition.into()));
            }
        });
        shell.expect_tile_text("party", conditions, "their names");
        assert!(MEASURED.get() >= 5, "a changed fight needs a fresh layout");
        MEASURED.set(0);
        shell.update_and_notify(|_| {});
        assert_eq!(MEASURED.get(), 0, "the new layout stays with its tile");
        shell.expect_tile_text("party", "Brannoch", "the whole first name");
        assert_eq!(others(&mut shell), before, "{name}");
        let size = format!("{}x{}", size.0, size.1);
        shell.capture(&format!("screen-one-row__{cols}-columns__{size}"));
    }

    // Two conditions in the same table. A long name still has its own column.
    let mut shell = playing_screen("screen-party-conditions", (1200., 800.), NO_LOOKUP);
    shell.update_app(|app| {
        app.screen_kept.row_height = Some(104);
        let run = app.encounters.run_mut().unwrap();
        let at = crate::gui::pages::run::tests::index_in(run, "Kestrel Dunmoor");
        run.run_command(Command::Condition(at, "Prone".into()));
        let reader = &mut app.party.reader;
        reader.members[2].name = "Kestrelia Dunmoor of the Western Reach".into();
        reader.glances_changed();
    });
    shell.settle();
    let row = row_press(&mut shell, "table", "party", 2);
    let row = shell.expect_unclipped(&row);
    let words = shell.drawn_in(row);
    for part in ["Kestrelia", "11/41", "PP 11", "AC 15", "Poisoned", "Prone"] {
        assert!(words.contains(part), "missing {part} in {words}");
    }
    shell.capture_step("screen-party-conditions__two");

    // Five players in two short rows of the grid: the name and the HP take the whole line, and a
    // condition still shows. A sixth player takes the place of none of them.
    let file = NARROW.replace(r#""rows": 5"#, r#""rows": 2"#);
    let mut shell = playing_screen("screen-party-tight", (960., 640.), &file);
    shell.update_app(|app| {
        app.screen_kept.row_height = Some(80);
        let first = app.party.reader.members[0].name.clone();
        let run = app.encounters.run_mut().unwrap();
        let mut rows = run.rows().iter();
        let at = rows.position(|one| one.shown_name() == first).unwrap();
        run.run_command(Command::Condition(at, "Prone".into()));
    });
    let whole = |shell: &mut Shell| shell.whole_rows("screen-row-press-table-5:party-view-");
    let row = row_press(&mut shell, "table", "party", 0);
    let row = shell.expect_unclipped(&row);
    let mark = shell.expect_unclipped("conditions Prone");
    assert!(row.contains(&mark.center()) && mark.size.width >= px(10.));
    let name = shell.text_bounds(|text| text == "Kestrel").unwrap();
    let kestrel = shell.expect_unclipped("conditions Poisoned");
    let left = shell.update(|_, window, _| {
        crate::gui::kit::measure::width(window, Type::Small, "Kestrel") + name.left()
    });
    assert!(
        left <= kestrel.left() + px(1.),
        "the mark leaves the name whole"
    );
    assert_eq!(whole(&mut shell), 5);
    let (title, rest) = (
        shell.expect_unclipped("tab Party"),
        shell.expect_unclipped("Rest party"),
    );
    let words = shell.update(|_, window, _| {
        crate::gui::kit::measure::width(window, Type::Group, "Party") + title.left()
    });
    assert!(
        words <= rest.left() && title.top() <= rest.center().y && rest.center().y <= title.bottom(),
        "the rest stands beside the whole title: {title:?} {rest:?}"
    );
    shell.capture("screen-party-tight__01-condition__960x640");
    let hp = shell.expect_text("58".into());
    assert!(
        mark.right() + XS <= hp.left(),
        "the mark leaves a gap before HP: {mark:?} {hp:?}"
    );
    shell.expect_unclipped("Brannoch Vale temporary HP");
    shell.update_app(|app| {
        let reader = &mut app.party.reader;
        let mut sixth = reader.members[4].clone();
        (sixth.id, sixth.name) = ("9100099".into(), "Tamsin Reed".into());
        reader.members.push(sixth);
        reader.glances_changed();
    });
    assert_eq!(whole(&mut shell), 5, "the players that fit stay");
    shell.capture("screen-party-tight__02-six__960x640");
    assert!(
        shell
            .drawn_words()
            .iter()
            .any(|(word, at)| row.contains(&at.center()) && word.starts_with('B')),
        "the scroll bar must leave Brannoch at least his initial"
    );

    tab_to(&mut shell, "alt-1", "Rest party");
    shell.expect_focus("Rest party");
    shell.capture("screen-party-tight__03-rest-hint__960x640");
    let hint = shell.expect_text("Rest party".into());
    let hp = shell.expect_unclipped("Brannoch Vale temporary HP");
    assert!(!hint.intersects(&hp), "{hint:?} over {hp:?}");
    let button = shell.expect_unclipped("Rest party");
    assert!(!hint.intersects(&button), "{hint:?} over {button:?}");
}

/// Read the painted name between Prep and Play. Notes can repeat it in the panel.
fn planned_title(shell: &mut Shell) -> String {
    let prep = shell.expect_unclipped("Prep");
    let play = shell.expect_unclipped("Play session");
    shell
        .drawn_words()
        .into_iter()
        .find_map(|(words, at)| {
            (at.left() >= prep.right()
                && at.right() <= play.left()
                && at.top() <= prep.center().y
                && prep.center().y <= at.bottom()
                && words.starts_with("Session "))
            .then_some(words)
        })
        .expect("the session title in the play bar")
}

/// The grid stands in each state of play. The bar over it says which session it shows.
#[test]
fn the_page_in_each_state_of_play() {
    let mut shell = at("screen-empty", SIZES[0]);
    shell.click("DM screen");
    shell.expect_painted("No session yet", "the bar");
    shell.expect_unclipped("tile Party");
    shell.capture("screen-empty__01-no-session__960x1080");
    write_screen(&mut shell, BROKEN);
    shell.expect_painted("Splat cannot read line 3 of DM screen.json.", "the fault");
    shell.expect_unclipped("New session");
    shell.capture("screen-empty__02-fault__960x1080");
    write_screen(&mut shell, TWO_GRIDS);
    shell.press("ctrl-2");
    shell.expect_grid("Notes", "a key shows a grid before play");
    shell.press("ctrl-1");

    // The form that the DM began stays through a change of page.
    shell.click("New session");
    shell.type_in("Session title", "Harbor raid");
    shell.replace_in("Date", "2025-12-24");
    shell.click_through(&["DM screen", "Continue session draft"]);
    let form = shell
        .update_app(|app| app.sessions.form.clone())
        .expect("the form");
    assert_eq!((&*form.title, &*form.date), ("Harbor raid", "2025-12-24"));
    shell.click("Create session");
    shell.update_app(|app| app.sessions.flush());
    let path = session_file(&mut shell);
    let before = fs::read(&path).unwrap();
    let id = shell.selected_session();
    let played = |shell: &mut Shell| shell.update_app(|app| app.sessions.gv_explicit_play());
    shell.expect_words("Planned");
    let play = "Play session";
    shell.click("DM screen");
    shell.expect_painted("Planned · 2025-12-24", "the state of the session");
    shell.capture("play-state__planned__960x1080");
    shell.press("ctrl-j");
    shell.expect_unclipped(play);
    shell.expect_unclipped("label:Paused 1");
    assert_eq!(planned_title(&mut shell), "Session 1: Harbor raid");
    shell.capture("play-state__beside-notes__960x1080");
    shell.press("ctrl-j");
    write_screen(&mut shell, super::current::TILES);
    let party = shell.expect_unclipped("tile Party");
    shell.click(play);
    let now = shell.expect_unclipped("tile Party");
    assert_eq!(now, party, "no tile moves when play starts");
    assert_eq!((shell.page(), played(&mut shell)), (Page::Screen, id));
    super::current::take(&mut shell, "wide", "Open threads");
    shell.click("Prep");
    shell.expect_words("In play");
    shell.expect_unclipped("Return to play");
    shell.capture("play-state__in-play__960x1080");
    shell.click("End play");
    assert_eq!((shell.page(), played(&mut shell)), (Page::Sessions, None));
    shell.expect_words("Played");
    shell.expect_words("Play of “Session 1: Harbor raid” ended.");
    shell.capture("play-state__ended__960x1080");
    // A look at another section before play does not change what the Undo gives back.
    let look = |shell: &mut Shell| {
        shell.click("DM screen");
        super::current::take(shell, "wide", "Secrets and clues");
    };
    look(&mut shell);
    shell.click_through(&["Session", "Resume play"]);
    assert_eq!((shell.page(), played(&mut shell)), (Page::Sessions, id));
    shell.click("Return to play");
    let section = |shell: &mut Shell| {
        shell.read_app(|app| {
            app.sessions
                .live_place()?
                .section
                .clone()
                .map(|at| at.words)
        })
    };
    assert_eq!(section(&mut shell).as_deref(), Some("Open threads"));
    shell.click("End play");
    assert_eq!((shell.page(), played(&mut shell)), (Page::Sessions, None));

    // It was played, and its date is past: both Play buttons ask, also with an open form.
    look(&mut shell);
    shell.click_through(&["Session", play]);
    shell.expect_contains("Its date is 2025-12-24.");
    shell.press("escape");
    shell.click_through(&["id:session-actions-button", "Rename…", "DM screen", play]);
    shell.expect_contains("Its date is 2025-12-24.");
    shell.capture("play-state__asks__960x1080");
    assert_eq!((shell.page(), played(&mut shell)), (Page::Screen, None));
    shell.click("id:play-question-new");
    assert_eq!(shell.page(), Page::Sessions);
    shell.type_in("Session title", "Storm");
    shell.click("Create session");
    let storm = shell.selected_session();
    assert_ne!(storm, id);
    let open = |shell: &mut Shell, id: Option<uuid::Uuid>| {
        shell.update_and_notify(|root| root.app.sessions.open(id.unwrap()));
    };
    open(&mut shell, id);
    shell.click_through(&["Play session", "Play again"]);
    assert_eq!((shell.page(), played(&mut shell)), (Page::Screen, id));
    let kept = section(&mut shell);
    let taken = Some("Secrets and clues");
    assert_eq!(kept.as_deref(), taken, "play starts with that look");
    shell.click("End play");
    shell.expect_unclipped("Resume play");
    open(&mut shell, storm);
    shell.click("Play session");
    assert_eq!((shell.page(), played(&mut shell)), (Page::Screen, storm));
    open(&mut shell, id);
    shell.click("Session");
    shell.expect_words("Played");
    shell.expect_no_target("Resume play", "another session is in play");
    shell.update_app(|app| app.sessions.flush());
    assert_eq!(
        fs::read(&path).unwrap(),
        before,
        "play does not edit the file"
    );
}

#[test]
fn a_paused_fight_resumes_from_the_screen() {
    let mut shell = at("resume-bar", SIZES[0]);
    new_session_on_page(&mut shell, "The ferry");
    shell.update_app(|app| app.sessions.gv_note_set("## Watch\n\nKeep the lantern.\n"));
    let session = shell.selected_session();
    shell.click_through(&["Play session", "End play", "DM screen"]);
    let path = shell.read_app(|app| app.encounters.paused_run().unwrap().path.clone());
    let bytes = fs::read(&path).unwrap();
    fs::remove_file(&path).unwrap();
    // A narrow bar has the fight in its menu before play.
    shell.click("More actions for this session");
    let resume = shell.target_starting("Resume fight · ");
    shell.click(&*resume);
    assert_eq!(play_places(&mut shell), [None, None], "no fight, no play");
    assert_eq!(
        shell.page(),
        Page::Screen,
        "the refusal shows where the DM asked"
    );
    shell.expect_painted("Splat cannot find", "the missing file is explained");
    shell.click_through(&["Session", "Resume play"]);
    assert_eq!(shell.explicit_play(), session, "End play keeps its Undo");
    shell.click("End play");
    fs::write(&path, bytes).unwrap();
    shell.update_app(read_fights);
    shell.click("DM screen");
    shell.expect_painted("Keep the lantern.", "the draft survives");
    // End and Enter take the last act of the menu.
    shell.click("More actions for this session");
    shell.expect_unclipped(Query::menu(&resume));
    shell.press("end enter");
    let open = shell.read_run(|run| run.path().map(ToOwned::to_owned));
    assert_eq!((shell.page(), open), (Page::Run, Some(path)));
    pause_after_folder_change(&mut shell);

    let mut shell = Shell::sized("resume-pick", Seed::LargeRosters, 960., 1080.);
    new_session_on_page(&mut shell, "The ferry");
    shell.click("DM screen");
    let menu = "More actions for this session";
    let names = [RUN, RUN_12, RUN_20].map(|name| format!("Resume fight · {name}"));
    shell.expect_unclipped("label:Paused 3");
    shell.click(menu);
    for name in &names {
        shell.expect_unclipped(Query::menu(name));
    }
    shell.capture("resume-pick__01-menu__960x1080");
    shell.press("escape");
    // The wide bar has one button for them. During play it offers no fight of another evening.
    shell.resize(SIZES[1].0, SIZES[1].1);
    shell.click("Paused fights 3");
    shell.expect_unclipped(Query::menu(RUN));
    shell.capture("resume-pick__02-button__1920x1080");
    shell.press("escape");
    shell.click("Play session");
    shell.expect_no_target("Paused fights 3", "old fights stay in Encounters");
    shell.resize(SIZES[0].0, SIZES[0].1);
    shell.expect_no_target(menu, "nor does the narrow bar, so it has no menu");
    shell.resize(SIZES[1].0, SIZES[1].1);
    let none = "No upcoming fights or groups.";
    shell.expect_tile_text("fights-and-groups", none, "the empty state");
    shell.expect_unclipped(in_table("fights-and-groups", "Open Session"));
    shell.click("End play");
    shell.click("DM screen");
    shell.choose_menu("Paused fights 3", RUN_12);
    let open = shell.read_run(|run| run.name.clone());
    assert_eq!((shell.page(), &*open), (Page::Run, RUN_12));
}

fn pause_after_folder_change(shell: &mut Shell) {
    let id = shell.read_run(|run| run.id());
    let path = shell.read_run(|run| run.path().unwrap().to_owned());
    let campaign = shell.campaign();
    let file = campaign.path.join("Campaign.md");
    let folder = campaign.path.join("Other fights");
    fs::create_dir(&folder).unwrap();
    let original = fs::read_to_string(&file).unwrap();
    #[cfg(unix)]
    {
        let alias = campaign.path.join("Same fights");
        std::os::unix::fs::symlink(path.parent().unwrap(), &alias).unwrap();
        let linked = original.replacen(
            "splat_schema: 2",
            "splat_schema: 2\nsplat_run_folder: Same fights",
            1,
        );
        let via_link = alias.join(path.file_name().unwrap());
        for (manifest, listed) in [(&linked, &via_link), (&original, &path)] {
            fs::write(&file, manifest).unwrap();
            shell.update_app(read_fights);
            let rows = shell.read_app(|app| app.encounters.saved_runs());
            shell.click_through(&["Fight menu", "Pause fight"]);
            assert!(
                !shell.read_app(|app| app.encounters.has_run()),
                "same folder"
            );
            assert_eq!(fs::read_to_string(&file).unwrap(), *manifest);
            assert_eq!(rows.unique(id).unwrap().path, *listed);
            assert_eq!(
                shell.read_app(|app| app.encounters.paused_run().unwrap().path.clone()),
                *listed
            );
            crate::gui::pages::run::tests_open::open_saved(shell, RUN);
            assert_eq!(shell.read_run(|run| run.id()), id);
            assert_eq!(
                shell.read_run(|run| run.path().unwrap().to_owned()),
                *listed
            );
        }
    }
    let synced = original.replacen(
        "splat_schema: 2",
        "splat_schema: 2\nsplat_run_folder: Other fights",
        1,
    );
    fs::write(&file, &synced).unwrap();
    shell.update_app(read_fights);
    assert_eq!(
        shell.read_app(|app| app.encounters.run_directory(&campaign)),
        Some(folder.clone())
    );
    let before = fs::read(&path).unwrap();
    shell.click_through(&["Fight menu", "Pause fight"]);
    assert!(
        shell.read_app(|app| app.encounters.has_run()),
        "Pause hid the saved fight"
    );
    shell.expect_contains(
        &path
            .strip_prefix(&campaign.path)
            .unwrap()
            .display()
            .to_string(),
    );
    shell.expect_unclipped("Open folder");
    shell.expect_unclipped("Pause and edit run folder");
    shell.capture_step("resume-bar__folder-changed");
    shell.press("escape");
    assert_eq!(shell.read_run(|run| run.id()), id);
    assert_eq!(fs::read(&path).unwrap(), before);
    shell.click_through(&["Fight menu", "Pause fight", "Pause and edit run folder"]);
    assert_eq!(shell.page(), Page::Campaign);
    assert_eq!(fs::read_to_string(&file).unwrap(), synced, "wait for Save");
    assert!(shell.read_app(|app| {
        app.encounters.folder(crate::CombatFolder::Runs) == Some("Encounter Runs")
    }));
    shell.resize(SIZES[1].0, SIZES[1].1);
    shell.click("Save run folder");
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
    let target = shell.read_app(|app| app.encounters.paused_run().unwrap().target());
    assert_eq!((&target.path, target.id), (&path, Some(id)));
    shell.show_page(Page::Encounters);
    shell.expect_unclipped(&format!("Resume fight for {RUN}"));
    shell.show_page(Page::Screen);
    shell.click("id:play-resume");
    assert_eq!(shell.read_run(|run| run.id()), id);
    assert_eq!(shell.read_run(|run| run.path().unwrap().to_owned()), path);
}

#[test]
fn closing_results_after_sync_names_the_original_file() {
    let mut shell = at("close-results-folder", SIZES[0]);
    crate::gui::pages::run::tests_open::open_saved(&mut shell, RUN);
    let id = shell.read_run(|run| run.id());
    let path = shell.read_run(|run| run.path().unwrap().to_owned());
    shell.click_through(&["Fight menu", "End fight…", "id:run-end-confirm"]);
    shell.advance_clock(std::time::Duration::from_secs(3));
    shell.settle();
    assert!(shell.read_run(|run| run.ended() && !run.needs_save()));

    let campaign = shell.campaign();
    let file = campaign.path.join("Campaign.md");
    let folder = campaign.path.join("Other fights");
    fs::create_dir(&folder).unwrap();
    let synced = fs::read_to_string(&file).unwrap().replacen(
        "splat_schema: 2",
        "splat_schema: 2\nsplat_run_folder: Other fights",
        1,
    );
    fs::write(&file, &synced).unwrap();
    shell.update_app(read_fights);
    let edit = "Another folder";
    let kind = crate::CombatFolder::Runs;
    shell.update_app(|app| app.encounters.set_folder(kind, edit));
    shell.click("Close fight");
    assert!(
        shell.read_app(|app| app.encounters.has_run()),
        "Close hid the results"
    );
    shell.expect_contains("see the results in History");
    shell.expect_contains(
        &path
            .strip_prefix(&campaign.path)
            .unwrap()
            .display()
            .to_string(),
    );
    shell.expect_unclipped("Open folder");
    shell.expect_unclipped("Close and edit run folder");
    shell.capture_step("close-results-folder__history");
    shell.click("Back to fight");
    assert_eq!(
        shell.read_app(|app| app.encounters.plan_blocked()),
        Some(crate::encounters::BLOCKED_BY_RUN),
        "a new fight must not quietly replace these results"
    );
    assert_eq!(shell.read_run(|run| run.id()), id);
    shell.click_through(&["Close fight", "Close and edit run folder"]);
    assert_eq!(shell.page(), Page::Campaign);
    assert!(shell.read_app(|app| app.encounters.folder(kind) == Some(edit)));
    assert_eq!(fs::read_to_string(&file).unwrap(), synced);
    assert_eq!(fs::read_dir(folder).unwrap().count(), 0);
    let saved = crate::encounter_run::Run::open(&path, campaign.id).unwrap();
    assert!(saved.ended() && saved.id() == id);
}

/// One row of tiles, with free room below.
pub(super) const THREE: &str = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
    { "id": "party", "col": 0, "row": 0, "cols": 4, "rows": 4, "tabs": [{ "id": "view", "kind": "party" }] },
    { "id": "fights", "col": 4, "row": 0, "cols": 4, "rows": 4, "tabs": [{ "id": "view", "kind": "encounters" }] },
    { "id": "clues", "col": 8, "row": 0, "cols": 4, "rows": 4, "tabs": [
        { "id": "view", "kind": "section", "heading": "Clues" }] } ] } ] }"#;

#[test]
fn the_scene_tab_follows_play_and_keeps_its_place() {
    const LAYOUT: &str = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
        { "id": "book", "col": 0, "row": 0, "cols": 7, "rows": 7, "tabs": [
            { "id": "search", "kind": "lookup" }, { "id": "live", "kind": "current-scene" }] },
        { "id": "pin", "col": 7, "row": 0, "cols": 5, "rows": 4, "tabs": [
            { "id": "fixed", "kind": "section", "heading": "Clues" }] } ] } ] }"#;
    let mut shell = world_at("screen-scene", SIZES[1]);
    crate::gui::pages::trackers::tests::race_in_play(&mut shell);
    for path in ["NPCs/Twin.md", "Old/Twin.md"] {
        shell.flat_note(path, "splat_type: npc", "Waits for the boat.");
    }
    shell.reload_index(None);
    new_session_on_page(&mut shell, "The voyage");
    let lines = "The river winds past the town.\n\n".repeat(48);
    let note = format!(
        "## Pier\n\nVisit [[Verori]].\n\n{lines}Ask [[Twin]].\n\n## Bridge\n\nCross at dusk.\n\n## Clues\n\nA brass key.\n"
    );
    shell.update_app(|app| app.sessions.gv_note_set(&note));
    shell.click("Play session");
    write_screen(&mut shell, LAYOUT);
    shell.click("tab Current section");
    shell.expect_index();
    let offset = |shell: &mut Shell| tab_state(shell, "book", |tab| tab.body.offset().y);
    shell.press("alt-1 end");
    let end = offset(&mut shell);
    assert!(end < px(0.));
    for (path, back) in [
        ("Old/Twin.md", "id:lookup-tile-back"),
        ("NPCs/Twin.md", "alt-left"),
    ] {
        let link = link_named(&mut shell, "book", "Twin");
        shell.click_at(link);
        shell.click(Query::link(&format!("Campaign · {path}")));
        shell.expect_entry("Twin", "the chosen note opens in the sibling tab");
        assert_eq!(
            shell.read_app(|app| app.lookup.current_id()),
            Some(splat::character::stable_id(path))
        );
        if back == "alt-left" {
            shell.press(back);
        } else {
            shell.click(back);
        }
        shell.expect_bounds("Tab actions for Pier", "Back returns after a choice");
        shell.expect_lookup(Place::Closed, "the sibling tab gave way");
        assert_eq!(offset(&mut shell), end, "{back} keeps the reading place");
    }
    // Cancelling the choice uncovers the old Lookup entry. Back still belongs to Pier.
    for cancel in ["Cancel", "escape"] {
        let link = link_named(&mut shell, "book", "Twin");
        shell.click_at(link);
        shell.expect_unclipped(Query::link("Campaign · Old/Twin.md"));
        if cancel == "escape" {
            shell.press(cancel);
        } else {
            shell.click(cancel);
        }
        shell.expect_entry("Twin", "the earlier note is back");
        shell.press("alt-left");
        shell.expect_bounds("Tab actions for Pier", "Back returns after cancelling");
        shell.expect_lookup(Place::Closed, "the sibling tab gave way");
        assert_eq!(offset(&mut shell), end);
    }
    // Ctrl+T uses the side panel when the Lookup tab is hidden.
    shell.click("tab Lookup");
    shell.press("ctrl-t");
    shell.click("History of Elapsed race time");
    shell.expect_lookup(Place::Tile, "the history opens in the sibling tab");
    assert!(shell.read_app(|app| app.lookup.reading_tracker_history()));
    let history = shell.read_app(|app| app.lookup.entry_visit());
    assert!(history.is_some());
    shell.click("tab Current section");
    shell.expect_lookup(Place::Closed, "the history stays behind Pier");
    for finish in ["Cancel", "escape", "covered", "Old/Twin.md"] {
        if finish == "covered" {
            shell.click("tab Lookup");
            shell.press("ctrl-t");
            assert!(shell.read_app(|app| app.lookup.on_trackers()));
            shell.click("tab Current section");
        }
        let link = link_named(&mut shell, "book", "Twin");
        shell.click_at(link);
        shell.expect_unclipped(Query::link("Campaign · Old/Twin.md"));
        match finish {
            "escape" => shell.press("escape"),
            "Cancel" | "covered" => shell.click("Cancel"),
            _ => shell.click(Query::link("Campaign · Old/Twin.md")),
        }
        if finish == "Old/Twin.md" {
            shell.expect_entry("Twin", "the choice replaced the history");
        } else {
            assert!(shell.read_app(|app| app.lookup.reading_tracker_history()));
            assert_eq!(shell.read_app(|app| app.lookup.entry_visit()), history);
        }
        shell.press("alt-left");
        shell.expect_bounds("Tab actions for Pier", "Back reopens the source tab");
        shell.expect_lookup(Place::Closed, "Back returns to Pier before Trackers");
        assert_eq!(offset(&mut shell), end);
    }
    shell.press("alt-1 home");
    let link = link_named(&mut shell, "book", "Verori");
    shell.click_at(link);
    shell.expect_entry("Verori", "a link opens the sibling Lookup tab");
    shell.click("id:lookup-tile-back");
    shell.expect_bounds("Tab actions for Pier", "Back returns");
    shell.expect_lookup(Place::Closed, "and opens no panel");

    shell.press("alt-1 pagedown");
    let page = offset(&mut shell);
    shell.press("home down");
    let line = offset(&mut shell);
    assert!(
        page < line && line < px(0.),
        "a page, then a line: {page:?} {line:?}"
    );
    // The tile goes to another grid and back, and stays on its line.
    let other = shell.update_app(|app| app.screen.add_grid("Grid 2").unwrap());
    for (from, to) in [("table", &*other), (&*other, "table")] {
        let key = crate::screen::TileKey {
            grid: from.into(),
            tile: "book".into(),
        };
        shell.update(|root, _, _| super::super::arrange::send_tile(root, &key, to).unwrap());
        shell.settle();
    }
    assert_eq!(offset(&mut shell), line, "the reading place goes with it");
    shell.click_through(&["Prep", "Return to play"]);
    assert_eq!(offset(&mut shell), line, "the page change keeps the place");
    let file = shell.screen_file();
    let held = file.read().unwrap();
    shell.click("Sections");
    shell.press("down enter");
    shell.expect_tile_text("book", "Cross at dusk.", "the next section");
    assert_eq!(
        offset(&mut shell),
        px(0.),
        "a new section starts at its top"
    );
    shell.expect_tile_text("pin", "A brass key.", "a pin does not follow");
    file.expect_bytes(&held, "the choice writes nothing");

    // Three tiles that fill the window: one gives two of its rows, and the others keep their size.
    let mut shell = at("screen-scene-three", crate::gui::WINDOW_SIZE);
    harbour(&mut shell);
    write_screen(&mut shell, THREE);
    let tiles = |shell: &mut Shell| ["party", "clues"].map(|tile| tile_box(shell, tile));
    let before = tiles(&mut shell);
    shell.click_through(&["Arrange", "Add tile", "Current section", "Done"]);
    let added = focused_tile(&mut shell).expect("the new tile");
    let place = place_of(&mut shell, &added).unwrap();
    assert_eq!((place.col, place.row, place.span.rows), (4, 2, 2));
    assert_eq!(tiles(&mut shell), before, "the others keep their size");
}

#[test]
fn a_scene_keeps_rolls_with_their_session() {
    use crate::gui::kit::{markdown, probe};
    const NOTE: &str = "## Travel\n\n<!-- splat:rolls key=trip dice=1d20 -->\n\n\
        | d20 | Trip |\n|---|---|\n| 1-10 | Rough. |\n| 11-20 | Clean. |\n";
    let mut shell = at("scene-rolls", SIZES[0]);
    new_session_on_page(&mut shell, "Upstream");
    let first = shell.selected_session();
    shell.update_app(|app| app.sessions.gv_note_set(NOTE));
    shell.click("Play session");
    write_screen(&mut shell, SCENE);
    let result = || {
        let start = format!("{}: ", markdown::ROLL_RESULT);
        probe::unique_name(|name| name.starts_with(&start))
    };
    shell.click("Your roll for Trip");
    shell.type_text("17");
    shell.press("enter");
    let rolled = result().expect("the first session's roll");
    shell.click("Your roll for Trip");
    shell.type_text("12");
    shell.click("End play");
    new_session(&mut shell, "Downstream");
    shell.update_app(|app| app.sessions.gv_note_set(NOTE));
    shell.click_through(&["Play session", "Your roll for Trip"]);
    shell.press("enter");
    assert_eq!(
        result(),
        None,
        "the next session has no result and no typed roll"
    );
    shell.click("End play");
    shell.update_and_notify(|root| root.app.sessions.select(first));
    shell.click("Play session");
    assert_eq!(result(), Some(rolled), "the first session keeps its result");
    shell.click("Your roll for Trip");
    shell.press("enter");
    let typed = result().expect("and its typed roll");
    assert!(typed.contains("12"), "{typed}");
}

#[test]
fn grids_have_dots_previews_and_their_own_place() {
    let deep = TWO_GRIDS.replace(r#""col": 5, "row": 0"#, r#""col": 5, "row": 30"#);
    let mut shell = playing_screen("screen-grids", SIZES[0], &deep);
    let dot = shell.expect_unclipped("Show grid “Notes”");
    assert!(dot.size.width >= MIN_TARGET && dot.size.height >= MIN_TARGET);
    shell.pointer_batch(vec![pointer::hover(dot.center())]);
    let preview = shell.expect_unclipped("preview Notes");
    assert!(preview.bottom() <= dot.top());
    shell.capture("screen-grids__01-preview__960x1080");
    shell.update(|root, window, cx| {
        let first = root.pages.screen.dots[0].clone();
        window.focus(&first, cx);
    });
    shell.press("tab");
    shell.expect_unclipped("preview Notes");

    shell.press("alt-2");
    let fight = shell.expect_unclipped("tile Fight");
    shell.click("Show grid “Notes”");
    shell.expect_painted("This tile needs a newer Splat.", "an unknown kind");
    shell.expect_bounds("tile Party", "the other tile works");
    shell.press("ctrl-1");
    assert_eq!(
        shell.expect_unclipped("tile Fight"),
        fight,
        "the grid's own place"
    );

    let repeated = TWO_GRIDS.replace(r#""Notes""#, r#""Table""#);
    write_screen(&mut shell, &repeated);
    shell.expect_unclipped("Show grid “2 · Table”");
    let long = "Table and the crossing of the long northern river";
    write_screen(&mut shell, &repeated.replace("Table", long));
    shell.click_through(&["Switch grid", "id:screen-grid-picker-notes"]);
    shell.expect_bounds("id:screen-tile-notes-tray-box", "the menu opens the second");
}

#[test]
fn keys_move_between_tiles_and_grids() {
    let mut shell = playing_screen("screen-keys", SIZES[1], TWO_GRIDS);
    let pane = |shell: &mut Shell| {
        shell.read_window(|window, _| crate::gui::kit::pane_step::keyboard_pane(window))
    };
    shell.press("alt-1 shift-f6 shift-f6");
    for want in [
        "screen-page",
        "screen-tile-table-party-pane",
        "screen-tile-table-fight-pane",
        "column-navigation",
        "run-strip",
    ] {
        shell.press("f6");
        assert_eq!(pane(&mut shell).as_deref(), Some(want));
        if want == "screen-tile-table-party-pane" {
            assert!(tile_has_keyboard(&mut shell, "party"));
        }
    }
    shell.press("shift-f6 shift-f6");
    assert!(tile_has_keyboard(&mut shell, "fight"), "Shift+F6 goes back");
    for key in ["shift-f10", "menu"] {
        shell.press(key);
        shell.expect_unclipped("Remove tab");
        shell.press("escape");
        assert!(
            tile_has_keyboard(&mut shell, "fight"),
            "{key} returns to its tile"
        );
    }
    for alt in [true, false] {
        hold_alt(&mut shell, alt);
        assert_eq!(
            shell.has_target("Tile number 1"),
            alt,
            "Alt shows the numbers"
        );
    }
    for (key, id) in [("alt-1", "party"), ("alt-2", "fight"), ("alt-9", "fight")] {
        shell.press(key);
        shell.expect_tile_focus(id, key);
    }
    for (key, grid) in [
        ("ctrl-pagedown", "Notes"),
        ("ctrl-pagedown", "Notes"),
        ("ctrl-pageup", "Table"),
        ("ctrl-2", "Notes"),
        ("ctrl-1", "Table"),
    ] {
        shell.press(key);
        shell.expect_grid(grid, key);
    }
    shell.press("alt-1 tab tab tab");
    shell.expect_row(0, "Tab reaches the rows after the title's controls");
    shell.press("down down up enter");
    let second = shell.read_app(|app| app.party.reader.members[1].name.clone());
    assert_eq!(shell.lookup_entry_name(), Some(second), "Enter reads it");
    assert_eq!(shell.page(), Page::Screen);
    shell.expect_row(1, "and the keyboard stays on the player");
    shell.press("alt-2 enter");
    assert_eq!(shell.page(), Page::Run, "Enter on the fight");

    // Lookup is a tab of the same tile: Back returns to the row of the player.
    const TABS: &str = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
        { "id": "both", "col": 0, "row": 0, "cols": 6, "rows": 6, "tabs": [
            { "id": "party", "kind": "party" }, { "id": "look", "kind": "lookup" }] } ] } ] }"#;
    shell.click("DM screen");
    write_screen(&mut shell, TABS);
    shell.click("tab Party");
    let members = shell.read_app(|app| {
        let members = app.party.reader.members.iter();
        members.map(|m| m.name.clone()).collect::<Vec<_>>()
    });
    shell.press("alt-1 down down enter");
    assert_eq!(shell.lookup_entry_name().as_ref(), Some(&members[1]));
    shell.click("id:lookup-tile-back");
    shell.expect_row(1, "Back returns to the player");
    shell.press("down enter");
    assert_eq!(shell.lookup_entry_name().as_ref(), Some(&members[2]));

    // Before play the bar and its menu have a way by keys too, and the keyboard is never lost.
    let mut shell = at("screen-keys-planned", SIZES[0]);
    planned_harbour(&mut shell, "The harbour", "At the pier");
    let session = shell.selected_session();
    shell.click("DM screen");
    write_screen(&mut shell, TWO_GRIDS);
    shell.press("alt-1 shift-f6");
    assert_eq!(pane(&mut shell).as_deref(), Some("screen-page"));
    let more = "More actions for this session";
    shell.expect_focus("Prep");
    for name in ["Play session", more] {
        shell.press("tab");
        shell.expect_focus(name);
    }
    shell.press("enter escape");
    shell.expect_focus(more);
    shell.press("ctrl-j");
    assert!(shell.notes_open(), "the notes open beside the bar");
    shell.press("ctrl-j");
    assert!(!shell.notes_open());
    shell.expect_focus(more);
    shell.press("shift-tab enter");
    let now = (shell.page(), shell.explicit_play());
    assert_eq!(now, (Page::Screen, session), "Enter plays the session");
    shell.press("alt-1");
    shell.expect_tile_focus("party", "and the keys of the page go on");
}

/// Beside a panel in the least window the tiles are in one column, in reading order. Arrange keeps
/// the grid.
#[test]
fn a_narrow_page_has_its_tiles_in_one_column() {
    let party = r#""rows":8,"tabs":[{"id":"view","kind":"party"}]"#;
    let file = placement::TALL.replace(party, &party.replace('8', "2"));
    assert_ne!(file, placement::TALL);
    let mut shell = playing_screen("screen-narrow", (960., 640.), &file);
    let handle = shell.update(|root, _, _| root.pages.screen.grid("table").scroll.clone());
    let boxes =
        |shell: &mut Shell| ["fights", "party", "clues", "names"].map(|tile| tile_box(shell, tile));
    shell.press("alt-4");
    let before = (handle.offset(), boxes(&mut shell));
    assert!(before.1[0].right() < before.1[1].left(), "two columns");
    shell.press("ctrl-k");
    assert!(side_panel(&mut shell));
    for pair in boxes(&mut shell).windows(2) {
        let same = (pair[0].left(), pair[0].size.width) == (pair[1].left(), pair[1].size.width);
        assert!(same && pair[0].bottom() <= pair[1].top(), "{pair:?}");
    }
    assert_eq!(handle.max_offset().x, px(0.), "nothing is at the side");
    let (seen, _) = placement::in_view(&mut shell);
    assert!(seen.iter().any(|(tile, _)| tile == "names"), "{seen:?}");
    shell.expect_unclipped("Arrange");
    shell.capture("screen-narrow__01-lookup__960x640");
    shell.press("escape");
    let after = (handle.offset(), boxes(&mut shell));
    assert_eq!(after, before, "a closed panel gives the page back");
    shell.press("ctrl-k alt-1");
    assert_eq!(handle.offset(), gpui::Point::default());
    shell.press("alt-2");
    let place = handle.offset();
    let over = tile_box(&mut shell, "party").center();
    let delta = gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-60.0)));
    shell.scroll(over, delta, Modifiers::default());
    assert_eq!(handle.offset(), place, "the wheel stays in the tile");
    let alt = Modifiers {
        alt: true,
        ..Default::default()
    };
    shell.scroll(over, delta, alt);
    assert!(handle.offset().y < place.y, "Alt+wheel moves the grid");
    shell.press("alt-pagedown");
    assert_eq!(handle.offset().x, px(0.), "and nothing goes to the side");
    shell.click("Arrange");
    shell.press("alt-pagedown");
    assert!(handle.offset().x < px(0.0), "Arrange pans its columns");
    let was = handle.offset().x;
    let back = gpui::ScrollDelta::Pixels(gpui::point(px(40.0), px(0.0)));
    let tile = handle.bounds().center();
    shell.scroll(tile, back, Modifiers::default());
    assert!(
        handle.offset().x > was,
        "and so does a sideways swipe over a tile"
    );
}

/// Tiles at their least size beside a tile with more tabs than its line has room for.
pub(super) const CROWDED: &str = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
  { "id": "party", "col": 0, "row": 0, "cols": 2, "rows": 2, "tabs": [{ "id": "view", "kind": "party" }] },
  { "id": "fight", "col": 2, "row": 0, "cols": 2, "rows": 1, "tabs": [{ "id": "view", "kind": "run" }] },
  { "id": "quick", "col": 2, "row": 1, "cols": 2, "rows": 1, "tabs": [{ "id": "view", "kind": "quick-actions" }] },
  { "id": "plan", "col": 0, "row": 2, "cols": 4, "rows": 3, "tabs": [{ "id": "view", "kind": "encounters" }] },
  { "id": "notes", "col": 4, "row": 0, "cols": 4, "rows": 5, "tabs": [
    { "id": "clues", "kind": "section", "heading": "Secrets and clues" },
    { "id": "threads", "kind": "section", "heading": "Open threads" },
    { "id": "rolls", "kind": "rolls" } ] },
  { "id": "log", "col": 8, "row": 0, "cols": 4, "rows": 5, "tabs": [
    { "id": "log", "kind": "section", "heading": "What happened" },
    { "id": "gate", "kind": "section", "heading": "The battle at the eastern gate" } ] } ] } ] }"#;

/// The Party tile with room below its title for the words that say where the HP is from.
const NARROW: &str = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
  { "id": "party", "col": 0, "row": 0, "cols": 2, "rows": 5, "tabs": [{ "id": "view", "kind": "party" }] } ] } ] }"#;

/// Two headings beside the current section. At 960 the names fit with the status icon.
const SECTIONS: &str = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
  { "id": "live", "col": 0, "row": 0, "cols": 6, "rows": 6, "tabs": [{ "id": "view", "kind": "current-scene" }] },
  { "id": "log", "col": 6, "row": 0, "cols": 6, "rows": 6, "tabs": [
    { "id": "view", "kind": "section", "heading": "What happened" },
    { "id": "threads", "kind": "section", "heading": "Open threads" } ] } ] } ] }"#;

/// The six sizes of the starter grid, which has every place a table starts with. No tile moves
/// when play starts.
#[test]
fn starter_grid_layout() {
    let views = crate::gui::harness::layouts("screen-starter", Seed::Campaign, |shell| {
        let places = |shell: &mut Shell| {
            let names = ["Party", "Fights and groups", "Current section"];
            let names = names.into_iter().chain(["What happened", "Lookup"]);
            names.map(|name| tile(shell, name)).collect::<Vec<_>>()
        };
        let title = "The long night at the harbour of the Burning Shrine";
        planned_harbour(shell, title, "At the pier below the old lighthouse");
        shell.update_app(|app| {
            app.sessions
                .add_saved_to_plan(Ok("[[Shrine of Cinders]]".into()))
        });
        shell.click("DM screen");
        for name in ["Prep", "Play session", "More actions for this session"] {
            shell.expect_unclipped(name);
        }
        if shell.size().width == px(960.) {
            shell.expect_unclipped("label:Paused 1");
        }
        shell.capture_layout("screen-planned");
        let mark = section_strip(shell, "what-happened", "Rolls", "Play to edit");
        assert!(tile_box(shell, "what-happened").contains(&mark.center()));
        shell.hint_at(mark.center(), "Play this session to write here.");
        shell.expect_tile_text(
            "current-scene",
            "The tide is turning.",
            "prose without a task",
        );
        for lock in ["Play to edit", "Tasks locked", "Read-only"] {
            assert!(
                in_table("current-scene", lock).starting().is_none(),
                "{lock}"
            );
        }
        assert!(shell.expect_hp_on_one_line("/62") > 0, "the temporary HP");
        let before = places(shell);
        // The Notes panel leaves the least room for the page.
        shell.press("ctrl-j");
        assert!(shell.notes_open());
        shell.expect_unclipped("Close Notes");
        let beside = places(shell);
        shell.capture_layout("screen-planned-beside-notes");
        let bar = (planned_title(shell).chars().count(), beside[0].size.height);
        shell.click("Play session");
        assert_eq!(shell.explicit_play(), shell.selected_session());
        assert_eq!(places(shell), beside, "play moves no tile beside a panel");
        shell.press("ctrl-j");
        shell.expect_unclipped("End play");
        shell.capture_layout("screen-starter");
        assert_eq!(places(shell), before, "play moves no tile");
        let party = tile(shell, "Party");
        let scene = tile(shell, "Current section");
        let log = tile(shell, "What happened");
        let lookup = tile(shell, "Lookup");
        let fights = tile(shell, "Fights and groups");
        assert!(party.right() < scene.left() && scene.right() < lookup.left());
        assert!(fights.top() > party.bottom() && lookup.top() > log.bottom());
        let ends = [fights.bottom(), scene.bottom(), lookup.bottom()];
        assert_eq!(ends, [ends[0]; 3], "each part has the whole height");
        assert_eq!(scene.top(), party.top(), "the section has the most room");
        for name in [
            "tile Lookup",
            "tab Current section",
            "tab What happened",
            "Arrange",
        ] {
            shell.expect_unclipped(name);
        }
        // The Party tile has all its players. With more room it says more, then its type grows.
        let rows = [0, 4].map(|at| {
            let row = row_press(shell, "table", "party", at);
            shell.expect_unclipped(&row)
        });
        let players = shell.whole_rows("screen-row-press-table-5:party-view-");
        assert_eq!(players, 5, "each player");
        let kestrel = row_press(shell, "table", "party", 2);
        let kestrel = shell.expect_unclipped(&kestrel);
        let words = shell.drawn_in(kestrel);
        for part in ["Kestrel", "11/41", "Poisoned", "PP 11", "AC 15"] {
            assert!(words.contains(part), "missing {part} in {words}");
        }
        for part in [
            "Kestrel Dunmoor AC",
            "Kestrel Dunmoor PP",
            "conditions Poisoned",
        ] {
            assert!(kestrel.contains(&shell.expect_unclipped(part).center()));
        }
        let line = |shell: &mut Shell, words: &str| {
            let at = shell.text_bounds(|text| text.starts_with(words));
            at.unwrap_or_else(|| panic!("{words:?} is drawn"))
                .size
                .height
        };
        let type_sizes = [
            rows[1].size.height,
            line(shell, "Brannoch"),
            line(shell, "The tide is turning."),
        ];
        let first = shell.read_app(|app| app.party.reader.members[0].name.clone());
        let insight = shell.has_target(&format!("{first} Ins"));

        let menu = "Tab actions for Party";
        tab_to(shell, "alt-1", menu);
        shell.expect_focus(menu);
        shell.capture_layout("screen-party-tab-hint");
        let hint = shell.expect_text("Tab actions".into());
        let armor = shell.expect_unclipped(&format!("{first} AC"));
        assert!(!hint.intersects(&armor), "{hint:?} over {armor:?}");
        let button = shell.expect_unclipped(menu);
        assert!(!hint.intersects(&button), "{hint:?} over {button:?}");

        shell.expect_no_target("Play to edit", "the session is in play");
        shell.press("ctrl-j");
        shell.type_text("The bells rang.");
        let edited = section_strip(shell, "what-happened", "Rolls", "Edited");
        shell.capture_layout("screen-log-edit");
        shell.press("ctrl-s");
        let saved = section_strip(shell, "what-happened", "Rolls", "Saved");
        assert_eq!(edited, saved);
        assert_eq!(places(shell), before);
        shell.press("ctrl-j");

        write_screen(shell, NARROW);
        shell.capture_layout("screen-party-source");
        if shell.size().width == px(1200.) {
            let row = row_press(shell, "table", "party", 2);
            let row = shell.expect_unclipped(&row);
            let drawn = shell.drawn_in(row);
            for part in ["Kestrel", "11/41", "Poisoned", "PP 11", "AC 15"] {
                assert!(drawn.contains(part), "missing {part} in {drawn}");
            }
            let name = shell.expect_text("Kestrel".into());
            let condition = shell.expect_unclipped("conditions Poisoned");
            assert!(name.right() <= condition.left() && condition.top() < name.bottom());
            for part in ["Kestrel Dunmoor AC", "Kestrel Dunmoor PP"] {
                assert!(row.contains(&shell.expect_unclipped(part).center()));
            }
        }
        let title = shell.expect_unclipped("tab Party");
        let source = shell.text_bounds(|text| text.ends_with(" ago"));
        let source = source.expect("where the HP is from");
        // Its icon can stand before the words.
        let below = source.top() >= title.bottom();
        assert!(
            !below || source.left() <= title.left() + kit::status::ICON_WIDTH + XS,
            "{source:?} {title:?}"
        );
        if !shell.has_target("Short rest") {
            shell.expect_unclipped("Rest party");
        }

        write_screen(shell, &NARROW.replace(r#""cols": 2"#, r#""cols": 3"#));
        shell.capture_layout("screen-party-rests");
        shell.expect_tile_text(
            "party",
            "3 h ago",
            "a wider tile keeps the age with the source",
        );
        let players = shell.read_app(|app| {
            let members = app.party.reader.members.iter();
            members.map(|m| m.name.clone()).collect::<Vec<_>>()
        });
        for player in &players {
            shell.expect_unclipped(&format!("{player} PP"));
        }
        let rows = shell.whole_rows("screen-row-press-table-5:party-view-");
        assert_eq!((rows, players.len()), (5, 5));
        let rests = ["Short rest", "Long rest"].map(|rest| {
            let shown = shell.has_target(rest);
            shown.then(|| shell.expect_unclipped(rest)).is_some()
        });
        if !rests[0] {
            shell.expect_unclipped("Rest party");
        }

        write_screen(shell, CROWDED);
        shell.press("alt-5");
        shell.capture_layout("screen-crowded");
        let party = words_in(shell, "party");
        let all = shell.whole_rows("screen-row-press-table-5:party-view-") == 5;
        assert!(all, "players first: {party}");
        for (player, amount) in [("Brannoch Vale", "+5"), ("Sable Harrowgate", "+3")] {
            let temp = shell.expect_unclipped(&format!("{player} temporary HP"));
            assert!(
                shell.texts().iter().any(|(words, at)| {
                    temp.contains(&at.center()) && words.starts_with(amount)
                }),
                "{player} must show {amount}"
            );
        }
        let whole = ["Rolls", "Open threads", "The battle at the eastern gate"].map(|name| {
            let at = shell.unique_text(|text, _| text == name);
            let drawn = at.expect("the name of the tab").1.size.width;
            shell.update(|_, window, _| {
                let whole = crate::gui::kit::measure::width(window, Type::Group, name);
                drawn >= whole - px(1.)
            })
        });
        click_in(shell, "notes", "Add tab");
        shell.capture_layout("screen-add-tab");
        let first = ["Entry", "Section"].map(|kind| shell.expect_unclipped(Query::menu(kind)));
        assert!(first[0].top() < first[1].top());
        // Of the other kinds, the ones that this grid does not have come first.
        let kinds = ["Due", "Party", "Rolls"];
        let kinds = kinds.map(|kind| shell.expect_bounds(Query::menu(kind), "the kind").top());
        assert!(first[1].top() < kinds[0] && kinds.is_sorted(), "{kinds:?}");
        let page = shell.expect_bounds("screen-grid", "the grid").size.height;
        assert!(scene.size.height > page * 0.8, "{page:?} {scene:?}");

        shell.press("escape");
        let words = note_words(shell).replace("The tide is turning.", "- [ ] Ring the bell.");
        let words = format!("{words}\n\n## Open threads\n### At the quay\n\nWhere is the ferry?\n");
        load_note(shell, &words);
        write_screen(shell, SECTIONS);
        shell.click_through(&["End play", "DM screen"]);
        shell.capture_layout("screen-section-locks");
        shell.expect_unclipped(in_table("live", "Open task: Ring the bell."));
        let lock = shell.expect_unclipped(in_table("live", "Tasks locked"));
        if shell.size().width >= px(1920.) {
            shell.expect_tile_text("live", "Tasks locked", "a wide title has the words");
        }
        for name in ["Sections", "Add tab"] {
            shell.expect_unclipped(in_table("live", name));
        }
        section_strip(shell, "log", "Open threads", "Play to edit");
        shell.hint_at(lock.center(), "Play this session to change tasks.");
        let buttons = ["Previous section", "Next section", "Open note"];
        if shell.size().width == px(960.) {
            click_in(shell, "live", "Sections");
            for button in buttons {
                shell.expect_unclipped(Query::menu(button));
            }
            shell.press("escape");
        } else {
            for button in buttons {
                shell.expect_unclipped(in_table("live", button));
            }
        }
        // A pinned section starts with a subheading immediately under the hidden parent.
        click_in(shell, "log", "tab Open threads");
        let positions = |shell: &mut Shell| {
            let tile = tile_box(shell, "log");
            ["At the quay", "Where is the ferry?"].map(|text| {
                let at = shell.expect_text(in_table("log", text));
                assert!(tile.contains(&at.center()));
                at.top() - tile.top()
            })
        };
        shell.capture_layout("screen-section-reading");
        let reading = positions(shell);
        shell.click("Play session");
        shell.expect_no_target("Tasks locked", "the task can change");
        shell.capture_layout("screen-section-writing");
        assert_eq!(
            positions(shell),
            reading,
            "play keeps the first two lines in place"
        );
        let section = tile_box(shell, "log").size;
        let prose = shell
            .expect_text(in_table("log", "Where is the ferry?"))
            .size
            .height;
        shell.click("Arrange");
        shell.capture_layout("screen-section-arranging");
        assert_eq!(positions(shell), reading, "Arrange shows the same editor");
        shell.click("Done");
        let handle = editor(shell, "log").unwrap();
        let blank = words.find("\nWhere is the ferry?").unwrap();
        shell.update(|_, window, cx| {
            handle.focus(window, cx);
            handle.set_caret(blank, window, cx);
        });
        shell.type_text("Ask Hobb.");
        let mut typed = words.clone();
        typed.insert_str(blank, "Ask Hobb.");
        shell.expect_note(&typed, "the real blank below the heading is editable");
        shell.press("ctrl-z escape");
        shell.expect_note(&words, "Undo puts back the blank line");
        click_in(shell, "log", "tab What happened");
        shell.press("ctrl-j");
        shell.type_text("Storm.");
        let edited = section_strip(shell, "log", "Open threads", "Edited");
        shell.capture_layout("screen-section-tabs");
        assert_eq!(edited, section_strip(shell, "log", "Open threads", "Saved"));

        let (scene, lookup) = (scene.size.width, scene.size.height);
        (
            scene, lookup, whole, below, rests, type_sizes, insight, section, prose, bar,
        )
    });
    let bar = views.map(|view| view.9);
    assert!(
        bar.narrow.0 < bar.desktop.0,
        "more of the session title: {bar:?}"
    );
    assert!(
        bar.minimum.1 < bar.narrow.1 && bar.desktop.1 < bar.tall.1,
        "room below the bar: {bar:?}"
    );
    assert!(views.minimum.7.height < views.narrow.7.height);
    assert!(views.compact.7.width < views.desktop.7.width);
    assert!(views.desktop.7.height < views.full_4k.7.height);
    assert!(
        views.compact.8 < views.full_4k.8,
        "a wide section has larger words"
    );
    let [small, medium, large] =
        [&views.compact, &views.desktop, &views.full_4k].map(|view| view.5);
    assert!(
        !views.compact.6 && views.desktop.6,
        "a wider Party tile has the insight of each player"
    );
    assert!(
        small[0] < medium[0] && small[1] < medium[1],
        "the rows and the names of the party grow: {small:?} {medium:?}"
    );
    assert_eq!(
        medium[..2],
        large[..2],
        "the largest size comes at 1920 × 1080"
    );
    assert_eq!(
        [small[2], medium[2], large[2]],
        [px(24.), px(24.), px(27.)],
        "the words of a section grow when the tile is wider than their lines"
    );
    assert!(views.minimum.1 < views.narrow.1);
    assert!(views.compact.0 < views.desktop.0 && views.compact.1 < views.desktop.1);
    assert!(views.tall.0 < views.full_4k.0);
    assert!(
        views.minimum.3 && !views.full_4k.3,
        "the source is under the title, then beside it"
    );
    let rests = views.map(|view| view.4);
    assert_eq!((rests.minimum, rests.narrow), ([false; 2], [false; 2]));
    assert!(
        [rests.compact, rests.desktop, rests.tall, rests.full_4k] == [[true; 2]; 4],
        "from the default width three columns have room for both rests"
    );
    // A name is cut only in a line that has no room for all of them, and a long one gives way first.
    assert_eq!(views.minimum.2, [true, false, false]);
    assert_eq!(views.compact.2, [true, true, false]);
    assert_eq!(views.desktop.2, [true; 3]);
    assert_eq!(views.full_4k.2, [true; 3]);
}

#[test]
fn scene_task_keys_require_the_checkbox_or_its_undo() {
    let mut shell = at("scene-task-keys", SIZES[1]);
    harbour(&mut shell);
    write_screen(
        &mut shell,
        r#"{ "version": 2, "grids": [
        { "id": "table", "name": "Table", "tiles": [
            { "id": "scene", "col": 0, "row": 0, "cols": 6, "rows": 4, "tabs": [
                { "id": "live", "kind": "current-scene" }] }] },
        { "id": "notes", "name": "Notes", "tiles": [
            { "id": "book", "col": 0, "row": 0, "cols": 6, "rows": 4, "tabs": [
                { "id": "party", "kind": "party" }, { "id": "live", "kind": "current-scene" }] }] }] }"#,
    );
    let note = format!(
        "## At the pier\n\n- [ ] Warn the clerk.\n\n{}",
        "Waves.\n\n".repeat(80)
    );
    let done = note.replace("[ ]", "[x]");
    shell.update_and_notify(|root| root.app.sessions.gv_note_set(&note));
    shell.click("Open task: Warn the clerk.");
    shell.expect_unclipped("Done task: Warn the clerk.");
    shell.click(Query::under("current-result", "Dismiss this message"));
    shell.press("ctrl-2 alt-1");
    shell.expect_grid("Notes", "the copy is behind Party");
    shell.expect_no_target("Done task: Warn the clerk.", "hidden tab");
    shell.expect_no_target(
        "Undo task “Warn the clerk.” in “At the pier”",
        "the result is closed",
    );
    shell.press("ctrl-z");
    shell.expect_note(&done, "the first press only names the hidden task");
    shell.expect_contains("Press again to undo.");
    shell.press("shift-f10 escape ctrl-z");
    shell.expect_note(&done, "the menu ended confirmation");
    shell.expect_contains("Press again to undo.");
    shell.press("ctrl-z");
    shell.expect_note(&note, "the second press undoes");
    shell.press("ctrl-shift-z");
    shell.expect_note(&note, "Redo also asks");
    shell.expect_contains("Press again to redo.");
    shell.click("tab Current section");
    shell.expect_unclipped("Open task: Warn the clerk.");
    shell.press("alt-1 ctrl-shift-z");
    shell.expect_note(&done, "a visible second copy is enough");
    shell.press("alt-1 end");
    shell.settle();
    assert!(tab_state(&mut shell, "book", |tab| tab.body.offset().y) < px(0.));
    shell.press("ctrl-z");
    shell.expect_note(&done, "the box scrolled out of sight");
    shell.expect_contains("Press again to undo.");
    shell.press("ctrl-1 alt-1 ctrl-z");
    shell.expect_note(&note, "one press in the original grid");
}

#[test]
fn the_starter_grid_is_ready_to_write() {
    let mut shell = at("screen-starter-acts", (960., 640.));
    harbour(&mut shell);
    let height = tile_box(&mut shell, "party").size.height;
    let note = "## At the pier\n\n- [ ] Warn the clerk.\n\n## What happened\n\nThe ferry left.";
    shell.update_and_notify(|root| root.app.sessions.gv_note_set(note));
    let place = shell.expect_unclipped("Open task: Warn the clerk.");
    shell.click("Open task: Warn the clerk.");
    let ticked = shell.expect_unclipped("Done task: Warn the clerk.");
    assert_eq!(ticked, place, "a tick moves no words");
    shell.expect_note(&note.replace("[ ]", "[x]"), "a task in the scene");
    shell.capture("undo__current-task__960x640");
    shell.press("ctrl-z");
    shell.expect_note(note, "the tick is the latest step");
    shell.press("ctrl-shift-z");
    shell.click("Recent actions");
    shell.click_starting("Undo task");
    shell.expect_note(note, "and its Undo");
    let other = "## At sea\n\n- [x] Warn the clerk.\n";
    let both = format!("{note}\n\n{other}");
    shell.update_and_notify(move |root| root.app.sessions.gv_note_set(&both));
    shell.click("Open task: Warn the clerk.");
    for changed in [
        other.to_owned(),
        "## At the pier\n\n- [x] Warn the clerk.\n- [x] Warn the clerk.\n".into(),
    ] {
        let words = changed.clone();
        shell.update_and_notify(move |root| root.app.sessions.gv_note_set(&words));
        shell.click_starting("Undo task");
        shell.expect_note(&changed, "a different scene or two tasks leave both alone");
    }
    shell.expect_unclipped("Undo task “Warn the clerk.” in “At the pier”");
    shell.update_and_notify(|root| root.app.sessions.gv_note_set(note));
    shell.press("ctrl-j");
    shell.type_text("Late.");
    shell.expect_note(&format!("{note}\n\nLate."), "the log takes the words");
    shell.expect_index();
    shell.press("left ctrl-k");
    shell.type_text("goblin");
    assert!(shell.read_app(|app| app.lookup.results_shown()));
    shell.press("escape");
    shell.expect_tile_focus("lookup", "the first Escape closes the list");
    assert!(!shell.read_app(|app| app.lookup.results_shown()));
    shell.press("escape");
    shell.type_text(" again");
    shell.expect_note(&format!("{note}\n\nLate again."), "back at the caret");
    shell.press("ctrl-k ctrl-k enter escape");
    shell.type_text(" now");
    shell.expect_note(
        &format!("{note}\n\nLate again now."),
        "back from the reader",
    );
    shell.capture("screen-starter__lookup-return__960x640");
    // Another tile takes the keyboard. The way back to the first one ends.
    shell.press("ctrl-k alt-1");
    shell.click(crate::lookup::SEARCH_NAME);
    shell.press("escape escape");
    shell.expect_tile_focus("lookup", "the DM left What happened");
    shell.press("alt-3 enter ctrl-end");
    assert!(!shell.notes_open(), "with no docked panel");
    // A field on the page usually gives Escape to the Notes panel after it loses focus.
    // The Lookup tile must first finish the search and return to What happened.
    shell.update_app(|app| app.sessions.notes_open = true);
    shell.press("alt-3 enter ctrl-end");
    shell.type_text(" Dusk.");
    shell.press("left ctrl-k ctrl-a");
    shell.type_text("wolf");
    assert!(shell.read_app(|app| app.lookup.results_shown()));
    shell.press("escape");
    shell.expect_tile_focus("lookup", "the search keeps focus beside Notes");
    assert!(!shell.read_app(|app| app.lookup.results_shown()));
    shell.press("escape");
    shell.expect_tile_focus("what-happened", "back beside Notes");
    shell.type_text(" fell");
    assert!(note_words(&mut shell).ends_with(" Dusk fell."));
    assert!(shell.notes_open());
    shell.click("Close Notes");
    assert!(shell.read_app(|app| !app.screen.file().unwrap().exists()));
    click_in(&mut shell, "current-scene", "Add tab");
    shell.click(Query::menu("Party"));
    let mut shell = shell.reopen("screen-starter-acts");
    shell.click("Resume session");
    let now = tile_box(&mut shell, "party").size.height;
    assert_eq!(now, height, "the first saved tab keeps the row height");
}

#[test]
fn a_wrong_file_stops_only_the_page() {
    // The file breaks while the DM reads at its end.
    let size = crate::gui::WINDOW_MIN_SIZE;
    let mut shell = playing_screen("screen-unreadable", size, placement::TALL);
    shell.press("alt-4");
    let tile = focused_tile(&mut shell).unwrap();
    for (width, height) in [(1920., 1080.), (960., 640.)] {
        shell.resize(width, height);
        let at = tile_box(&mut shell, &tile);
        assert!(at.top() >= px(0.) && at.bottom() <= px(height), "{at:?}");
    }
    // The same beside Notes, after the DM went to another tile there, and when Notes closes.
    shell.resize(1920., 640.);
    shell.update_app(|app| app.sessions.notes_open = true);
    shell.press("alt-1 alt-4");
    assert!(side_panel(&mut shell));
    for close in [false, true] {
        if close {
            shell.click("Close Notes");
        } else {
            shell.resize(1200., 640.);
        }
        let at = tile_box(&mut shell, &tile);
        assert!(
            at.top() >= px(0.) && at.bottom() <= px(640.),
            "{close}: {at:?}"
        );
    }
    // The last tile is in use, and the window gets narrower while Notes is open.
    shell.resize(1920., 1080.);
    shell.press("alt-1 alt-4");
    shell.update_and_notify(|root| root.app.sessions.notes_open = true);
    assert!(side_panel(&mut shell));
    shell.resize(960., 640.);
    shell.click("Close Notes");
    let at = tile_box(&mut shell, &tile);
    assert!(at.top() >= px(0.) && at.bottom() <= px(640.), "{at:?}");
    // The DM moves the grid to read another tile. A new width does not take that tile away.
    let grid = shell.update(|root, _, _| root.pages.screen.grid("table").scroll.clone());
    shell.update_and_notify(|root| root.app.sessions.notes_open = true);
    for close in [false, true] {
        grid.set_offset(gpui::Point::default());
        shell.update_and_notify(|_| {});
        if close {
            shell.click("Close Notes");
        } else {
            shell.resize(1200., 640.);
        }
        assert_eq!(grid.offset(), gpui::Point::default(), "close: {close}");
    }
    // The DM presses in a tile that shows only its top. It is in use, so it comes into view.
    shell.resize(1920., 640.);
    let part = |shell: &mut Shell| grid.bounds().bottom() - tile_box(shell, &tile).top();
    let by = part(&mut shell) - px(60.);
    grid.set_offset(gpui::point(px(0.), grid.offset().y + by));
    shell.update_and_notify(|_| {});
    assert_eq!(part(&mut shell), px(60.), "a strip of the tile");
    let title = tile_box(&mut shell, &tile).origin + gpui::point(px(40.), px(12.));
    shell.click_at(title);
    shell.expect_tile_focus(&tile, "the pressed tile");
    shell.update_and_notify(|root| root.app.sessions.notes_open = true);
    let at = tile_box(&mut shell, &tile);
    assert!(at.top() >= px(0.) && at.bottom() <= px(640.), "{at:?}");
    // A tile that is taller than the view keeps the lines that the DM reads at each new width.
    let high = placement::TALL.replace(r#""col":6,"row":8"#, r#""col":6,"row":24"#);
    let party = r#""col":6,"row":0,"cols":6,"rows":"#;
    let high = high.replace(&format!("{party}8"), &format!("{party}24"));
    write_screen(&mut shell, &high);
    shell.press("alt-2");
    let tall = focused_tile(&mut shell).unwrap();
    grid.set_offset(gpui::point(px(0.), px(-300.)));
    shell.update_and_notify(|_| {});
    let read = tile_box(&mut shell, &tall).top();
    assert!(tile_box(&mut shell, &tall).bottom() > grid.bounds().bottom());
    for step in ["close", "narrow", "wide", "open", "one column", "close"] {
        match step {
            "close" => shell.click("Close Notes"),
            "narrow" => shell.resize(1200., 640.),
            "wide" => shell.resize(1920., 640.),
            "one column" => shell.resize(960., 640.),
            _ => shell.update_and_notify(|root| root.app.sessions.notes_open = true),
        }
        assert_eq!(tile_box(&mut shell, &tall).top(), read, "{step}");
    }
    write_screen(&mut shell, BROKEN);
    shell.expect_painted(
        "Splat cannot read line 3 of DM screen.json.",
        "the file and line",
    );
    shell.expect_painted("DM screen.json · line 3: ", "the parser's words");
    shell.expect_unclipped("Open folder");
    shell.capture("screen-unreadable__01-fault__960x640");
    let path = shell.screen_file();
    shell.click("Use the built-in screen for now");
    shell.expect_unclipped("tab Party");
    let offset = shell.update(|root, _, _| root.pages.screen.grid("table").scroll.offset());
    assert_eq!(offset, gpui::Point::default(), "it starts at its top");
    shell.click("Arrange");
    assert!(
        !arranging(&mut shell),
        "temporary tiles cannot change the file"
    );
    path.expect_bytes(BROKEN.as_bytes(), "the wrong file stays");
    write_screen(&mut shell, &TWO_GRIDS.replace("\"Table\"", "\"Night\""));
    shell.expect_grid("Night", "the repaired file is read");
    assert!(!shell.read_app(|app| app.screen.temporary()));
    let outside = r#"{ "version": 2, "grids": [ { "id": "t", "name": "Table", "tiles": [
        { "id": "party", "col": 10, "row": 0, "cols": 4, "rows": 3,
          "tabs": [{ "id": "view", "kind": "party" }] } ] } ] }"#;
    write_screen(&mut shell, outside);
    let words = "Tile “party” in grid “t” has an invalid position or size.";
    shell.expect_painted(words, "a tile that leaves the grid");
    path.expect_bytes(outside.as_bytes(), "and it stays too");
}

/// Results leave the grid and its sideways scroll bar in place.
#[test]
fn the_results_do_not_cover_the_grid() {
    const OFFERS: [&str; 3] = [
        "Add 2 events and 3 new notes",
        "Write it down",
        "Plan the next one",
    ];
    let long = "Table and the crossing of the long northern river";
    let mut heights = Vec::new();
    for (width, height) in [
        (960., 640.),
        (960., 1080.),
        (1200., 800.),
        (1920., 1080.),
        (1920., 2160.),
        (3840., 2160.),
    ] {
        let size = format!("{width}x{height}");
        let name = format!("screen-results-{size}");
        let file = TWO_GRIDS.replace("Table", long);
        let mut shell = playing_screen(&name, (width, height), &file);
        shell.press("ctrl-k");
        let before = shell.expect_bounds("screen-grid", "the grid before the changes");
        shell.update_app(|app| {
            for (tile, row) in [("party", 4), ("fight", 5)] {
                let (grid, tile) = ("table".to_owned(), tile.to_owned());
                let key = crate::screen::TileKey { grid, tile };
                let mut place = app.screen.tile(&key).unwrap().place;
                place.row = row;
                app.screen
                    .place_tile(&key, place, crate::screen::By::Pointer)
                    .unwrap();
                if row == 4 {
                    for label in OFFERS {
                        app.screen.acts.offer(label, |_| ());
                    }
                }
            }
            app.screen.add_grid("Grid 3").unwrap();
            app.screen.remove_grid("notes").unwrap();
        });
        let grid = shell.expect_bounds("screen-grid", "the grid");
        assert_eq!(grid, before, "completed changes must not shrink the grid");
        let check = |shell: &mut Shell| {
            let line = shell.expect_unclipped("Window results");
            let split = shell.expect_unclipped("Resize Lookup column");
            let footer = shell.expect_unclipped("Arrange");
            let view = shell.update(|root, _, _| root.pages.screen.grid("table").scroll.bounds());
            assert!(
                line.right() <= split.center().x - crate::gui::theme::M,
                "{line:?} over {split:?}"
            );
            assert!(
                line.bottom() <= view.bottom(),
                "{line:?} over the scroll bar below {view:?}"
            );
            assert!(line.bottom() <= footer.top(), "{line:?} over {footer:?}");
        };
        check(&mut shell);
        shell.expect_unclipped("3 older results");
        let latest = shell.expect_unclipped("Window results");
        shell.capture(&format!("screen-results__00-latest__{size}"));
        shell.click("3 older results");
        check(&mut shell);
        shell.pointer_batch(vec![pointer::hover(grid.origin)]);
        shell.wait(std::time::Duration::from_secs(9));
        shell.expect_target("3 older results", "an open list waits for the DM");
        let results = shell.expect_unclipped("Window results");
        heights.push(grid.size.height);
        let party = tile_box(&mut shell, "party");
        let fight = tile_box(&mut shell, "fight");
        let above =
            party.top().min(fight.top()) - grid.top() >= results.size.height + crate::gui::theme::S;
        if (width, height) == (1920., 1080.) {
            assert!(above, "the desktop has space above the two tiles");
            assert_eq!(latest.bottom(), results.bottom(), "open at the same edge");
        }
        if above {
            assert!(!results.intersects(&party) && !results.intersects(&fight));
        }
        shell.expect_unclipped(Query::under("current-result", "Dismiss this message"));
        // The hand finds each older Undo below the last one, and no row has a bar of success.
        let mut undos = crate::gui::kit::probe::find_all("label:Undo");
        undos.retain(|at| results.contains(&at.center()));
        undos.sort_by_key(|at| at.top());
        let [_, older @ ..] = &undos[..] else {
            panic!("the newest result has an Undo");
        };
        assert_eq!(older.len(), 3, "{undos:?}");
        assert!(
            older.iter().all(|at| at.right() == older[0].right()),
            "{undos:?}"
        );
        // The other actions of a result leave the room to its words.
        let said =
            shell.read_app(|app| app.screen.acts.newest_first().last().unwrap().words.clone());
        let said = shell.text_bounds(|words| words == said).expect("its words");
        assert!(said.size.width > px(150.) && said.right() < older[2].left());
        for (at, offer) in OFFERS.iter().enumerate() {
            let offer = shell.expect_bounds(&format!("label:{offer}"), "an offer");
            assert!(offer.top() > older[2].bottom(), "{offer:?} {older:?}");
            assert!(
                at > 0 || (offer.left() - said.left()).abs() < px(1.),
                "{offer:?} {said:?}"
            );
        }
        let picture = shell.screenshot();
        let success = crate::gui::theme::colors().result.success;
        let bar = results.left() + crate::gui::theme::M + crate::gui::theme::XS + px(1.);
        for at in older {
            let bar = gpui::point(bar, at.center().y);
            assert!(!shell.has_ink(&picture, bar, success), "{bar:?}");
        }
        shell.capture(&format!("screen-results__01-four__{size}"));
        assert!(side_panel(&mut shell) && results.size.height > px(80.));
        assert_eq!(shell.expect_bounds("screen-grid", "the grid"), before);
        assert!(
            results.bottom() <= grid.bottom() - crate::gui::theme::SCROLL_BAR_WIDTH,
            "{grid:?} {results:?}"
        );
        assert!(grid.size.height > results.size.height, "{size}: {grid:?}");
        let wait = std::time::Duration::from_secs(9);
        shell.press("alt-1");
        shell.click("3 older results");
        shell.pointer_batch(vec![pointer::hover(grid.origin)]);
        let older = |shell: &mut Shell| {
            let focused = crate::gui::kit::probe::focused().map(|(at, _)| at);
            focused == shell.bounds("3 older results")
        };
        assert!(
            !older(&mut shell),
            "a press leaves the keyboard on the grid"
        );
        let reached = (0..80).any(|_| {
            shell.press("tab");
            older(&mut shell)
        });
        assert!(reached, "Tab reaches the results");
        shell.wait(wait);
        shell.expect_target("3 older results", "the keyboard holds the results open");
        shell.press("alt-1");
        shell.wait(wait);
        shell.expect_no_target("Window results", "the result goes away by itself");
        shell.expect_unclipped("Recent actions");
        let label = shell.expect_unclipped("word of Recent actions");
        let text = shell.read_window(|window, _| {
            crate::gui::kit::measure::width(window, crate::gui::theme::Type::Body, "Recent actions")
        });
        assert!(label.size.width >= text, "{label:?} truncates {text:?}");
        assert_eq!(
            shell.expect_bounds("screen-grid", "after the message"),
            before
        );
        let notes = |app: &crate::Splat| app.screen.screen().unwrap().grid("notes").is_some();
        assert!(!shell.read_app(notes));
        let removed = shell.screen_file().read().unwrap();
        shell.press("ctrl-z");
        shell.expect_contains("Removed grid “Notes”. Press again to undo.");
        shell
            .screen_file()
            .expect_bytes(&removed, "the hidden grid waits for confirmation");
        assert!(!shell.read_app(notes));
        shell.press("ctrl-z");
        assert!(
            shell.read_app(notes),
            "the keyboard still undoes the grid removal"
        );
        shell.update_app(|app| {
            app.screen.add_grid("Grid 4").unwrap();
        });
        let bar = shell.expect_unclipped("Window results");
        shell.pointer_batch(vec![pointer::hover(bar.center())]);
        shell.update_app(|app| {
            app.screen.add_grid("Grid 5").unwrap();
        });
        shell.wait(wait);
        shell.expect_target(
            "Window results",
            "the stationary pointer holds the next result too",
        );
        // The next older result comes with its own Undo.
        let grids = |app: &crate::Splat| app.screen.screen().unwrap().grids.len();
        let count = shell.read_app(grids);
        for left in [count - 1, count - 2] {
            let undo = undo_named(&mut shell, "Undo add");
            shell.click(&undo);
            assert_eq!(shell.read_app(grids), left, "{undo}");
        }
        // A press on the words closes the bar, and reaches nothing under it.
        let file = shell.screen_file().read().unwrap();
        let bar = shell.expect_unclipped("Window results");
        shell.click_at(bar.origin + gpui::point(px(3.), px(3.)));
        shell.expect_no_target("Window results", "a press beside its buttons closes it");
        shell.screen_file().expect_bytes(&file, "and does no more");
        // The bar goes above a refusal, also when the pointer came to the bar.
        shell.update_app(|app| {
            for (which, undo) in [("one", "Undo one"), ("two", "Undo two")] {
                let locked = move |_: &mut _| Err(format!("Locked {which}."));
                app.screen.acts.checked(which, "Made it.", undo, locked);
            }
        });
        for which in ["two", "one"] {
            shell.update_app(|app| app.screen.add_grid("Grid 6").unwrap());
            shell.click("id:older-results");
            shell.click(&format!("Undo {which}"));
            let reason = shell.text_bounds(|words| words.contains(&format!("Locked {which}.")));
            let reason = reason.expect("the reason");
            let bar = shell.expect_unclipped("Window results");
            let gap = reason.top() - bar.bottom();
            assert!(gap >= crate::gui::theme::S * 2., "{bar:?} over {reason:?}");
        }
        // An Undo of the pane is not one of the bar: the next message closes the bar.
        shell.wait(wait);
        shell.update_app(|app| app.screen.add_grid("Grid 6").unwrap());
        shell.expect_unclipped("Window results");
        shell.click("Undo one");
        shell.expect_unclipped("Window results");
        shell.update_app(|app| app.screen.acts.warn("bell", "The bell is cracked."));
        shell.expect_words("The bell is cracked.");
        shell.expect_no_target("Window results", "a message came under it");
    }
    assert!(
        heights[0] < heights[1]
            && heights[2] < heights[3]
            && heights[3] < heights[4]
            && heights[4] <= heights[5]
    );
}
