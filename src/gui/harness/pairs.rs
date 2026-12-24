//! Each act of the list after each other one, in the real shell, with the Undo and the Redo of both.
//! Most faults of Undo need two acts: the second one changes what the Undo of the first one needs.
use super::exact::{self, Bytes};
use super::{Shell, SplatRoot};
use crate::design::ResultOrder;
use crate::fixtures::Seed;
use crate::gui::kit::undo_key;
use crate::requests::LINK_INDEX;
use crate::rests::{AskedIn, Rest, Who};
use crate::screen::{Kind as TileKind, New, TileKey};
use crate::settings::Account::NotConnected;
use crate::stable_id;
use crate::timeline::{self, Kind};
use crate::world::files::{Note, Rename};
use splat_campaign::file_batch::outside;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use uuid::Uuid;

use Done::*;

const GRIDS: &str = r#"{"version":2,"grids":[
    {"id":"a","name":"Table","tiles":[
        {"id":"party","col":0,"row":0,"cols":4,"rows":3,"tabs":[{"id":"v","kind":"party"}]},
        {"id":"look","col":4,"row":0,"cols":5,"rows":8,"tabs":[{"id":"v","kind":"lookup"}]}]},
    {"id":"b","name":"Town","tiles":[]},{"id":"c","name":"Road","tiles":[]},
    {"id":"d","name":"Ford","tiles":[]}]}"#;
const TIMELINE: &str = "Sessions/Timeline.md";
/// The creature that is open in the Library.
const CREATURE: &str = "Notes/Captain Varra.md";
/// The words on screen stand beside the files under these names.
const EVENTS: &str = "the Timeline";
const LIBRARY: &str = "the Library";

/// What the acts work on.
#[derive(Clone)]
struct Ids {
    bell: String,
    march: String,
    camp: String,
    last: Uuid,
    tonight: Uuid,
}

type Do = fn(&mut SplatRoot, &Ids);

struct Act {
    name: &'static str,
    /// What must be there for the act. It changes no words.
    first: Option<Do>,
    act: Do,
}

const fn act(name: &'static str, act: Do) -> Act {
    Act {
        name,
        first: None,
        act,
    }
}

