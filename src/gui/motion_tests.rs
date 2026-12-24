//! The uses of motion. In each, a key during the motion acts at once, and the end is the same
//! picture as without motion. `film` draws the frames of a video.
use crate::Page;
use crate::encounter_run::Panel;
use crate::fixtures::{RUN, RUN_20, Seed};
use crate::gui::harness::Shell;
use crate::gui::kit::motion::Length;
use crate::gui::pages::encounters::tests::open_encounter;
use crate::gui::pages::run::tests as run;
use crate::gui::pages::run::tests_open::open_saved;
use crate::gui::theme::colors;
use crate::rolls::{Mode, preview_faces};
use crate::timeline::Kind;
use image::RgbaImage;
use splat::content::dice_text::{D20, RollLink};
use splat::dice::Random;
use std::io::Write;
use std::time::Duration;

const GHOST: &str = "Ghost of the Mill";

struct Scene {
    name: &'static str,
    seed: Seed,
    size: (f32, f32),
    /// Device pixels for each pixel of the film.
    zoom: f32,
    prepare: fn(&mut Shell),
    /// Each key, or `click` and a name, and how long the film follows it.
    acts: &'static [(&'static str, u64)],
}

const FIGHT: ((f32, f32), f32) = ((1280.0, 720.0), 1.5);

const LOOKUP: Scene = Scene {
    name: "1-lookup",
    seed: Seed::Plain,
    size: (1920.0, 1080.0),
    zoom: 1.0,
    prepare: |shell| shell.show_page(Page::Sessions),
    acts: &[("ctrl-k", 250)],
};

const JOINS: Scene = Scene {
    name: "2-joins",
    seed: Seed::Groups,
    size: FIGHT.0,
    zoom: FIGHT.1,
    prepare: |shell| {
        open_saved(shell, RUN);
        shell.press("ctrl-g");
        shell.type_text(GHOST);
        shell.click(&format!("Make up “{GHOST}”"));
        shell.type_in("New creature HP", "22");
        shell.type_in("New creature AC", "14");
        shell.type_in("New creature initiative total", "14");
    },
    acts: &[("enter", 950)],
};

/// A hit, and then its Undo.
const HIT: Scene = Scene {
    name: "3-hit",
    seed: Seed::Campaign,
    size: FIGHT.0,
    zoom: FIGHT.1,
    prepare: |shell| {
        open_saved(shell, RUN);
        on_reference(shell);
        shell.click(run::CASTER);
        shell.type_text("9");
    },
    acts: &[("enter", 800), ("ctrl-z", 800)],
};

/// The lowest rows.
const HIT_OF_20: Scene = Scene {
    name: "3-hit-of-20",
    seed: Seed::LargeRosters,
    prepare: |shell| {
        open_saved(shell, RUN_20);
        shell.click("Cinder Wolf 4");
        shell.type_text("9");
    },
    ..HIT
};

const TURN: Scene = Scene {
    name: "4-turn",
    seed: Seed::Campaign,
    size: FIGHT.0,
    zoom: FIGHT.1,
    prepare: |shell| {
        open_saved(shell, RUN);
        on_reference(shell);
        // Two turns before the next round.
        let mut turns = 0;
        loop {
            let before = round(shell);
            shell.press("ctrl-enter");
            turns += 1;
            if round(shell) > before && turns > 1 {
                break;
            }
        }
        shell.press("ctrl-z ctrl-z");
    },
    acts: &[("ctrl-enter", 400), ("ctrl-enter", 800)],
};

/// The pace of a key that is held down.
const TURNS: Scene = Scene {
    name: "4-turns",
    prepare: |shell| {
        (TURN.prepare)(shell);
        shell.press("ctrl-enter ctrl-enter");
    },
    acts: &[
        ("ctrl-enter", 50),
        ("ctrl-enter", 50),
        ("ctrl-enter", 50),
        ("ctrl-enter", 50),
        ("ctrl-enter", 400),
    ],
    ..TURN
};

/// A message comes, and a newer one takes its place.
const MESSAGE: Scene = Scene {
    name: "5-message",
    seed: Seed::Campaign,
    size: (1920.0, 1080.0),
    zoom: 1.0,
    prepare: |shell| {
        shell.update_app(|app| {
            for title in ["The ford", "The mill", "The old gate", "The quarry"] {
                let id = app.timeline.add(Kind::Event, None);
                app.timeline
                    .edit_event(&id, |event| event.title = title.into());
            }
        });
        shell.show_page(Page::Timeline);
        shell.press("f12 home down");
        shell.wait(MESSAGE_STAYS);
        shell.expect_no_target("Window results", "the message of the last event has gone");
    },
    acts: &[("delete", 700), ("delete", 500)],
};

/// An attack hits with a natural 20.
const NATURAL_20: Scene = Scene {
    name: "6-natural-20",
    seed: Seed::Campaign,
    size: (1920.0, 1080.0),
    zoom: 1.0,
    prepare: |shell| attack(shell, &[20, 4, 4, 4, 4, 6, 6]),
    acts: &[("click Cinder Wolf 2", 950)],
};

const NATURAL_1: Scene = Scene {
    name: "6-natural-1",
    prepare: |shell| attack(shell, &[1, 4, 4, 6]),
    ..NATURAL_20
};

/// A creature goes into the open encounter.
const ADD: Scene = Scene {
    name: "7-add",
    seed: Seed::Campaign,
    size: (1920.0, 1080.0),
    zoom: 1.0,
    prepare: |shell| {
        shell.show_page(Page::Encounters);
        open_encounter(shell, "Shrine of Cinders");
        shell.type_in("Find a creature or party member", "wolf");
    },
    acts: &[("enter", 800)],
};

/// A wolf that is ready to bite, and the faces of its dice.
fn attack(shell: &mut Shell, faces: &[u32]) {
    open_saved(shell, RUN);
    run::on_run(shell, |run| {
        run.fixture_state().random = Random::controlled(faces.to_vec());
    });
    shell.click(run::WOLF);
    shell.press("ctrl-1");
}

const MESSAGE_STAYS: Duration = Duration::from_secs(9);

fn act(shell: &mut Shell, act: &str) {
    match act.strip_prefix("click ") {
        Some(name) => shell.click(name),
        None => shell.press(act),
    }
}

fn on_reference(shell: &mut Shell) {
    run::on_run(shell, |run| run.page.show(Panel::Reference));
}

fn round(shell: &mut Shell) -> u64 {
    shell.read_run(|run| run.state().round)
}

impl Scene {
    fn open(&self, moves: bool) -> Shell {
        let mut shell = Shell::sized("motion", self.seed, self.size.0, self.size.1);
        (self.prepare)(&mut shell);
        if moves {
            shell.allow_motion();
        }
        shell.settle();
        shell.end_motion();
        shell
    }

    /// The scene in the middle of its last motion. The end is the same picture as without motion,
    /// and then no frame comes.
    #[track_caller]
    fn check(&self) -> Shell {
        // One window at a time: the kit keeps the focused field for the thread.
        let mut still = self.open(false);
        let before = still.screenshot();
        for (key, _) in self.acts {
            act(&mut still, key);
        }
        assert!(still.end_motion() <= 1, "only a new focus asks for a frame");
        let end = still.screenshot();
        drop(still);
        let mut moving = self.open(true);
        assert_same(&before, &moving.screenshot(), "before the act");
        for (key, _) in self.acts {
            act(&mut moving, key);
        }
        moving.display_frame(Duration::from_millis(50));
        assert!(moving.shown_pixels() != end, "a frame of the motion");
        assert!(moving.end_motion() > 0, "the motion takes frames");
        assert_same(&end, &moving.screenshot(), "after the motion");
        assert_eq!(moving.end_motion(), 0, "a part at rest asks for no frame");
        drop(moving);

        let mut shell = self.open(true);
        for (key, _) in self.acts {
            act(&mut shell, key);
        }
        shell.display_frame(Duration::from_millis(50));
        shell
    }
}