/// The areas. The normal suite makes the pairs inside each one.
const ACTS: [&[Act]; 3] = [LAYOUT, STORY, NOTES];
const LAYOUT: &[Act] = &[
    act("move the first grid", |r, _| move_grid(r, 0, true)),
    act("move a middle grid down", |r, _| move_grid(r, 1, true)),
    act("move a middle grid up", |r, _| move_grid(r, 2, false)),
    act("move the last grid", |r, _| move_grid(r, usize::MAX, false)),
    act("remove the first grid", |r, _| remove_grid(r, 0)),
    act("remove a middle grid", |r, _| remove_grid(r, 1)),
    act("remove the last grid", |r, _| remove_grid(r, usize::MAX)),
    act("add a grid", |r, _| {
        r.app.screen.add_grid("Mill").map(drop).unwrap_or_default();
    }),
    act("copy a grid", |r, _| {
        let id = grid(r, 0);
        r.app.screen.copy_grid(&id).map(drop).unwrap_or_default();
    }),
    act("rename a grid", |r, _| {
        let id = grid(r, 1);
        r.app.screen.rename_grid(&id, "Harbour").unwrap_or_default();
    }),
    act("add a tab", |r, _| {
        let id = grid(r, 0);
        let new = New::tab("party", TileKind::Due);
        r.app.screen.add(&id, new, None).unwrap_or_default();
    }),
    act("remove a tile", |r, _| {
        let grids = &r.app.screen.screen().expect("a layout").grids;
        let mut tiles = grids.iter().flat_map(|grid| {
            let tiles = grid.tiles.iter();
            tiles.map(|tile| (grid.id.clone(), tile.id.clone()))
        });
        if let Some((grid, tile)) = tiles.next() {
            let key = TileKey { grid, tile };
            r.app.screen.remove_tile(&key).unwrap_or_default();
        }
    }),
    act("put the layout back", |r, _| {
        r.app.screen.put_layout_back().unwrap_or_default();
    }),
];
/// The Timeline, and the rests that write there and in a plan.
const STORY: &[Act] = &[
    act("add an event", |r, ids| {
        let runs = r.app.encounters.saved_runs();
        let id = r.app.timeline.add(Kind::Event, Some(ids.tonight));
        r.app.timeline.record_added(&id, None, &runs);
    }),
    act("rename an event", |r, ids| {
        r.app.timeline.start_rename(&ids.bell);
        let name = |event: &mut timeline::Event| event.title.push_str(" at dusk");
        r.app.timeline.edit_event(&ids.bell, name);
        r.app.timeline.end_rename(&ids.bell);
    }),
    act("give an event another kind", |r, ids| {
        r.app.timeline.set_kind(&ids.bell, Kind::Travel);
    }),
    act("give an event another session", |r, ids| {
        r.app.timeline.set_session(&ids.bell, Some(ids.last), false);
    }),
    act("move an event up", |r, ids| {
        r.app.timeline.place(&ids.march, None).unwrap_or_default();
    }),
    act("move an event down", |r, ids| {
        let book = &mut r.app.timeline;
        book.place(&ids.bell, Some(&ids.camp)).unwrap_or_default();
    }),
    act("delete an event", |r, ids| {
        r.app.timeline.remove(&ids.bell, &[]);
    }),
    act("delete a rest", |r, ids| {
        r.app.timeline.remove(&ids.camp, &[]);
    }),
    act("count a rest for the starting HP", |r, ids| {
        r.app.timeline.set_restores(&ids.camp, true, false);
    }),
    Act {
        name: RELOAD,
        first: Some(|r, _| {
            let book = &mut r.app.timeline;
            book.touch();
            let file = book.path().expect("the Timeline").to_owned();
            let mut text = std::fs::read_to_string(&file).unwrap();
            text.push_str("- id: other\n  kind: event\n  title: From the laptop\n");
            outside::write(&file, text.as_bytes()).unwrap();
            book.read_if_changed();
            assert!(book.conflict(), "two versions of the Timeline");
        }),
        act: |r, _| r.app.timeline.use_disk(),
    },
    act("a long rest that the plan has", |r, ids| {
        rest(r, ids.tonight, Rest::Long)
    }),
    act("a long rest while another session is open", |r, ids| {
        rest(r, ids.last, Rest::Long)
    }),
    act("a short rest that no plan has", |r, ids| {
        rest(r, ids.tonight, Rest::Short)
    }),
];
const NOTES: &[Act] = &[
    act("add a scene to the plan", |r, ids| {
        r.app.sessions.select(Some(ids.tonight));
        r.app.sessions.add_scene("Cross the ford");
    }),
    act("add a link to the plan", |r, ids| {
        r.app.sessions.select(Some(ids.last));
        r.app.sessions.add_to_plan("Oren Thistlewick");
    }),
    act("add words to a note", |r, ids| {
        r.app.sessions.select(Some(ids.tonight));
        let name = "The bell".to_owned();
        r.app.sessions.add_to_note("The bell rang twice.", name);
    }),
    act("delete a session", |r, ids| {
        let sessions = &mut r.app.sessions;
        let seen = sessions.session_files(ids.last);
        sessions.ask_to_delete(&r.app.timeline, ids.last, &seen);
    }),
    act("make an encounter", |r, _| {
        r.app
            .encounters
            .make_named("Toll")
            .map(drop)
            .unwrap_or_default();
    }),
    act("rename a note with links", |r, _| {
        if let Some((note, index)) = note(r, "Hobb the Miller") {
            let mut rename = Rename::new(note, &index);
            rename.words = "Hobb of the Mill".into();
            r.app.world_page.files.rename = Some(rename);
            r.app.world_page.files.submit_rename(false);
        }
    }),
    act("delete a note with links", |r, _| {
        if let Some((note, _)) = note(r, "Hobb the Miller") {
            r.app.world_page.files.delete(&note, true);
        }
    }),
    act("delete a note", |r, _| {
        if let Some((note, _)) = note(r, "Oren Thistlewick") {
            r.app.world_page.files.delete(&note, true);
        }
    }),
    act(SAVE, |r, _| {
        let library = &mut r.app.library;
        let rope = library.draft_text().contains("| Rope |");
        library.set_field("Gear", if rope { "Lamp" } else { "Rope" });
        library.save();
    }),
    Act {
        name: "discard the words of a field",
        first: Some(|r, _| r.app.library.set_field("Gear", "A map to [[Cinder")),
        act: |r, _| r.app.library.drop_words("Gear"),
    },
];
/// This act has no Undo.
const SAVE: &str = "save a field in the Library";
/// The Undo of this act gives back the two versions, and not the file.
const RELOAD: &str = "take the Timeline from the disk";