#[track_caller]
fn assert_same(one: &RgbaImage, other: &RgbaImage, when: &str) {
    let pixels = one.enumerate_pixels().zip(other.pixels());
    let mut differ = pixels.filter(|((_, _, a), b)| a != b);
    let first = differ.next().map(|((x, y, _), _)| (x, y));
    let last = differ.last().map(|((x, y, _), _)| (x, y));
    if first.is_some() {
        for (name, picture) in [("one", one), ("other", other)] {
            crate::gui::harness::capture::create_output(&format!("motion-differs-{name}.png"))
                .write_all(&crate::gui::harness::capture::png(picture))
                .unwrap();
        }
    }
    assert_eq!((first, last), (None, None), "pixels that differ {when}");
}

#[test]
fn lookup_takes_words_while_it_slides_in() {
    let mut shell = LOOKUP.check();
    shell.type_text("wolf");
    assert_eq!(shell.lookup_query(), "wolf");
    assert!(shell.end_motion() > 0, "the words came during the motion");
    assert_eq!(shell.lookup_query(), "wolf");
    shell.press("escape escape");
    assert!(!shell.lookup_open());
    assert!(shell.end_motion() <= 1, "a panel closes at once");
    shell.show_page(Page::World);
    shell.end_motion();
    shell.press("ctrl-j");
    assert!(shell.end_motion() > 1, "Notes comes as Lookup does");
    shell.show_page(Page::Sessions);
    shell.end_motion();
    shell.show_page(Page::World);
    assert!(shell.end_motion() <= 1, "Notes was open on this page");
    shell.show_page(Page::Settings);
    shell.click("Less motion");
    shell.end_motion();
    shell.press("ctrl-k");
    assert!(
        shell.lookup_open() && shell.end_motion() <= 1,
        "less motion"
    );
}

#[test]
fn undo_acts_while_its_message_comes() {
    MESSAGE.check();
    let mut shell = MESSAGE.open(true);
    let events = |shell: &mut Shell| shell.read_app(|app| app.timeline.events().len());
    shell.press("delete");
    shell.display_frame(Duration::from_millis(16));
    let low = shell.expect_unclipped("Window results");
    assert!(shell.end_motion() > 1, "a message comes");
    let place = shell.expect_unclipped("Window results").origin;
    assert!(place.y < low.top(), "it comes from below");
    shell.press("delete");
    assert!(shell.end_motion() <= 1, "a newer one takes its place");
    assert_eq!(shell.expect_unclipped("Window results").origin, place);
    shell.wait(MESSAGE_STAYS);
    shell.expect_no_target("Window results", "the message has gone");
    assert!(shell.end_motion() <= 1, "it goes at once");
    let before = events(&mut shell);
    shell.press("delete");
    shell.display_frame(Duration::from_millis(16));
    assert_eq!(shell.expect_unclipped("Window results").origin, low.origin);
    shell.click("Undo delete The quarry");
    assert_eq!(events(&mut shell), before);
}

/// The die as it shows now.
fn die(shell: &mut Shell, face: i64) -> RgbaImage {
    picture(shell, &format!("Natural {face} die"))
}

fn picture(shell: &mut Shell, name: &str) -> RgbaImage {
    let at = shell.expect_unclipped(name);
    let picture = shell.shown_pixels();
    let part = |part: gpui::Pixels| f32::from(part) as u32;
    let (left, top) = (part(at.left()), part(at.top()));
    let (width, height) = (part(at.size.width), part(at.size.height));
    image::imageops::crop_imm(&picture, left, top, width, height).to_image()
}