fn grid(root: &SplatRoot, at: usize) -> String {
    let grids = &root.app.screen.screen().expect("a layout").grids;
    grids[at.min(grids.len() - 1)].id.clone()
}

fn move_grid(root: &mut SplatRoot, at: usize, later: bool) {
    let id = grid(root, at);
    root.app.screen.move_grid(&id, later).unwrap_or_default();
}

fn remove_grid(root: &mut SplatRoot, at: usize) {
    let id = grid(root, at);
    root.app.screen.remove_grid(&id).unwrap_or_default();
}

fn rest(root: &mut SplatRoot, open: Uuid, rest: Rest) {
    root.app.sessions.select(Some(open));
    let (grid, tile) = ("a".to_owned(), "party".to_owned());
    let asked_in = AskedIn::Tile { grid, tile };
    root.app.ask_rest(rest, Who::Party, asked_in);
}

fn note(
    root: &SplatRoot,
    name: &str,
) -> Option<(Note, std::sync::Arc<crate::lookup::ContentIndex>)> {
    let index = root.ctx.get(LINK_INDEX)?;
    let mut all = index.items.iter().map(|item| &item.entry);
    let id = all
        .find(|entry| entry.name == name && entry.path.starts_with("NPCs/"))?
        .id;
    Some((Note::of(&index, id)?, index))
}

/// The shell, and the campaign with none of the acts.
struct Pairs {
    shell: Shell,
    ids: Ids,
}

impl Pairs {
    fn new() -> Self {
        let mut shell = Shell::sized("pairs", Seed::Plain, 1200., 800.);
        shell.click_through(&["Session", "Play session"]);
        shell.click("Library");
        shell.click("World");
        shell.settle();
        let ids = shell.update_app(|app| {
            let id = |n: u8| stable_id(&format!("visual:plain:session:{n}"));
            let [last, tonight] = [7, 8].map(id);
            app.settings.simulate(NotConnected);
            app.sessions.select(Some(tonight));
            assert!(app.sessions.add_scene("Long rest"));
            let [bell, march, camp] = [
                (Kind::Event, "The bell"),
                (Kind::Travel, "The march"),
                (Kind::LongRest, "The camp"),
            ]
            .map(|(kind, title)| {
                let id = app.timeline.add(kind, Some(tonight));
                app.timeline
                    .edit_event(&id, |event| event.title = title.into());
                id
            });
            let notes = &app.library.loaded.as_ref().expect("the notes").notes;
            let varra = notes.iter().position(|note| note.path == CREATURE);
            assert!(
                app.library
                    .press(varra.expect("a creature of the campaign"))
            );
            Ids {
                bell,
                march,
                camp,
                last,
                tonight,
            }
        });
        shell.click("DM screen");
        shell.outside_change(GRIDS.as_bytes());
        shell.update_and_notify(|root| root.app.screen.arrange(true));
        Self { shell, ids }
    }