#[test]
fn an_added_creature_marks_its_row() {
    let mut shell = ADD.check();
    shell.screenshot();
    let last = shell.read_app(|app| app.encounters.roster_names().unwrap().len());
    let row = format!("Facts of row {last}");
    let marked = picture(&mut shell, &row);
    shell.end_motion();
    assert_ne!(
        marked,
        picture(&mut shell, &row),
        "a tint shows the new row"
    );
}

#[test]
fn only_a_new_natural_20_or_1_turns_its_die() {
    NATURAL_1.check();
    let mut shell = NATURAL_20.check();
    shell.expect_unclipped("Hit · Natural 20 · 30 damage");
    assert!(shell.shows_text("Crit") && !shell.shows_text("Natural 20"));
    shell.screenshot();
    let turning = die(&mut shell, 20);
    shell.end_motion();
    let rest = die(&mut shell, 20);
    assert_ne!(turning, rest, "a new roll turns the die");
    // A hexagon looks the same after a sixth of a circle, so look in the middle of the turn.
    let stands = |shell: &mut Shell, why: &str| {
        shell.display_frame(Length::Loss.time() / 2);
        assert!(die(shell, 20) == rest, "the die turns after {why}");
        shell.end_motion();
    };
    shell.press("m");
    assert!(shell.shows_text("Miss"));
    stands(&mut shell, "a ruling");
    shell.press("i enter");
    shell.expect_no_target("Natural 20 die", "the damage is applied");
    shell.end_motion();
    shell.press("ctrl-z");
    stands(&mut shell, "an Undo");
    shell.press("ctrl-shift-z");
    shell.end_motion();
    shell.press("ctrl-z");
    stands(&mut shell, "a Redo and its Undo");
    shell.show_page(Page::Timeline);
    shell.end_motion();
    shell.show_page(Page::Run);
    stands(&mut shell, "a visit to another page");
    drop(shell);

    let mut shell = Scene {
        prepare: |shell| attack(shell, &[19, 4, 4, 6]),
        ..NATURAL_20
    }
    .open(true);
    shell.click(run::OTHER);
    shell.expect_unclipped("Hit · 23 vs AC 13 · 16 damage");
    assert!(shell.end_motion() <= 1, "another roll");
    shell.press("escape escape");
    run::on_run(&mut shell, |run| {
        run.fixture_state().random = Random::controlled([20]);
        let save = RollLink::d20(D20::DeathSave, 0, "");
        let actor = run.panel_row();
        run.roll_alone(actor, &save, Mode::Normal, false).unwrap();
    });
    assert!(shell.end_motion() > 1, "a death save");
    shell.expect_unclipped("Natural 20 die");
    assert!(shell.shows_text("Death save"));
    shell.capture("natural-20__death-save__1920x1080");
    drop(shell);

    // The answer at the foot of a pane, outside a fight.
    let mut shell = Shell::new("motion", Seed::Campaign);
    shell.show_page(Page::Party);
    shell.wait_until("the first sheet", |root| {
        !root.app.party.reader.members.is_empty()
    });
    let iselle = shell.read_app(|app| {
        let mut members = app.party.reader.members.iter();
        let iselle = members.find(|member| member.name == "Iselle Marrowind");
        format!("id:party-member-{}", iselle.expect("a member").id)
    });
    shell.click(&iselle);
    shell.click("Stat block");
    shell.allow_motion();
    shell.update(|root, _, _| {
        // A hit with a natural 20 rolls its damage die twice.
        preview_faces(&root.ctx, &[20, 3, 3, 20, 3, 3, 13, 3, 1, 3]);
    });
    shell.end_motion();
    let mut last = None;
    for (turns, why) in [
        (Some(20), "a natural 20"),
        (Some(20), "the same die again"),
        (None, "a 13"),
        (Some(1), "a natural 1"),
    ] {
        shell.click("Dagger");
        let line = shell.expect_unclipped("Roll result");
        assert_eq!(shell.end_motion() > 1, turns.is_some(), "{why}");
        let last = std::mem::replace(&mut last, turns);
        if let Some(face) = turns {
            let die = shell.expect_unclipped(&*format!("Natural {face} die"));
            assert!(line.contains(&die.center()));
            // The 20 comes twice.
            if turns != last {
                shell.capture(&format!("natural-20__answer-{face}__1200x800"));
            }
        }
    }
}

/// Each line of an attack has the same height, so nothing under it moves.
#[test]
fn a_verdict_keeps_its_height() {
    for (width, height) in [(960., 640.), (1920., 1080.)] {
        let lines = [(20, "20"), (1, "1"), (19, "hit"), (3, "miss")].map(|(face, name)| {
            let mut shell = Shell::sized("motion", Seed::Campaign, width, height);
            attack(&mut shell, &[face, 4, 4, 4, 4, 6, 6]);
            shell.click(run::OTHER);
            shell.capture(&format!("natural-20__{name}__{width}x{height}"));
            // The acts under the verdict, and the creature that acts under them.
            let acts = ["Stop attack", "id:run-overrule"];
            acts.map(|name| shell.expect_unclipped(name).top())
        });
        assert!(lines.iter().all(|line| *line == lines[0]), "{lines:?}");
    }
}

#[test]
fn a_click_reaches_the_row_that_opens() {
    let mut shell = JOINS.check();
    assert!(shell.read_run(|run| run.rows().iter().any(|row| row.name == GHOST)));
    // More than half of the row is open, so the pointer can press its middle.
    shell.display_frame(Duration::from_millis(30));
    shell.click(GHOST);
    assert_eq!(run::selected(&mut shell), GHOST);
    shell.screenshot();
    shell.display_frame(Length::Move.time());
    let tinted = shell.shown_pixels();
    assert!(shell.end_motion() > 0, "the row still has its tint");
    let end = shell.screenshot();
    assert_same(&tinted, &end, "on the row that is selected");
    let before = run::turn(&mut shell);
    shell.press("ctrl-enter");
    assert_ne!(run::turn(&mut shell), before);
}

/// The longest line of this colour, in pixels.
fn longest(picture: &RgbaImage, color: gpui::Hsla) -> usize {
    let is = |pixel: &image::Rgba<u8>| is_color(pixel, color);
    let row = |mut row: image::buffer::Pixels<image::Rgba<u8>>| {
        let (mut most, mut now) = (0, 0);
        for pixel in &mut row {
            now = if is(pixel) { now + 1 } else { 0 };
            most = most.max(now);
        }
        most
    };
    picture.rows().map(row).max().unwrap_or(0)
}

fn is_color(pixel: &image::Rgba<u8>, color: gpui::Hsla) -> bool {
    let color = gpui::Rgba::from(color);
    let parts = [color.r, color.g, color.b].map(|part| (part * 255.0).round() as u8);
    parts.iter().zip(pixel.0).all(|(a, b)| a.abs_diff(b) <= 2)
}

#[test]
fn a_second_hit_adds_to_the_lost_part_that_shows() {
    HIT_OF_20.check();
    HIT.check();
    let mut shell = HIT.open(true);
    let lost = |shell: &mut Shell| longest(&shell.shown_pixels(), colors().result.error);
    shell.screenshot();
    let none = lost(&mut shell);
    let hp = run::hp(&mut shell, run::CASTER);
    shell.press("enter");
    shell.display_frame(Duration::from_millis(100));
    let first = lost(&mut shell);
    assert!(
        first > none + 5,
        "the lost part shows: {first} after {none}"
    );
    shell.type_text("9");
    shell.press("enter");
    assert_eq!(run::hp(&mut shell, run::CASTER), hp - 18);
    let both = lost(&mut shell);
    assert!(both > first + 5, "both hits show: {both} after {first}");
    // The bar goes back from its own end, so no lost part stays.
    shell.press("ctrl-z");
    assert_eq!(run::hp(&mut shell, run::CASTER), hp - 9);
    shell.display_frame(Duration::from_millis(16));
    // The longest red line now is the minus of "−9".
    assert!(lost(&mut shell) < 10, "an Undo runs as a heal");
    assert!(shell.end_motion() > 0, "the keys came during the motion");
}