    /// The files, and the words that wait for a choice.
    fn state(&mut self, reload: bool) -> Bytes {
        let mut all = self.shell.campaign_bytes();
        if reload {
            all.remove(&PathBuf::from(TIMELINE));
        }
        let words = self.shell.read_app(|app| {
            let library = app.library.draft_text().to_owned();
            let events = timeline::formats::render(app.timeline.events(), &Default::default());
            [(EVENTS, events), (LIBRARY, library)]
        });
        all.extend(words.map(|(name, words)| (name.into(), words.into_bytes())));
        all
    }

    fn step(&mut self, redo: bool) -> Option<ResultOrder> {
        Some(self.shell.next_step(redo)?.0)
    }

    fn does(&mut self, act: Do) {
        let ids = self.ids.clone();
        self.shell.update(|root, _, cx| {
            act(root, &ids);
            cx.notify();
        });
    }

    /// Whether that act applies now, or `None` when it has no Undo and no Redo left.
    fn applies(&mut self, made: &Made) -> Option<bool> {
        let id = made.id;
        self.shell
            .update_root(|root, _, _| undo_key::holds(root, id))
    }

    /// Takes the step of that act with the key. False when the key takes another one.
    fn key(&mut self, made: &Made, redo: bool) -> Result<bool, String> {
        if self.step(redo) != Some(made.id) {
            return Ok(false);
        }
        let said = self.shell.update(|root, _, cx| root.take_step(redo, cx));
        if self.applies(made).unwrap_or(false) == redo {
            return Ok(true);
        }
        let way = if redo { "Redo" } else { "Undo" };
        Err(format!("{way} of “{}” refused: {said:?}", made.name))
    }

    /// Undo of these acts with the key, newest first, and no save between.
    fn back(&mut self, made: &[Made]) -> Result<(), String> {
        for act in made.iter().rev() {
            if !self.key(act, false)? {
                return Err(format!("no Undo of “{}”", act.name));
            }
        }
        Ok(())
    }

    /// Both acts. Undo of both, with a look after each step. Redo of both. Undo of both at once.
    /// Then again both, and the button of the first act while the second one stands.
    fn pair(&mut self, pair: [&Act; 2]) -> Result<Done, String> {
        let reload = pair.iter().any(|act| act.name == RELOAD);
        let mut made = Vec::new();
        let mut now = self.state(reload);
        for act in pair {
            if let Some(first) = act.first {
                self.does(first);
                let ready = self.state(reload);
                same(&now, &ready).map_err(|w| format!("before “{}”: {w}", act.name))?;
            }
            let last = ResultOrder::issue();
            self.does(act.act);
            let before = std::mem::replace(&mut now, self.state(reload));
            match self.step(false).filter(|id| *id > last) {
                Some(id) => made.push(Made {
                    name: act.name,
                    id,
                    before,
                }),
                None if act.name == SAVE => {
                    let file = PathBuf::from(CREATURE);
                    if before.get(&file) == now.get(&file) {
                        return Err("the save wrote nothing".into());
                    }
                    // The saved words stay when the first act goes back.
                    let saved =
                        [file, LIBRARY.into()].map(|name| (name.clone(), now[&name].clone()));
                    for act in &mut made {
                        act.before.extend(saved.clone());
                    }
                }
                None => same(&before, &now).map_err(|w| format!("“{}”: {w}", act.name))?,
            }
        }
        let Some(start) = made.first().map(|act| act.before.clone()) else {
            return Ok(Nothing);
        };
        for (at, act) in made.iter().enumerate().rev() {
            match self.key(act, false) {
                Ok(true) => {}
                Ok(false) => return Ok(Ended),
                // Two versions of the Timeline wait for the DM again.
                Err(_) if at == 0 && pair[1].name == RELOAD => {
                    let now = self.state(reload);
                    return same(&made[1].before, &now).map(|()| Waits);
                }
                Err(why) => return Err(why),
            }
            same(&act.before, &self.state(reload)).map_err(|w| format!("after Undo: {w}"))?;
        }
        let mut again = 0;
        while again < made.len() && self.key(&made[again], true)? {
            again += 1;
        }
        let whole = again == made.len();
        if whole {
            same(&now, &self.state(reload)).map_err(|w| format!("after Redo: {w}"))?;
        }
        self.back(&made[..again])?;
        same(&start, &self.state(reload)).map_err(|w| format!("after a quick Undo: {w}"))?;
        let [first, second] = &made[..] else {
            return Ok(One);
        };
        if !whole {
            return Ok(NoRedo);
        }
        for act in &made {
            if !self.key(act, true)? {
                return Err(format!("no second Redo of “{}”", act.name));
            }
        }
        // The first act can need the second one to go first. A refusal changes nothing, and the button
        // stays for another try.
        if !self.button(first)? {
            self.back(&made[1..])?;
            if !self.button(first)? {
                return Err(format!("“{}” cannot go back any more", first.name));
            }
            same(&start, &self.state(reload)).map_err(|w| format!("past a refusal: {w}"))?;
            return Ok(InOrder);
        }
        if !self.button(second)? {
            return Ok(Stays);
        }
        let now = self.state(reload);
        let Err(why) = same(&start, &now) else {
            return Ok(AnyOrder);
        };
        match same(&lines(start), &lines(now)) {
            Ok(()) => Ok(Moved),
            Err(_) => Err(format!(
                "after Undo of the first, then of the second: {why}"
            )),
        }
    }