/// The top of the band, in the column of its bar.
fn band(shell: &mut Shell, x: u32) -> u32 {
    let picture = shell.shown_pixels();
    let mut column = 0..picture.height();
    let top = column.find(|y| is_color(picture.get_pixel(x, *y), colors().turn.current));
    top.expect("a band")
}

#[test]
fn quick_turns_leave_no_band_behind() {
    let mut shell = TURN.check();
    shell.end_motion();
    shell.press("ctrl-z");
    let most = Length::Quick.time().as_millis() as usize * 60 / 1000 + 2;
    let frames = shell.end_motion();
    assert!(
        (2..=most).contains(&frames),
        "only the band goes back: {frames}"
    );
    TURNS.check();
    let mut still = TURNS.open(false);
    let mut shell = TURNS.open(true);
    let x = f32::from(shell.bounds(run::CASTER).expect("a row").left()) as u32 + 2;
    shell.end_motion();
    shell.screenshot();
    for (key, _) in TURNS.acts {
        let (before, who) = (band(&mut shell, x), run::turn(&mut shell));
        shell.press(key);
        still.press(key);
        assert_ne!(run::turn(&mut shell), who);
        assert_eq!(band(&mut shell, x), before, "it starts from where it is");
        shell.display_frame(Duration::from_millis(40));
        assert!(band(&mut shell, x) > before, "it goes down");
    }
    shell.display_frame(Length::Quick.time() - Duration::from_millis(40));
    let end = still.screenshot();
    assert_same(&end, &shell.shown_pixels(), "after the last turn");
    shell.press("ctrl-z");
    let end = shell.shown_pixels();
    assert!(shell.end_motion() > 0 && end != shell.shown_pixels());
}

/// `gui-test gui::motion_tests::film -- --ignored`. `film.tsv` has each picture once, with the
/// number of frames that it stays.
#[test]
#[ignore = "draws the frames of a video"]
fn film() {
    let mut list = crate::gui::harness::capture::create_output("film.tsv");
    for scene in [
        LOOKUP, JOINS, HIT, HIT_OF_20, TURN, TURNS, MESSAGE, NATURAL_20, NATURAL_1, ADD,
    ] {
        for (part, slower) in [("still", 1), ("normal", 1), ("slow", 4)] {
            let mut shell = scene.open(part != "still");
            shell.zoom(scene.zoom);
            let mut shown = shell.screenshot();
            let (mut stays, mut count, mut pictures) = (1, 0, Vec::new());
            let mut took = Duration::ZERO;
            for (key, time) in scene.acts {
                act(&mut shell, key);
                for _ in 0..time * 60 * slower / 1000 {
                    let next = shell.shown_pixels();
                    if next == shown {
                        stays += 1;
                    } else {
                        pictures.push((std::mem::replace(&mut shown, next), stays));
                        stays = 1;
                    }
                    let start = std::time::Instant::now();
                    shell.display_frame(Duration::from_micros(16_667 / slower));
                    took += start.elapsed();
                    count += 1;
                }
            }
            pictures.push((shown, stays));
            for (at, (picture, stays)) in pictures.iter().enumerate() {
                let file = format!("film-{}-{part}-{at:03}.png", scene.name);
                crate::gui::harness::capture::create_output(&file)
                    .write_all(&crate::gui::harness::capture::png(picture))
                    .unwrap();
                writeln!(list, "{}\t{part}\t{file}\t{stays}", scene.name).unwrap();
            }
            let rest = shell.frame_cost(20);
            let frame = took / count.max(1);
            writeln!(
                list,
                "# {} {part}: a frame {frame:?}, a full draw at rest {rest:?}",
                scene.name
            )
            .unwrap();
        }
    }
}