    /// The Undo button of an act that stands. False when the act refused, and changed nothing.
    fn button(&mut self, act: &Made) -> Result<bool, String> {
        let (id, before) = (act.id, self.state(false));
        self.shell.update(|root, _, cx| {
            undo_key::press(root, id);
            cx.notify();
        });
        if self.applies(act) != Some(true) {
            return Ok(true);
        }
        let now = self.state(false);
        same(&before, &now).map_err(|w| format!("a refused Undo of “{}”: {w}", act.name))?;
        Ok(false)
    }

    /// The DM keeps their version of the Timeline.
    fn settles(&mut self) {
        self.shell.update(|root, _, cx| {
            let book = &mut root.app.timeline;
            if book.conflict() {
                let (mine, disk) = book.compared().expect("two versions");
                book.overwrite(&mine, &disk);
            }
            cx.notify();
        });
    }
}

/// An act with a step, and the campaign before it.
struct Made {
    name: &'static str,
    id: ResultOrder,
    before: Bytes,
}

/// How far a pair without a fault came.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Done {
    /// Each Undo is exact, also of the first act while the second one stands.
    AnyOrder,
    /// Each Undo is exact, and the first act waits for the Undo of the second.
    InOrder,
    /// The first act went back, then the second. The events are the same, in another order.
    Moved,
    /// The first act went back, and then the second one refuses, with nothing changed.
    Stays,
    /// Each Undo is exact. An act has no Redo.
    NoRedo,
    /// Only one of the acts can be done here.
    One,
    Nothing,
    /// The second act ended the Undo of the first.
    Ended,
    /// The Undo of the first act asks for a choice between two versions.
    Waits,
}

/// The same files, with the lines of the Timeline sorted.
fn lines(mut all: Bytes) -> Bytes {
    for name in [TIMELINE, EVENTS] {
        if let Some(bytes) = all.get_mut(Path::new(name)) {
            let mut lines: Vec<_> = bytes.split(|byte| *byte == b'\n').collect();
            lines.retain(|line| !line.is_empty());
            lines.sort_unstable();
            *bytes = lines.join(&b'\n');
        }
    }
    all
}

fn same(wanted: &Bytes, now: &Bytes) -> Result<(), String> {
    exact::undone(wanted, now).map_or(Ok(()), Err)
}

/// These pairs end in another order of the events, when the DM takes back the first act by its button
/// and then the second one (#1489). Take a pair out when it is repaired.
const KNOWN: [[&str; 2]; 5] = [
    ["move an event up", "move an event down"],
    ["move an event up", "delete a rest"],
    ["move an event down", "move an event up"],
    ["delete an event", "move an event up"],
    ["delete a rest", "move an event up"],
];

/// Does these pairs in the shells of some workers, and fails with each pair that breaks a rule.
#[track_caller]
fn check(pairs: &[[&'static Act; 2]], workers: usize) -> HashMap<Done, usize> {
    let started = std::time::Instant::now();
    let (next, ends) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    std::thread::scope(|scope| {
        for worker in 0..workers {
            // Each worker has a fixture folder of its own, by the name of its thread.
            let thread = std::thread::Builder::new().name(format!("pairs-{worker}"));
            let run = || {
                let mut open = None;
                while let Some(&pair) = pairs.get(next.fetch_add(1, Relaxed)) {
                    let shell = open.get_or_insert_with(Pairs::new);
                    let end = shell.pair(pair);
                    shell.settles();
                    // The next pair starts from the campaign with none of the acts.
                    let clean = matches!(end, Ok(AnyOrder | InOrder | NoRedo | One | Nothing));
                    if !clean || pair.iter().any(|act| act.name == SAVE) {
                        open = None;
                    }
                    ends.lock().unwrap().push((pair.map(|act| act.name), end));
                }
            };
            thread.spawn_scoped(scope, run).expect("a worker");
        }
    });
    let ends = ends.into_inner().unwrap();
    println!("{} pairs in {:?}", ends.len(), started.elapsed());
    let all = [
        AnyOrder, InOrder, Moved, Stays, NoRedo, One, Nothing, Ended, Waits,
    ];
    let counts = all.map(|done| {
        let names = ends.iter().filter(|(_, end)| *end == Ok(done));
        let names: Vec<_> = names.map(|(names, _)| names).collect();
        println!("{done:?}: {}", names.len());
        if [InOrder, Stays, Nothing, Ended, Waits].contains(&done) {
            println!("  {names:?}");
        }
        (done, names.len())
    });
    let mut faults = Vec::new();
    for (names, end) in &ends {
        let known = KNOWN.contains(names);
        match end {
            Err(why) => faults.push(format!("{names:?}: {why:.400}")),
            Ok(Moved) if !known => {
                faults.push(format!("{names:?}: the events end in another order"))
            }
            Ok(done) if known && *done != Moved => faults.push(format!("{names:?} is repaired")),
            Ok(_) => {}
        }
    }
    let both = |name| {
        let mut with = ends.iter().filter(|(names, _)| names.contains(&name));
        with.any(|(_, end)| matches!(end, Ok(AnyOrder | InOrder | Moved | Stays | NoRedo)))
    };
    let acts = ACTS.iter().flat_map(|area| area.iter());
    let idle = acts.filter(|act| act.name != SAVE && !both(act.name));
    faults.extend(idle.map(|act| format!("“{}” had no step in a pair", act.name)));
    let count = faults.len();
    assert!(count == 0, "{count} faults:\n{}", faults.join("\n"));
    counts.into()
}

fn pairs(first: &'static [Act], second: &'static [Act]) -> impl Iterator<Item = [&'static Act; 2]> {
    first
        .iter()
        .flat_map(|a| second.iter().map(move |b| [a, b]))
}

#[test]
fn pairs_of_acts_in_one_area_go_back() {
    let near: Vec<_> = ACTS
        .into_iter()
        .flat_map(|area| pairs(area, area))
        .collect();
    let counts = check(&near, 8);
    // One more here is an Undo that the DM lost, or one that now waits for another act.
    let few = [InOrder, Stays, Ended, Waits].map(|done| counts[&done]);
    assert_eq!(few, [50, 14, 2, 13], "in order, stays, ended, waits");
}

#[test]
#[ignore = "a minute long: the acts of two areas seldom meet"]
fn all_pairs_of_acts_go_back() {
    let areas = ACTS
        .into_iter()
        .flat_map(|first| ACTS.map(|second| pairs(first, second)));
    check(&areas.flatten().collect::<Vec<_>>(), 8);
}
