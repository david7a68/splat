//! The words of the plan: how they are read, and what each act and its Undo write.
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use super::super::{RewardRow, RewardStatus, RoadFight, RunRewards};
use super::*;
use crate::{
    design::{acts, memo::Revised},
    encounter_run::{RunGroup, SavedRunInfo, Standing},
    persistence::Campaign,
    sessions::{NewNote, Note, create_note, headings},
    timeline::{Check, Kind, page::PlanNames},
};
use std::fs;

const MARK: &str = "<!-- splat:check journey=t-road at=24 sum=12345678 -->";

/// Why nothing was written in the open note of a `Page`, after its `conflict`.
const WAITS: &str = "The note of Session 1: Road changed on disk. Choose in the note first.";

fn fight(name: &str) -> PlanFight {
    PlanFight::unprepared(Uuid::new_v4(), name.into(), format!("Encounters/{name}.md"))
}

fn group(name: &str) -> Arc<RunGroup> {
    let path = format!("Groups/{name}.md");
    Arc::new(RunGroup::empty(Uuid::new_v4(), path, name.into()))
}

/// The run of `fight`, with the id `run`.
fn ended(fight: &PlanFight, run: u128) -> SavedRunInfo {
    SavedRunInfo {
        id: Some(Uuid::from_u128(run)),
        source: fight.id,
        ..SavedRunInfo::fixture(format!("{run}.json"), &fight.name, Standing::Ended)
    }
}

fn read(body: &str, targets: &Arc<Targets>) -> Rows {
    let words = Words {
        session: None,
        carried: Ok(Carried::default()),
        path: None,
        headings: &headings(body),
        linked: &[],
    };
    let files = Files {
        targets,
        runs: SavedRuns::none(),
        read: [None; 2],
    };
    Rows::read(&words, &Book::default(), None, files, None)
}

/// A folder of sessions, each with `plan` in its note. The first is open.
struct Page {
    dir: tempfile::TempDir,
    notes: Vec<Note>,
    it: Sessions,
}

impl Page {
    fn new(plans: &[&str]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let note = |(at, plan): (usize, &&str)| {
            let new = NewNote {
                number: u32::try_from(at).unwrap() + 1,
                title: ["Road", "Keep", "Mill"][at],
                date: "2026-11-01",
                campaign: "Marches",
                template: &format!("## Plan for tonight\n{plan}## What happened\n"),
            };
            create_note(dir.path(), &new).unwrap()
        };
        let notes: Vec<_> = plans.iter().enumerate().map(note).collect();
        let mut it = Sessions {
            campaign: Some(Campaign::local(Uuid::from_u128(1), "Marches", dir.path())),
            folder: Some(dir.path().to_owned()),
            ..Sessions::default()
        };
        it.refresh();
        it.select(Some(notes[0].id));
        Self { dir, notes, it }
    }

    fn file(&self, at: usize) -> String {
        fs::read_to_string(&self.notes[at].path).unwrap()
    }

    fn write(&self, at: usize, words: &str) {
        fs::write(&self.notes[at].path, words).unwrap();
    }

    fn words(&self) -> &str {
        self.it.draft.as_ref().unwrap().body.as_str()
    }

    fn type_words(&mut self, words: &str) {
        let draft = self.it.draft.as_mut().unwrap();
        draft.body.own(|body| body.push_str(words));
        draft.edited();
    }

    /// The file of the open note changes under unsaved words. The answer is what the file has.
    fn conflict(&mut self) -> String {
        self.type_words("Typed.\n");
        let outside = format!("{}Outside.\n", self.file(0));
        self.write(0, &outside);
        self.it.flush();
        assert!(self.it.gv_conflict());
        outside
    }

    /// Press the Undo of the newest result with these words. The answer is why it did nothing.
    fn undo(&mut self, words: &str) -> Option<String> {
        let act = self.it.acts.newest_first();
        let mut act = act.filter(|act| act.words.contains(words) && act.undo.is_some());
        let id = act.next().unwrap_or_else(|| panic!("no Undo: {words}")).id;
        drop(act);
        acts::undo(&mut self.it, |page| &mut page.acts, id)
    }

    fn refusal(&self) -> &str {
        let newest = self.it.acts.newest_first().next().unwrap();
        assert!(acts::Acts::is_refusal(newest), "{}", newest.words);
        &newest.words
    }

    /// The folder takes no new file while `act` runs.
    fn read_only<R>(&mut self, act: impl FnOnce(&mut Self) -> R) -> R {
        use std::os::unix::fs::PermissionsExt;
        let mode = |page: &Self, mode| {
            fs::set_permissions(page.dir.path(), fs::Permissions::from_mode(mode)).unwrap();
        };
        mode(self, 0o555);
        let done = act(self);
        mode(self, 0o755);
        done
    }
}

#[test]
fn each_link_of_the_plan_is_read_one_way() {
    let names = ["Wolf Pack", "Bridge Ambush", "Shrine"].into_iter();
    let mut fights: Vec<_> = names.chain(["Élan", "Twin", "Twin"]).map(fight).collect();
    fights[4].path = "Twin.md".into();
    fights[5].path = "South/Twin.md".into();
    let targets = targets(&fights, &[group("Ash Pack"), group("Île")]);
    for (plan, expected) in [
        (
            "- [[Wolf Pack]]\n- [[wolf pack|the wolves]] again\n- [x] [[Bridge Ambush]]\n- ~~[[Shrine]]~~\n- [ ] Warn [[Hobb]] of the [[Shrine]]\n- [ ] Scout the [[Shrine]] first\n",
            "Wolf Pack, Wolf Pack, Bridge Ambush, Shrine",
        ),
        (
            "- [ ] [[Encounters/Bridge Ambush|the bridge]] Bring silver.\n- [ ] [[encounters/shrine.md]]\n- [ ] [[élan|Ambush]]\n- [[South/Twin.md|at dawn]]\n",
            "Bridge Ambush, Shrine, Élan, Twin",
        ),
        ("### [[Shrine]] at dusk\n\n- [[Shrine]]\n", "Shrine, Shrine"),
        (
            "```\n[[Ash Pack]]\n- [[Wolf Pack]]\n```\n- [[île]]\n",
            "group Île",
        ),
        ("- [ ] Meet the [[Ash Pack]]\n", "group Ash Pack"),
        (
            "- [ ] Long rest\n- [x] Short rest\n- [ ] Long rest at the ford\n",
            "rest Long rest",
        ),
    ] {
        let rows = read(&format!("## Plan for tonight\n\n{plan}"), &targets);
        let shown = rows.list.iter().map(|row| match row.what {
            What::Group(_) => format!("group {}", row.name),
            What::Fight(..) => row.name.clone(),
            What::Many(..) => format!("many {}", row.name),
            What::Rest(_) => format!("rest {}", row.name),
        });
        assert_eq!(shown.collect::<Vec<_>>().join(", "), expected);
    }
    // Search reads the words with no mark, and follows the file and the open draft.
    let done = format!("- [x] [[Captain Varra]] {MARK} Bring silver weapons.\n");
    let mut page = Page::new(&["", &done]);
    let (book, mut lookup, mut seen) = (Book::default(), crate::lookup::Lookup::default(), None);
    let mut found = |page: &mut Page, words: &str| {
        page.it.follow_written(&book, &mut lookup, &mut seen);
        let texts = [0, 1].map(|at| lookup.written_at(at).unwrap().text.clone());
        assert!(texts.iter().any(|text| text.contains(words)), "{texts:?}");
        assert!(texts.iter().all(|text| !text.contains("splat:check")));
    };
    found(&mut page, "Bring silver weapons.");
    page.write(1, &page.file(1).replace("silver", "iron"));
    page.it.refresh();
    found(&mut page, "Bring iron weapons.");
    page.it.gv_note_set("New words only in the draft.");
    found(&mut page, "New words only in the draft.");
    // A group that only the rest of the note links is not planned, in the plan and in a fight.
    let two = "- [[wolf pack]]\n- [[Île]]\n## What happened\n- [[Ash Pack]]\n";
    let mut page = Page::new(&[two]);
    let rows = read(page.words(), &targets);
    let asked = ["WOLF PACK", "île", "Ash Pack", "Ravens"].map(|name| rows.plans(name, None));
    assert_eq!(asked, [Some(true), Some(true), Some(false), None]);
    let files = Revised::new(()).revision();
    let groups = page.it.tonight_groups(files, || targets.clone());
    let planned: Vec<_> = groups.iter().copied().collect();
    assert_eq!(planned, [targets.one_group("île").unwrap()]);
}

/// The numbers are line identities. An outside edit changes those same identities in
/// both orders. The oracle never searches for the words that Undo is meant to find.
#[test]
fn note_steps_keep_each_outside_line_at_its_own_place() {
    let targets = targets(&["A", "B", "C"].map(fight), &[]);
    let mut seed = 8923_u32;
    let mut pick = |n| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 12) as usize % n
    };
    for run in 0..200 {
        let mut page = Page::new(&[""]);
        let note = page.notes[0].id;
        let id = format!("session_id: {note}");
        let alias = if pick(2) == 0 { "- Fox" } else { "  - Fox" };
        // Names in the bank can repeat. Only the number identifies the line.
        let bank = "---|id|aliases:|alias|---|## Plan|- [[A]]|- [[B]]|- [[C]]|child|## Story|\
                    At noon.|Meet Bram|## Debts|- Paid 5 gp.|## Log||- One.|tags:|- dock|\
                    - Paid 5 gp.|Meet [[Bram]]|Bring silver.|- harbor|- Three.|- Paid 5 gp.";
        let mut lines: Vec<_> = bank.split('|').collect();
        lines[1] = &id;
        lines[3] = alias;
        lines[9] = ["  - silver", "  - salt"][pick(2)];
        let act = run % 5;
        let newline = pick(2) == 0;
        let crlf = pick(2) == 0;
        let render = |order: &[usize], lines: &[&str], end: bool| {
            let text = order
                .iter()
                .map(|&i| lines[i])
                .collect::<Vec<_>>()
                .join("\n");
            text + if end { "\n" } else { "" }
        };
        let mut before: Vec<_> = (0..18).collect();
        let mut after = before.clone();
        page.write(0, &render(&before, &lines, newline));
        page.it.draft.as_mut().unwrap().follow_disk();
        let rows = Rc::new(read(page.words(), &targets));
        if act == 3 {
            let ids: Vec<_> = rows.list.iter().map(|r| r.id.clone()).collect();
            page.it
                .move_row(&mut Book::default(), &rows, "A", &ids, (0, 2, 0));
            after[6..10].rotate_left(1);
        } else if act == 4 {
            page.it.remove_row(&rows.list[1]);
            after.remove(7);
        } else {
            let draft = page.it.draft.as_mut().unwrap();
            let undo = draft
                .apply_with_properties(note, |file| {
                    match act {
                        0 => {
                            after.push(20);
                            crate::world::lines::add_log(file, "Paid 5 gp.")
                        }
                        1 => {
                            after[12] = 21;
                            Ok(file.replacen("Meet Bram", "Meet [[Bram]]", 1))
                        }
                        _ => {
                            after.splice(4..4, [18, 19]);
                            let tags = serde_yaml_ng::Value::Sequence(vec!["dock".into()]);
                            crate::content::patch_fields(file, &[("tags", Some(tags))])
                        }
                    }
                    .map_err(ActFault::Why)
                })
                .unwrap();
            page.it.note_done(
                "Changed note".into(),
                "Undo change".into(),
                acts::Redo::NoWords,
                undo,
            );
        }
        let end = newline || act == 0;
        assert_eq!(page.file(0), render(&after, &lines, end), "act {act}");
        let overlap = run < 5 || pick(3) == 0;
        let mut back_end = newline;
        if overlap {
            match act {
                0 => {
                    lines[20] = "- Paid 10 gp.";
                    if pick(2) == 0 {
                        after.push(25); // The same words, written again by another reader.
                    }
                }
                1 => {
                    lines[11] = "At dawn.";
                    lines[21] = "Seek [[Bram]]";
                }
                2 => after.insert(6, 23),
                3 if run == 3 || pick(2) == 0 => after.insert(10, 22),
                3 => after.insert(7, 24),
                _ => lines[6] = "- New neighbour",
            }
        } else if act == 0 && pick(2) == 0 {
            after.push(24);
            before.push(24);
            back_end = true;
        } else {
            lines[14] = ["- More.", "- [[A]]", "- One.", "- Paid 10 gp."][pick(4)];
        }
        let outside = render(&after, &lines, end);
        let separator = if crlf { "\r\n" } else { "\n" };
        page.write(0, &outside.replace('\n', separator));
        for redo in [false, true] {
            let disk = page.file(0);
            let ticket = page.it.acts.next(redo).unwrap().id;
            let why = acts::undo(&mut page.it, |s| &mut s.acts, ticket);
            assert_eq!(why.is_some(), overlap, "run {run}, redo {redo}, {why:?}");
            if overlap {
                assert_eq!(page.file(0), disk);
                break;
            }
            let expected = if redo {
                outside.clone()
            } else {
                render(&before, &lines, back_end)
            };
            assert_eq!(page.file(0), expected, "run {run}, redo {redo}");
        }
    }
}

#[test]
fn a_removed_row_takes_its_own_words_and_undo_gives_them_back() {
    let fights = [fight("Bridge")];
    let mut twin = group("Twins");
    Arc::get_mut(&mut twin).unwrap().path = "South/Twins.md".into();
    let targets = targets(&fights, &[group("Ash Pack"), group("Twins"), twin]);
    let marked = format!("- [[Bridge]] {MARK} Bring silver.\n");
    let [line, meet] = ["- [[Bridge]]\n", "Meet [[Bridge|her]].\n"];
    let two = [line, meet].concat();
    let task = "- [ ] [[Bridge]]\n";
    let again = format!("{task}- [x] [[Bridge|Again]]\n");
    let dusk = format!("### [[Bridge]] at dusk\n\n{line}");
    let fence = format!("```\n{line}```\n");
    let without = |words: &str| words.replacen("[[Bridge]]", "Bridge", 1);
    for (plan, at, left) in [
        (&*two, 0, meet),
        (&two, 1, &*[line, "Meet her.\n"].concat()),
        (&again, 1, task),
        (&marked, 0, &without(&marked)),
        (&format!("- [[Bridge]] {MARK}\n"), 0, ""),
        (&dusk, 0, &without(&dusk)),
        (&format!("{fence}{line}"), 0, &fence),
        ("- [[Groups/Ash Pack|the wolves]]\n", 0, ""),
        ("Meet [[Ash Pack|them]] late.\n", 0, "Meet them late.\n"),
        ("[x] [[Bridge|West]]\n", 0, "[x] West\n"),
        (&format!("- [[Twins]]\n{task}"), 0, task),
    ] {
        let mut page = Page::new(&[&format!("{plan}## Notes\n- [[Bridge]]\n- [[Ash Pack]]\n")]);
        let (before, words) = (page.file(0), page.words().to_owned());
        let rows = read(&words, &targets);
        page.it.remove_row(&rows.list[at]);
        assert_eq!(page.file(0), before.replacen(plan, left, 1), "{plan}");
        assert_eq!(page.undo("Removed “"), None);
        assert_eq!(page.file(0), before, "{plan}");

        // The row's line changes after it was drawn: its words stay.
        let lines = words.split_inclusive('\n');
        let changed: String = lines.map(|line| format!("> {line}")).collect();
        page.it.gv_note_set(&changed);
        page.it.remove_row(&rows.list[at]);
        assert!(page.refusal().contains("was not removed."), "{plan}");
        assert_eq!(page.words(), changed);
    }
}

#[test]
fn undo_follows_a_moved_note_and_not_a_copy() {
    for copy in [false, true] {
        let targets = targets(&[fight("Bridge")], &[]);
        let mut page = Page::new(&["- [[Bridge]]\n", "- [[Bridge]]\n"]);
        let before = page.file(0);
        let rows = read(page.words(), &targets);
        page.it.remove_row(&rows.list[0]);
        let moved = page.dir.path().join("Session 1, at the ford.md");
        fs::rename(&page.notes[0].path, &moved).unwrap();
        if copy {
            fs::copy(&moved, page.dir.path().join("S.md")).unwrap();
        }
        page.it.scan_folder();
        page.it.follow_left();
        if copy {
            let saved = fs::read(&moved).unwrap();
            let ticket = page.it.acts.next(false).unwrap().id;
            let why = acts::undo(&mut page.it, |it| &mut it.acts, ticket);
            assert!(why.unwrap().contains("Two files"));
            assert_eq!(fs::read(&moved).unwrap(), saved);
            assert_eq!(fs::read(page.dir.path().join("S.md")).unwrap(), saved);
            continue;
        }
        page.it.select(Some(page.notes[1].id));
        let before_other = page.file(1);
        page.it.remove_row(&rows.list[0]);
        let other = page.file(1);
        assert!(!other.contains("- [[Bridge]]"));
        page.it.select(Some(page.notes[0].id));
        let first = page.it.acts.of(page.notes[0].id).unwrap().id;
        acts::undo(&mut page.it, |page| &mut page.acts, first);
        assert_eq!(fs::read_to_string(&moved).unwrap(), before);
        assert_eq!(page.file(1), other, "the other removal stays");
        page.it.select(Some(page.notes[1].id));
        let outside = format!("{other}Edited outside.\n");
        page.write(1, &outside);
        assert_eq!(page.undo("Removed “"), None);
        assert_eq!(page.file(1), before_other + "Edited outside.\n");
    }
}

/// A journey of session 1 with a check for `Shrine` and `Bridge`, and session 2 open.
struct Road {
    page: Page,
    book: Book,
    journey: String,
    check: Check,
    names: PlanNames,
}

impl Road {
    fn new(plan: &str) -> Self {
        let fights = ["Shrine", "Bridge", "Wolves"].map(fight);
        let page = Page::new(&[plan, "- [ ] Watch the ford\n"]);
        let mut book = Book::default();
        book.open(Some(page.dir.path()));
        let session = Some(page.notes[0].id);
        book.add(Kind::Day, session);
        let journey = book.add(Kind::Travel, session);
        let event = book.event_mut(&journey).unwrap();
        event.duration = "2 days".into();
        event.checks = [0, 24]
            .map(|at| Check::new(at, "19 · [[Shrine]] and [[Bridge]] wait.".into()))
            .to_vec();
        let check = event.checks[1].clone();
        for (run, fight) in [(8, &fights[2]), (9, &fights[1])] {
            let id = book.add(Kind::Encounter, session);
            let event = book.event_mut(&id).unwrap();
            event.title = fight.name.clone();
            event.run = Some(Uuid::from_u128(run.into()));
            event.record_play(session, run);
        }
        book.touch();
        book.save();
        let names = PlanNames {
            targets: targets(&fights, &[]),
            saved_runs: SavedRuns::new(vec![ended(&fights[2], 8)]),
            ..PlanNames::default()
        };
        let mut road = Self {
            page,
            book,
            journey,
            check,
            names,
        };
        road.open(1);
        road
    }

    fn open(&mut self, at: usize) {
        self.page.it.select(Some(self.page.notes[at].id));
    }

    fn plan(&mut self, name: &str) -> Result<(), String> {
        let chosen = checks::Planned {
            picked: None,
            name: name.into(),
            check: self.check.clone(),
            session: Some(self.page.notes[0].id),
        };
        let (page, files) = (&mut self.page.it, self.names.files());
        page.plan_check(
            &self.book,
            &self.journey,
            &chosen,
            files,
            &Default::default(),
        )
    }

    /// Whether the check offers no `Plan` button for `name`.
    fn planned(&mut self, name: &str) -> Option<bool> {
        self.page.it.disk_checks += 1;
        let (page, files) = (&mut self.page.it, self.names.files());
        let rows = page.journey_plan(&self.book, &self.journey, files);
        let mark = checks::RoadMark::new(&self.journey, &self.check).unwrap();
        rows.plans(name, Some(&mark))
    }
}

#[test]
fn a_check_plans_its_fight_before_the_first_one_to_come() {
    // `Wolves` was played once: its first line is not to come.
    for (start, next) in [
        ("\n- [[Wolves]]\n", "- [[Bridge]]\n\n"),
        (
            "\n- [[Wolves]]\n",
            "- [ ] Cross the ford\n  - [[Bridge]]\n    - at dusk\n\n",
        ),
        (
            "\n  - [[Wolves]]\n",
            "  - [ ] Cross the ford\n    - [[Bridge]]\n      - at dusk\n\n",
        ),
        ("\n", "  - [[Bridge]]\n    - at dusk\n\n"),
        ("\n- [[Wolves]]\n", "\n"),
        ("\n- [ ] Rest\n- [[Wolves]]\n", "- [[Wolves]]\n"),
    ] {
        let plan = &[start, next].concat();
        let mut road = Road::new(plan);
        let before = road.page.file(0);
        assert_eq!(road.planned("Shrine"), Some(false));
        road.plan("Shrine").unwrap();
        assert_eq!(road.planned("Shrine"), Some(true));
        let journey = &road.journey;
        let after = road.page.file(0);
        let line = after.lines().find(|line| line.contains("Shrine")).unwrap();
        let indent = if next.starts_with("  ") { "  " } else { "" };
        let expected = format!("{indent}- [[Shrine]]");
        assert!(
            line.starts_with(&expected),
            "the new fight needs its own place beside the next item: {line:?}"
        );
        let mark = checks::marked(line.strip_prefix(&expected).unwrap()).1;
        assert_eq!(mark, checks::RoadMark::new(journey, &road.check));
        let added = [start, line, "\n", next].concat();
        assert_eq!(after, before.replacen(plan, &added, 1));
        assert_eq!(road.page.undo("to the plan"), None);
        assert_eq!(road.page.file(0), before);
    }
    // A paragraph below a list needs a blank line, or Markdown reads it as directions.
    let prose = "Meet [[Bridge]] at the ford.\nBring the map.\n";
    let mut road = Road::new(&format!("\n{prose}"));
    let before = road.page.file(0);
    road.plan("Shrine").unwrap();
    let after = road.page.file(0);
    let line = after
        .lines()
        .find(|line| line.contains("[[Shrine]]"))
        .unwrap();
    assert_eq!(
        after,
        before.replacen(prose, &format!("{line}\n\n{prose}"), 1)
    );
    assert_eq!(road.page.undo("to the plan"), None);
    assert_eq!(road.page.file(0), before);
    // The note has no plan section: the act makes one and says so.
    let mut road = Road::new("");
    let own = road.page.file(0).replace("Plan for tonight", "On the road");
    road.page.write(0, &own);
    road.plan("Shrine").unwrap();
    let said = "to the plan. Splat added the section “Plan for tonight”.";
    assert_eq!(road.page.undo(said), None);
    assert_eq!(road.page.file(0), own);
    // A long rest names the paused fight, which keeps its HP.
    let mut road = Road::new("");
    let paused = SavedRunInfo {
        standing: Standing::Unfinished,
        round: 2,
        ..ended(&fight("Bridge"), 9)
    };
    let runs = SavedRuns::new(vec![paused]);
    let rest = road.book.add_long_rest(road.page.notes[0].id);
    road.book.record_added(&rest, None, &runs);
    let words = &road.book.acts.newest_first().next().unwrap().words;
    assert!(words.contains("The saved fight “Bridge” was not changed."));
    // A sync wrote another order since the rows were drawn: nothing moves the other way.
    road.book.save();
    let mut outside = Book::default();
    outside.open(Some(road.page.dir.path()));
    let ids = |book: &Book| -> Vec<_> {
        let ids = book.events().iter().map(|event| event.id.clone());
        ids.map(RowId::Event).collect()
    };
    let drawn = ids(&road.book);
    let [road_id, rest] = [1, 4].map(|at| drawn[at].to_string());
    outside.place(&rest, Some(&road_id)).unwrap();
    outside.save();
    road.open(0);
    let rows = Rc::default();
    let page = &mut road.page.it;
    page.move_row(&mut road.book, &rows, "Wolves", &drawn, (2, 4, 0));
    assert!(road.page.refusal().contains("The plan changed."));
    assert_eq!(ids(&road.book), ids(&outside));
    // The line would be code: the note stays, and the reason shows.
    let mut road = Road::new("\n```\nsignal\n");
    let before = road.page.file(0);
    let why = road.plan("Shrine").unwrap_err();
    assert!(why.starts_with("Plan line not added. "), "{why}");
    assert_eq!(road.page.file(0), before);
    // The note waits for the DM's choice.
    let mut road = Road::new("");
    road.open(0);
    let outside = road.page.conflict();
    let why = road.plan("Shrine").unwrap_err();
    assert_eq!(why, format!("Plan line not added. {WAITS}"));
    assert_eq!(road.page.file(0), outside);
}

#[test]
fn a_check_plans_nothing_if_the_journey_changed_on_disk() {
    let mut road = Road::new("");
    let before = road.page.file(0);
    let mut outside = Book::default();
    outside.open(Some(road.page.dir.path()));
    outside.edit_event(&road.journey, |event| event.checks.clear());
    outside.save();
    let why = road.plan("Shrine").expect_err("the check is gone");
    assert!(why.contains("Timeline.md"), "{why}");
    assert_eq!(road.page.file(0), before);
}

#[test]
fn a_check_plans_into_its_session_and_the_open_one_stays() {
    // A stale check offer also reads the session that receives the fight.
    let mut road = Road::new("- [[Bridge]]\n");
    let before = road.page.file(0);
    assert_eq!(road.planned("Shrine"), Some(false));
    let bad = before.replacen("---\n", "---\ncarried_fights: my notes\n", 1);
    road.page.write(0, &bad);
    let why = road
        .plan("Shrine")
        .expect_err("no reliable place for this fight");
    let file = road.page.notes[0]
        .path
        .file_name()
        .unwrap()
        .to_str()
        .unwrap();
    assert!(
        why.contains(file) && why.contains("carried_fights"),
        "{why}"
    );
    assert_eq!(road.page.file(0), bad);
    assert_eq!(road.planned("Shrine"), None);
    road.page.write(0, &before);
    assert_eq!(road.planned("Shrine"), Some(false));

    let mut road = Road::new("");
    let (mine, open) = (road.page.notes[0].id, road.page.notes[1].id);
    road.page.it.add_scene("Pay the toll");
    road.page.it.scene_drafts.open(open);
    road.page.it.type_scene(open, "Unsent scene".into());
    road.page.type_words("Typed, not saved.\n");
    let typed = road.page.words().to_owned();
    let before = road.page.file(0);
    road.plan("Shrine").unwrap();
    let with_line = road.page.file(0);
    road.plan("shrine").unwrap();
    assert_eq!(road.page.file(0), with_line, "one line for one fight");
    let later = road.check.clone();
    road.check = road.book.event_mut(&road.journey).unwrap().checks[0].clone();
    road.plan("Shrine").unwrap();
    let both = road.page.file(0);
    assert_eq!(both.matches("[[Shrine]]").count(), 2, "one fight per check");
    for check in [&road.check, &later] {
        let mark = checks::RoadMark::new(&road.journey, check).unwrap();
        assert_eq!(both.matches(&mark.comment()).count(), 1);
    }
    assert_eq!(road.page.undo("to the plan"), None);
    assert_eq!(road.page.file(0), with_line);
    let first = road.page.it.acts.next(false).unwrap().id;
    assert_eq!(
        acts::undo(&mut road.page.it, |it| &mut it.acts, first),
        None
    );
    assert_eq!(road.page.file(0), before);
    road.check = later;
    road.plan("Shrine").unwrap();
    assert_eq!(road.page.it.selected, Some(open));
    assert_eq!(road.page.words(), typed);
    let unsent = Some((open, "Unsent scene"));
    assert_eq!(road.page.it.scene_drafts.line(), unsent);

    // The folder takes no file: the Undo keeps its line, says why, and works later.
    let why = road.page.read_only(|page| page.undo("to the plan"));
    assert!(why.is_some());
    assert_eq!(road.page.file(0), with_line);
    assert_eq!(road.page.undo("to the plan"), None);
    assert_eq!(road.page.file(0), before);
    let why = road.page.read_only(|page| {
        let chosen = checks::Planned {
            picked: None,
            name: "Shrine".into(),
            check: road.check.clone(),
            session: Some(mine),
        };
        let files = road.names.files();
        page.it.plan_check(
            &road.book,
            &road.journey,
            &chosen,
            files,
            &Default::default(),
        )
    });
    assert!(why.unwrap_err().starts_with("Plan line not added. "));
    assert_eq!(road.page.file(0), before);
    assert_eq!(road.planned("Shrine"), Some(false));

    // An outside change of the note since the act: its words stay.
    road.plan("Shrine").unwrap();
    let outside = road.page.file(0) + "Outside.\n";
    road.page.write(0, &outside);
    assert_eq!(road.page.undo("to the plan"), None);
    assert_eq!(road.page.file(0), format!("{before}Outside.\n"));

    // Its session is open and holds words that are not saved: both are written.
    road.page.write(0, &before);
    road.open(0);
    road.page.type_words("The ferry is late.\n");
    road.plan("Shrine").unwrap();
    assert!(road.page.file(0).contains("The ferry is late."));
    road.open(1);
    assert_eq!(road.page.undo("to the plan"), None);
    assert_eq!(road.page.file(0), before + "The ferry is late.\n");

    // Its file moves while it holds words that are not saved: neither file is written.
    road.open(0);
    road.page.type_words("Late again.\n");
    let moved = road.page.dir.path().join("Moved.md");
    let words = road.page.file(0);
    fs::rename(&road.page.notes[0].path, &moved).unwrap();
    road.page.it.refresh();
    assert!(road.plan("Shrine").is_err());
    assert_eq!(fs::read_to_string(&moved).unwrap(), words);
    assert!(!road.page.notes[0].path.exists() && road.page.words().contains("Late again."));
    assert_eq!(road.page.it.selected, Some(mine));
}

#[test]
fn a_rest_checks_its_file_before_ticking_a_draft_or_a_closed_plan() {
    let mut page = Page::new(&["- [ ] Long rest\n", "- [ ] Long rest\n"]);
    let (played, other) = (page.notes[0].id, page.notes[1].id);
    let folder = page.dir.path().join("East");
    fs::create_dir(&folder).unwrap();
    let path = folder.join("Tonight.md");
    fs::rename(&page.notes[0].path, &path).unwrap();
    page.it.play_shown(played, &Book::default()).unwrap();
    page.it.select(Some(other));
    assert_eq!(page.it.gv_selected(), Some(other));
    assert_eq!(page.it.gv_played(), Some(played));
    let before = fs::read(&path).unwrap();
    let selected = page.file(1);

    // The folder of the note can itself become unreadable between scans.
    let mode = fs::metadata(&folder).unwrap().permissions();
    let shut = std::os::unix::fs::PermissionsExt::from_mode(0o000);
    fs::set_permissions(&folder, shut).unwrap();
    let refused = page.it.complete_rest(played, "Long rest");
    fs::set_permissions(&folder, mode).unwrap();
    let why = refused.unwrap_err();
    assert_eq!(why.matches("East/Tonight.md").count(), 1, "{why}");

    let owner = Campaign::local(Uuid::from_u128(2), "East", &folder);
    let document = crate::content_workspace::CampaignDocument::new(&owner);
    document.unwrap().save().unwrap();
    let why = page.it.complete_rest(played, "Long rest").unwrap_err();
    assert_eq!(why.matches("East/Tonight.md").count(), 1, "{why}");
    assert!(why.contains("another campaign"), "{why}");
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(page.file(1), selected);
    page.it.read_folder();
    assert_eq!(
        page.it.gv_played(),
        None,
        "the other session cannot take the rest"
    );

    fs::remove_file(folder.join("Campaign.md")).unwrap();
    page.it.read_folder();
    page.it.select(Some(played));
    let draft = "## Plan for tonight\n- [ ] Short rest\n";
    page.it.gv_note_set(draft);
    assert_eq!(page.it.complete_rest(played, "Long rest"), Ok(None));
    assert_eq!(fs::read(&path).unwrap(), before);
    fs::write(&path, [0xff]).unwrap();
    let why = page.it.complete_rest(played, "Short rest").unwrap_err();
    assert!(why.contains("East/Tonight.md"), "{why}");
    assert_eq!(page.words(), draft);
    assert_eq!(fs::read(&path).unwrap(), [0xff]);
    fs::write(&path, before).unwrap();
    let tick = page.it.complete_rest(played, "Short rest").unwrap();
    assert!(tick.is_some());
    assert_eq!(page.words(), draft.replace("[ ]", "[x]"));
    assert!(fs::read_to_string(path).unwrap().ends_with(page.words()));
    assert_eq!(page.file(1), selected);
}

#[test]
fn editing_a_plan_visits_only_its_session() {
    let mut road = Road::new("- [[Wolves]]\n- [[Bridge]]\n");
    road.open(0);
    let (mine, other) = (road.page.notes[0].id, road.page.notes[1].id);
    let (page, book) = (&mut road.page.it, &mut road.book);
    let files = road.names.files();
    let rows = |page: &mut Sessions, book: &Book| page.plan_rows(mine, book, files, None).unwrap();
    let before = rows(page, book);
    assert_eq!(before.list.len(), 1, "the wolves have been played");
    assert_eq!(before.continues, Some(3));

    // A fight begun elsewhere still belongs to this session after a continuation.
    let bridge = &mut book.events_mut()[3];
    bridge.move_run_to(other);
    assert!(bridge.record_play(Some(mine), 10));
    let more = (0..30_000)
        .map(|at| timeline::Event::new(format!("elsewhere-{at}"), Kind::Event, Some(other)));
    book.events_mut().extend(more);
    book.touch();
    let current = rows(page, book);
    assert_eq!(current.fights, before.fights);

    let draft = page.draft.as_mut().unwrap();
    let words = draft.body.as_str().replace("[[Bridge]]", "[[Shrine]]");
    draft.body.own_words(words, None);
    draft.edited();
    PLAY_VISITS.set(0);
    let changed = rows(page, book);
    assert_eq!(changed.list[0].name, "Shrine");
    assert_eq!(changed.continues, Some(3));
    assert_eq!(PLAY_VISITS.get(), 4, "a plan edit walked other sessions");

    assert!(book.edit_event("elsewhere-1", |e| e.title = "A detour".into()));
    assert!(
        Rc::ptr_eq(&changed, &rows(page, book)),
        "a title in a different session rebuilt the plan"
    );
    let bridge = book.events()[3].id.clone();
    assert!(book.edit_event(&bridge, |e| e.result = "A truce".into()));
    let updated = rows(page, book);
    assert!(!Rc::ptr_eq(&changed, &updated), "a continued fight changed");
    assert_eq!(updated.continues, Some(3));
    book.add_long_rest(other);
    assert_eq!(
        rows(page, book).continues,
        None,
        "the later rest ends Continue"
    );
}

#[test]
fn a_continuation_takes_its_line_but_a_start_elsewhere_takes_neither() {
    let dawn = "- [[Bridge]] at dawn\n";
    let dusk = "- [[Bridge]] at dusk\n  - [ ] Watch the road\n";
    let lines = format!("{dawn}{dusk}");
    // Round one can go to an earlier or a later session with the same plan.
    for order in [[0, 1], [1, 0]] {
        let mut page = Page::new(&[&lines, &lines, &lines]);
        let [a, b] = order.map(|at| page.notes[at].id);
        page.it.select(Some(a));
        let fights = [fight("Bridge")];
        let mut book = Book::default();
        let mut plan = Plan {
            targets: targets(&fights, &[]),
            fights: &fights,
            ..Plan::empty(Revised::new(()).revision())
        };
        let rows = |page: &mut Page, id, book: &Book, plan: &Plan<'_>| {
            page.it.plan_rows(id, book, plan.files(), None).unwrap()
        };
        let mut run = ended(&fights[0], 23);
        run.plan = Some(
            rows(&mut page, a, &book, &plan).list[1]
                .place
                .clone()
                .unwrap(),
        );
        let event = book.add(Kind::Encounter, Some(b));
        book.edit_event(&event, |e| {
            e.run = run.id;
            e.record_play(Some(b), 1);
        });
        let saved = SavedRuns::new(vec![run.clone()]);
        plan.saved_runs = &saved;
        for id in [a, b] {
            assert_eq!(rows(&mut page, id, &book, &plan).list.len(), 2);
        }
        let setup = SavedRunInfo {
            standing: Standing::Unfinished,
            round: 0,
            plan: rows(&mut page, b, &book, &plan).list[1].place.clone(),
            ..ended(&fights[0], 24)
        };
        book.edit_event(&event, |e| {
            e.move_run_to(a);
            e.record_play(Some(b), 2);
        });
        for id in [a, b] {
            let pending = rows(&mut page, id, &book, &plan);
            assert_eq!(pending.list.len(), 1, "a continued fight takes its line");
            assert_eq!(
                pending.list[0].link.as_ref().unwrap().words,
                dawn.trim_end()
            );
        }
        // A plan with the very same words but no play still has both lines.
        let other = page.notes[2].id;
        assert_eq!(rows(&mut page, other, &book, &plan).list.len(), 2);
        // Play continued here, but our dusk line already has a different setup.
        let both = SavedRuns::new(vec![run, setup]);
        plan.saved_runs = &both;
        plan.saved_runs_revision = Revised::new(()).revision();
        let pending = rows(&mut page, b, &book, &plan);
        assert_eq!(
            pending.list.len(),
            2,
            "the local setup must stay on the plan"
        );
        assert_eq!(pending.list[1].paused(), Some(Uuid::from_u128(24)));
        assert_eq!(rows(&mut page, a, &book, &plan).list.len(), 1);
        assert_eq!(rows(&mut page, other, &book, &plan).list.len(), 2);
        if b == page.notes[1].id {
            page.write(2, &page.file(2).replace(&lines, ""));
            page.it.refresh();
            page.it.select(Some(other));
            assert!(rows(&mut page, other, &book, &plan).list.is_empty());
            let last = page.it.gv_last_time(&book, &plan).unwrap();
            assert_eq!(last.id, b);
            assert!(last.carry.unwrap().unwrap().contains("2 plan lines"));
            page.it.gv_carry_over(b, &plan, &book);
            let next = rows(&mut page, other, &book, &plan);
            assert_eq!(next.list.len(), 2);
            assert_eq!(next.list[0].paused(), None);
            assert_eq!(next.list[1].paused(), Some(Uuid::from_u128(24)));
            page.it.select(Some(a));
        }
        let words = page.words().replace("[ ] Watch", "[x] Watch");
        page.it.gv_note_set(&words);
        let pending = rows(&mut page, a, &book, &plan);
        assert_eq!(pending.list.len(), 1, "a nested tick cannot undo a play");
        // The last row left is still one of two choices. It cannot take the other's place.
        let last = pending.list[0].place.as_ref().unwrap();
        page.it.gv_note_set(&words.replace(dawn, ""));
        let remaining = rows(&mut page, a, &Book::default(), &plan);
        assert!(remaining.fight_line(Some(0), Some(last)).is_none());
    }
}

#[test]
fn starting_another_fight_completes_the_line_even_with_an_older_setup() {
    for carried in [false, true] {
        let dawn = "- [[Bridge]] at dawn\n";
        let lines = format!("{dawn}- [[Bridge]] at dusk\n");
        let mut page = Page::new(&[&lines, if carried { "" } else { &lines }, ""]);
        let [first, here, next] = [0, 1, 2].map(|i| page.notes[i].id);
        let owner = if carried { first } else { here };
        let fights = [fight("Bridge")];
        let mut book = Book::default();
        let mut plan = Plan {
            targets: targets(&fights, &[]),
            fights: &fights,
            ..Plan::empty(Revised::new(()).revision())
        };
        let rows = |page: &mut Page, session, book: &Book, plan: &Plan<'_>| {
            page.it
                .plan_rows(session, book, plan.files(), None)
                .unwrap()
        };
        let setup = SavedRunInfo {
            standing: Standing::Unfinished,
            round: 0,
            plan: rows(&mut page, owner, &book, &plan).list[1].place.clone(),
            ..ended(&fights[0], 24)
        };
        let saved = SavedRuns::new(vec![setup.clone()]);
        plan.saved_runs = &saved;
        plan.saved_runs_revision = Revised::new(()).revision();
        page.it.play_shown(here, &book).unwrap();
        if carried {
            let last = page.it.gv_last_time(&book, &plan).unwrap();
            assert_eq!(last.id, first);
            assert!(last.carry.unwrap().unwrap().contains("2 plan lines"));
            page.it.gv_carry_over(first, &plan, &book);
        }
        let pending = rows(&mut page, here, &book, &plan);
        assert_eq!(pending.list[1].paused(), setup.id);
        // Start another fight on the same row and finish it. The first setup still exists.
        let mut another = ended(&fights[0], 25);
        another.plan = pending.list[1].place.clone();
        let event = book.add(Kind::Encounter, Some(here));
        book.edit_event(&event, |e| {
            e.run = another.id;
            e.record_play(Some(here), 1);
        });
        let both = SavedRuns::new(vec![setup, another]);
        plan.saved_runs = &both;
        plan.saved_runs_revision = Revised::new(()).revision();
        let left = rows(&mut page, here, &book, &plan);
        assert_eq!(left.list.len(), 1, "the older setup cannot revive dusk");
        assert_eq!(left.list[0].link.as_ref().unwrap().words, dawn.trim_end());
        page.it.select(Some(next));
        let last = page.it.gv_last_time(&book, &plan).unwrap();
        assert_eq!(last.id, here);
        assert!(last.carry.unwrap().unwrap().contains("1 plan line"));
        page.it.gv_carry_over(here, &plan, &book);
        let copied = rows(&mut page, next, &book, &plan);
        assert_eq!(copied.list.len(), 1);
        assert_eq!(copied.list[0].link.as_ref().unwrap().words, dawn.trim_end());
        assert_eq!(copied.list[0].paused(), None);
    }
}

#[test]
fn a_fight_starts_at_the_check_that_its_plan_line_names() {
    let mut road = Road::new("");
    let (session, journey) = (Some(road.page.notes[0].id), road.journey.clone());
    let checks = road.book.event_mut(&journey).unwrap().checks.clone();
    let marks: Vec<_> = checks
        .iter()
        .map(|check| checks::RoadMark::new(&journey, check).unwrap())
        .collect();
    let bridge = fight("Bridge");
    let fight = RoadFight {
        source: Some(bridge.id),
        targets: targets(std::slice::from_ref(&bridge), &[]),
        runs: SavedRuns::new(vec![ended(&bridge, 124)]),
    };
    let first = format!("- [[Bridge]] {}\n", marks[0].comment());
    let second = format!("- [[Encounters/Bridge|ford]] {}\n", marks[1].comment());
    let before = road.page.file(0);
    let plan = |lines: &str| before.replacen("tonight\n", &format!("tonight\n{lines}"), 1);
    road.page.write(0, &plan(&format!("{first}{second}")));
    let shown = Plan {
        targets: targets(std::slice::from_ref(&bridge), &[]),
        fights: std::slice::from_ref(&bridge),
        ..Plan::empty(Revised::new(()).revision())
    };
    road.open(0);
    let days = |road: &mut Road, expected: [&str; 2]| {
        let rows = road.page.it.open_plan(&road.book, &shown, None);
        let labels = rows.list.iter().map(|row| match &row.what {
            What::Fight(_, Some(day)) => day.as_str(),
            _ => "no day",
        });
        assert!(labels.eq(expected));
    };
    days(&mut road, ["Day 1 · Travel", "Day 2 · Travel"]);
    // Start another fight from Encounters. A separate setup reserves only its own day.
    let lines = road.page.it.open_plan(&road.book, &shown, None);
    let waiting = |slot: usize| SavedRunInfo {
        standing: Standing::Unfinished,
        round: 0,
        plan: lines.list[slot].place.clone(),
        ..ended(&bridge, 50 + slot as u128)
    };
    for (setups, free) in [
        (vec![waiting(0)], Some(1usize)),
        (vec![waiting(1)], Some(0)),
        (vec![waiting(0), waiting(1)], None),
        (vec![], Some(0)),
    ] {
        let another = RoadFight {
            source: fight.source,
            targets: fight.targets.clone(),
            runs: SavedRuns::new(setups).with_open(Some(SavedRunInfo {
                standing: Standing::Unfinished,
                round: 0,
                ..ended(&bridge, 89)
            })),
        };
        let placed = road
            .page
            .it
            .road_at_begin(&mut road.book, session, &another);
        assert_eq!(
            placed.map(|result| result.unwrap().0),
            free.map(|slot| marks[slot].clone()),
            "an unplanned fight takes the first free day"
        );
        let view = Plan {
            targets: another.targets.clone(),
            fights: std::slice::from_ref(&bridge),
            saved_runs: &another.runs,
            ..Plan::empty(Revised::new(()).revision())
        };
        let rows = road.page.it.open_plan(&road.book, &view, None);
        assert_eq!(rows.list.len(), 2);
        for (slot, row) in rows.list.iter().enumerate() {
            assert_eq!(row.holds(None), free == Some(slot));
            assert!(row.holds(Some(lines.list[slot].place.as_ref().unwrap())));
        }
        // After closing the fight, deleting a setup cannot change which play
        // the next session sees. If there was no free line, neither was played.
        let chosen = road
            .page
            .it
            .first_free_at_start(&mut road.book, session, &another)
            .unwrap();
        let mut closed = ended(&bridge, 89);
        closed.plan = Some(chosen.clone());
        let id = closed.id.unwrap();
        assert_eq!(
            closed.planned_line(),
            free.and_then(|i| lines.list[i].place.as_ref())
        );
        let runs = SavedRuns::new(vec![closed]);
        let mut event = timeline::Event::new("fight".into(), Kind::Encounter, session);
        event.run = Some(id);
        event.played_order = 1;
        for carry in [false, true] {
            let mut done = played_in(
                std::iter::once((&event, 0, id)),
                session,
                &Carried::new(),
                &runs,
                carry,
            );
            for (i, row) in lines.list.iter().enumerate() {
                let link = row.link.as_ref().unwrap();
                assert_eq!(
                    take_played(&mut done, Some(bridge.id), link, None),
                    free != Some(i)
                );
            }
        }
        let pending = SavedRunInfo {
            standing: Standing::Unfinished,
            plan: Some(chosen),
            ..ended(&bridge, 89)
        };
        let saved = SavedRuns::new(vec![pending.clone()]);
        for runs in [&saved, &saved.with_open(Some(pending))] {
            let mut owners = runs.unfinished_from_plan(session.unwrap());
            assert_eq!(owners.next().and_then(|run| run.id), free.map(|_| id));
            assert!(owners.next().is_none());
        }
        // Plan inserts before the first pending fight, including one with a setup.
        assert_eq!(
            rows.fight_line(None, None).unwrap().mark.as_ref(),
            Some(&marks[0])
        );
    }
    assert!(
        road.book
            .edit_event(&journey, |e| e.title = "To sea".into())
    );
    days(&mut road, ["Day 1 · To sea", "Day 2 · To sea"]);
    assert!(road.book.edit_event(&journey, |e| e.title.clear()));
    road.book.save();
    assert!(!road.book.unsaved());
    road.open(1);
    let (page, book) = (&mut road.page.it, &mut road.book);
    let (mark, within) = page.road_at_begin(book, session, &fight).unwrap().unwrap();
    assert_eq!(mark, marks[0]);
    let setup = timeline::RunFact {
        id: Uuid::from_u128(456),
        copied_from: None,
        name: "Bridge".into(),
        round: 1,
        state: timeline::RunState::Setup,
        past_outcomes: Default::default(),
        act: Default::default(),
    };
    let mut running = setup.clone();
    running.state = timeline::RunState::Running;
    book.record_change(Some(&setup), &running, session, Some(&within));

    // While the fight starts, a sync brings a play of the first line. The fight goes after the
    // last event, not to a check that is not its own.
    let mut outside = Book::default();
    outside.open(Some(road.page.dir.path()));
    let mut played = outside.events().iter();
    let played = played.find(|event| event.title == "Bridge").unwrap();
    let played = played.id.clone();
    outside.event_mut(&played).unwrap().run = Some(Uuid::from_u128(124));
    outside.touch();
    outside.save();
    let why = page.confirm_road(book, session, running.id, &fight, &mark);
    assert_eq!(why, Some(checks::ROAD_CHANGED));
    let at = book.of_run(running.id).next().unwrap().0;
    assert_eq!(timeline::clock(book.events())[at], Some(2 * 1440));

    // The note is read as its file is now: the second line, no mark, no note.
    let mark = page.road_mark(session, &fight, book, None);
    assert_eq!(mark.as_ref(), Some(&marks[1]));
    let bad = road
        .page
        .file(0)
        .replacen("---\n", "---\ncarried_fights: my notes\n", 1);
    road.page.write(0, &bad);
    assert!(
        road.page
            .it
            .road_mark(session, &fight, book, None)
            .is_none()
    );
    assert_eq!(road.page.file(0), bad);
    road.page.write(0, &plan("- [[Bridge]]\n- [[Bridge]]\n"));
    assert!(road.page.it.road_at_begin(book, session, &fight).is_none());
    fs::remove_file(&road.page.notes[0].path).unwrap();
    assert!(road.page.it.road_at_begin(book, session, &fight).is_none());

    // A sync can bring a campaign into a subfolder between two scans of the sessions.
    let mut road = Road::new("");
    road.plan("Bridge").unwrap();
    let other = road.page.dir.path().join("Other");
    fs::create_dir(&other).unwrap();
    let note = &road.page.notes[0];
    let path = other.join(note.path.file_name().unwrap());
    fs::rename(&note.path, &path).unwrap();
    let before = fs::read(&path).unwrap();
    let (page, book) = (&mut road.page.it, &mut road.book);
    page.play_shown(note.id, book).unwrap();
    page.select(Some(road.page.notes[1].id));
    let session = page.current();
    assert_eq!(session, Some(note.id));
    assert_eq!(page.run_destination(), session);
    let rows = page.plan_rows(note.id, book, shown.files(), None).unwrap();
    let expected = checks::RoadMark::new(&road.journey, &road.check).unwrap();
    assert_eq!(rows.plans("Bridge", Some(&expected)), Some(true));
    let (mark, within) = page.road_at_begin(book, session, &fight).unwrap().unwrap();
    assert_eq!(mark, expected);
    book.record_change(Some(&setup), &running, session, Some(&within));

    let campaign = Campaign::local(Uuid::from_u128(2), "Other", &other);
    let document = crate::content_workspace::CampaignDocument::new(&campaign);
    document.unwrap().save().unwrap();
    let at_begin = page.road_at_begin(book, session, &fight);
    page.disk_checks += 1;
    let fault = page.plan_rows(note.id, book, shown.files(), None).err();
    let why = page.confirm_road(book, session, running.id, &fight, &mark);
    let at = book.of_run(running.id).next().unwrap().0;
    assert_eq!(
        (
            at_begin.is_none(),
            fault.is_some(),
            why,
            timeline::clock(book.events())[at]
        ),
        (true, true, Some(checks::ROAD_CHANGED), Some(2 * 1440)),
    );
    let name = path.strip_prefix(road.page.dir.path()).unwrap();
    assert!(fault.unwrap().words.contains(&name.display().to_string()));
    assert_eq!(fs::read(&path).unwrap(), before);

    // A separate sessions folder can still give a fight its place on the road.
    let external = tempfile::tempdir().unwrap();
    let campaign = Campaign::local(Uuid::from_u128(1), "Marches", external.path());
    crate::content_workspace::CampaignDocument::new(&campaign)
        .unwrap()
        .save()
        .unwrap();
    let folder =
        crate::sessions::save_folder(&campaign, road.page.dir.path().to_str().unwrap()).unwrap();
    page.folder = Some(crate::sessions::open_folder(&campaign).unwrap());
    assert_eq!(page.folder.as_ref(), Some(&folder));
    page.campaign = Some(campaign);
    page.disk_checks += 1;
    assert!(
        page.plan_rows(note.id, book, shown.files(), None).is_err(),
        "An external folder still contains Other/Campaign.md"
    );
    assert!(page.road_mark(session, &fight, book, None).is_none());
    fs::remove_file(other.join("Campaign.md")).unwrap();
    page.disk_checks += 1;
    let rows = page.plan_rows(note.id, book, shown.files(), None).unwrap();
    assert_eq!(rows.plans("Bridge", Some(&mark)), Some(true));
    assert_eq!(page.road_mark(session, &fight, book, None), Some(mark));
}

#[test]
fn a_menu_pick_links_its_own_file() {
    let mut fights: Vec<_> = (0..10_000)
        .map(|at| fight(&format!("Fight {at}")))
        .collect();
    fights.extend(["Bridge", "Bridge #2", "Wolf Den", "Old Den", "Ash"].map(fight));
    fights[10_003].id = fights[10_002].id;
    fights[10_004].path = "Ash.md".into();
    let groups = [group("Ash")];
    let still = Revised::new(()).revision();
    let plan = Plan {
        targets: targets(&fights, &groups),
        fights: &fights,
        groups: &groups,
        ..Plan::empty(still)
    };
    for (at, answer) in [
        (7, "[[Encounters/Fight 7|Fight 7]]"),
        (10_000, "[[Encounters/Bridge|Bridge]]"),
        (10_001, "would not lead to Encounters/Bridge #2.md"),
        (10_002, "Another file has the id of Encounters/Wolf Den.md"),
        (10_004, "More than one fight or group is named Ash"),
    ] {
        let file = AddFile {
            id: fights[at].id,
            path: fights[at].path.as_str().into(),
        };
        let link = plan_link_to(&plan.targets, false, &file);
        let (Ok(words) | Err(words)) = &link;
        let same = words == answer || link.is_err() && words.contains(answer);
        assert!(same, "{link:?}");
        let gone = AddFile {
            id: Uuid::new_v4(),
            ..file
        };
        let why = plan_link_to(&plan.targets, false, &gone).unwrap_err();
        assert!(why.contains("is no longer in the campaign"), "{why}");
    }
    let original = group("Patrol");
    let mut copy = group("Patrol");
    let other = Arc::make_mut(&mut copy);
    other.id = original.id;
    other.path = "Groups/Copy/Patrol.md".into();
    let groups = [original, copy];
    let names = targets(&[], &groups);
    for group in &groups {
        let file = AddFile {
            id: group.id,
            path: group.path.as_str().into(),
        };
        let why = plan_link_to(&names, true, &file).unwrap_err();
        assert!(
            why.contains("outside the campaign") && !why.contains("Rename"),
            "{why}"
        );
        assert!(
            groups.iter().all(|g| why.contains(g.path.as_str())),
            "{why}"
        );
    }
    // A frame with no change makes neither the rows nor the names again.
    let mut page = Page::new(&["- [[Fight 7]]\n"]).it;
    let book = Book::default();
    let mut frame = || {
        let rows = page.open_plan(&book, &plan, None);
        (rows, page.add_names(&plan).clone())
    };
    let (first, next) = (frame(), frame());
    assert_eq!(first.0.list.len(), 1);
    assert!(Rc::ptr_eq(&first.0, &next.0) && Arc::ptr_eq(&first.1, &next.1));
}

#[test]
fn scene_words_stay_with_their_session() {
    let mut page = Page::new(&["", ""]);
    let [a, b] = [0, 1].map(|at| page.notes[at].id);
    for (session, words) in [(a, "At the bridge"), (b, "At the mill")] {
        page.it.select(Some(session));
        page.it.open_scene_field();
        page.it.type_scene(session, words.into());
        page.it
            .type_scene(if session == a { b } else { a }, "Late".into());
    }
    page.it.select(Some(a));
    assert_eq!(page.it.scene_field(), Some((a, "At the bridge")));
    page.it.close_scene_field();
    assert_eq!(page.it.scene_field(), None);
    page.it.add_typed_scene(a);
    page.it.open_scene_field();
    page.it.add_typed_scene(b);
    assert!(!page.file(0).contains("- [ ]"), "an Enter that came late");
    page.it.add_typed_scene(a);
    assert!(page.file(0).contains("- [ ] At the bridge\n"));
    assert_eq!(page.it.scene_field(), Some((a, "")));
    // Only a missing session's draft can be discarded from Review.
    let discard = |page: &mut Page| page.it.drop_lost_scene(b, "At the mill");
    assert!(discard(&mut page).is_none());
    let original = page.file(1);
    fs::remove_file(&page.notes[1].path).unwrap();
    page.it.refresh();
    assert!(page.it.drop_lost_scene(b, "Earlier words").is_none());
    let taken = discard(&mut page).unwrap();
    assert!(discard(&mut page).is_none());
    assert!(page.it.put_scene_back(taken));
    page.write(1, &original);
    page.it.refresh();
    page.it.select(Some(b));
    assert_eq!(page.it.scene_field(), Some((b, "At the mill")));
}

/// Two ended fights of session 1, `Bridge` and `Shrine`, with their run files.
struct Fights {
    page: Page,
    book: Book,
    runs: PathBuf,
    ids: [Uuid; 2],
    events: [String; 2],
}

const LOOT: &str = "## Loot and rewards\n\n## Open threads\n";

/// The saved run that holds this id.
fn run_file(runs: &Path, id: Uuid) -> PathBuf {
    let holds = |path: &PathBuf| fs::read_to_string(path).unwrap().contains(&id.to_string());
    let mut files = fs::read_dir(runs).unwrap().map(|file| file.unwrap().path());
    files.find(holds).unwrap()
}

impl Fights {
    fn new(headings: &str) -> Self {
        // The run writer is the app's, reached here through Encounters.
        use splat_encounters_ui::encounter_run::{Participant, write_ended_run};
        let page = Page::new(&[headings, headings]);
        let runs = page.dir.path().join("Runs");
        fs::create_dir_all(&runs).unwrap();
        let mut book = Book::default();
        book.open(Some(page.dir.path()));
        let ids = [("Bridge", "1 (XP 200; PB +2)"), ("Shrine", "")].map(|(name, cr)| {
            let fields = format!(
                "splat_id: {}\nsplat_kind: creature\nsplat_name: Wolf\nsplat_creature: {{type: beast, cr_text: \"{cr}\"}}\nsplat_stats:\n  max_hp: {{value: 11}}\n  armor_class: {{value: 13}}\n",
                Uuid::new_v4()
            );
            let text = splat::content::formats::fixture("Wolf.md", &fields, "\n## Actions\nBite.\n");
            let wolf = splat::content::Entry::parse("Wolf.md", &text.unwrap()).unwrap();
            let none = serde_yaml_ng::Mapping::new();
            let wolf = Participant::new("wolf".into(), "enemies".into(), wolf, &none, true);
            let (campaign, wolves) = (Uuid::from_u128(1), vec![wolf.unwrap()]);
            let details = format!("# {name}\n\n## Loot\n\n- 30 gp\n");
            let source = Uuid::new_v4();
            let fact = write_ended_run(campaign, &runs, name, source, "Won", wolves, &details);
            let fact = fact.unwrap();
            let path = run_file(&runs, fact.id);
            let text = fs::read_to_string(&path).unwrap();
            let mut run: serde_json::Value = serde_json::from_str(&text).unwrap();
            run["state"]["participants"][0]["hp"] = 0.into();
            fs::write(&path, run.to_string()).unwrap();
            book.record_run(&fact, Some(page.notes[0].id), false);
            fact.id
        });
        book.save();
        let events = ids.map(|run| {
            let at = book.of_run(run).next().unwrap().0;
            book.events()[at].id.clone()
        });
        Self {
            page,
            book,
            runs,
            ids,
            events,
        }
    }

    fn block(&self, at: usize) -> String {
        let (event, name) = (&self.events[at], ["Bridge", "Shrine"][at]);
        let xp = [
            "XP 200 for 1 at 0 HP",
            "XP 0. XP not known for Wolf: enter an award here.",
        ][at];
        format!("- [[Timeline#^{event}|{name}]]\n  - {xp}\n  - 30 gp\n")
    }

    fn add(&mut self, at: usize) {
        let (event, run) = (self.events[at].clone(), self.ids[at]);
        let offer = self.page.it.plan_offer(&event, run, &self.book).unwrap();
        let plan = Plan {
            run_directory: Some(self.runs.clone()),
            ..Plan::empty(Revised::new(()).revision())
        };
        self.page.it.add_plan_rewards(&offer, &mut self.book, &plan);
    }

    /// The XP line under the plan of the open note.
    fn xp(&mut self) -> Option<String> {
        let plan = Plan::empty(Revised::new(()).revision());
        self.page.it.open_plan(&self.book, &plan, None).xp.clone()
    }

    fn undo(&mut self, at: usize) -> Option<String> {
        self.page
            .undo(["for “Bridge” added", "for “Shrine” added"][at])
    }

    /// The rewards of `Bridge` on the page of its run.
    fn shown(&mut self) -> Result<RunRewards, String> {
        match self.page.it.gv_run_rewards(&mut self.book, self.ids[0])? {
            Some(RewardRow::Ready(row, _)) => Ok(row),
            Some(RewardRow::Choose(sessions)) => Err(format!("{} sessions", sessions.len())),
            None => Err("no session".into()),
        }
    }

    fn press(&mut self, shown: &RunRewards) {
        let runs = Some(self.runs.as_path());
        let page = &mut self.page.it;
        page.gv_press_run_rewards(shown, &mut self.book, runs, None, SavedRuns::none());
    }
}

#[test]
fn rewards_take_back_their_own_bytes_in_any_order() {
    for (headings, crlf) in [
        (LOOT, false),
        ("## Loot and rewards\n## Open threads\n", false),
        (LOOT, true),
    ] {
        for order in [[0, 1], [1, 0]] {
            let mut fights = Fights::new(headings);
            let start = fights.page.file(0);
            if crlf {
                fights.page.write(0, &start.replace('\n', "\r\n"));
            }
            fights.add(0);
            let act = fights.page.it.acts.newest_first().next().unwrap();
            let said =
                "Session 1: Road · Rewards for “Bridge” added under Loot and rewards. XP 200.";
            assert_eq!(act.words, said);
            fights.add(1);
            let labels = fights.page.it.acts.newest_first().take(2);
            assert_eq!(
                labels.map(|act| act.undo.as_deref()).collect::<Vec<_>>(),
                [
                    Some("Undo add rewards for “Shrine” to Session 1: Road"),
                    Some("Undo add rewards for “Bridge” to Session 1: Road"),
                ]
            );
            let xp = "XP this session: 200 for 2 fights.";
            assert_eq!(fights.xp().as_deref(), Some(xp));
            let both = [0, 1].map(|at| fights.block(at)).concat();
            let file = fights.page.file(0);
            assert!(file.contains(&both), "{file}");
            assert_eq!(fights.undo(order[0]), None);
            assert!(fights.page.file(0).contains(&fights.block(order[1])));
            assert_eq!(fights.undo(order[1]), None);
            assert_eq!(fights.xp(), None);
            assert_eq!(fights.page.file(0), start, "{headings:?} {order:?}");
        }
    }
    // Words that came after the act, typed or from outside, keep the block.
    for outside in [false, true] {
        let mut fights = Fights::new(LOOT);
        fights.add(0);
        fights.add(1);
        if outside {
            let later = fights.page.file(0);
            let later = later.replace("## Open", "The gate shut.\n\n## Open");
            fights.page.write(0, &later);
        } else {
            fights.page.type_words("Q");
            fights.page.it.flush();
        }
        let later = fights.page.file(0);
        for at in [0, 1] {
            let why = fights.undo(at).unwrap();
            assert!(why.contains("not taken back. The note changed"), "{why}");
        }
        assert_eq!(fights.page.file(0), later);
    }
}

#[test]
fn rewards_that_the_disk_refuses_wait_or_say_so() {
    let mut fights = Fights::new(LOOT);
    let before = fights.page.file(0);
    splat_content_ui::note_draft::FAILING_WRITES.set(Some(28));
    fights.add(0);
    assert_eq!(fights.page.file(0), before);
    assert_eq!(fights.shown().unwrap().status, RewardStatus::InDraft);
    splat_content_ui::note_draft::FAILING_WRITES.set(None);
    fights.page.it.flush();
    assert_eq!(fights.shown().unwrap().status, RewardStatus::InNotes);
    assert!(fights.page.file(0).contains(&fights.block(0)));
    // The history can keep nothing: the open note and its file keep the rewards.
    let config = tempfile::tempdir().unwrap();
    let history = splat_campaign::history::broken(config.path(), config.path());
    let why = fights.undo(0).unwrap();
    assert!(why.contains("history.sqlite"), "{why}");
    fights.page.it.flush();
    assert!(fights.page.file(0).contains(&fights.block(0)));
    assert!(fights.page.words().contains(&fights.block(0)));
    drop(history);
    assert_eq!(fights.undo(0), None);
    assert_eq!(fights.page.file(0), before);

    // The note is closed: nothing waits, the reason shows, and the next press writes it.
    fights.page.it.select(Some(fights.page.notes[1].id));
    let shown = fights.shown().unwrap();
    splat_content_ui::note_draft::FAILING_WRITES.set(Some(28));
    fights.press(&shown);
    splat_content_ui::note_draft::FAILING_WRITES.set(None);
    let shown = fights.shown().unwrap();
    assert!(shown.notice.is_some() && shown.status == RewardStatus::Available);
    assert_eq!(fights.page.file(0), before);
    fights.press(&shown);
    assert!(fights.page.file(0).contains(&fights.block(0)));

    // The note waits for the DM's choice: nothing is written, and the reason names the note.
    let mut fights = Fights::new(LOOT);
    let shown = fights.shown().unwrap();
    let outside = fights.page.conflict();
    fights.press(&shown);
    let notice = fights.shown().unwrap().notice.unwrap();
    assert!(notice.ends_with(WAITS), "{notice}");
    assert_eq!(fights.page.file(0), outside);
}

#[test]
fn the_page_of_a_run_adds_rewards_to_a_closed_note() {
    let mut fights = Fights::new(LOOT);
    let [mine, other] = [0, 1].map(|at| fights.page.notes[at].id);
    let before = fights.page.file(0);
    fights.page.it.select(Some(other));
    fights.page.type_words("A question for the mayor.");
    let typed = fights.page.words().to_owned();
    let add = fights.shown().unwrap();
    fights.press(&add);
    let added = fights.page.file(0);
    assert!(added.contains(&fights.block(0)));
    fights.press(&add);
    assert_eq!(fights.page.file(0), added, "two presses, one award");
    let undo = fights.shown().unwrap();
    assert_eq!(undo.notice, None);
    let moved = fights.page.dir.path().join("Renamed.md");
    fs::rename(&fights.page.notes[0].path, &moved).unwrap();
    fights.press(&undo);
    assert_eq!(fs::read_to_string(&moved).unwrap(), before);
    fs::rename(&moved, &fights.page.notes[0].path).unwrap();
    fights.page.it.refresh();

    // Files that changed since the press was drawn: no award goes to a wrong place.
    let copy = fights.page.dir.path().join("copy.md");
    fs::copy(&fights.page.notes[0].path, &copy).unwrap();
    fights.press(&add);
    fs::remove_file(&copy).unwrap();
    fights.page.it.refresh();
    let run = run_file(&fights.runs, fights.ids[0]);
    fs::copy(&run, fights.runs.join("copy.json")).unwrap();
    fights.press(&add);
    assert!(fights.shown().unwrap().notice.is_some());
    let why = fights.shown().unwrap().notice.unwrap();
    let id = fights.ids[0];
    assert!(why.starts_with(&format!(
        "Rewards for “Bridge” not added. Splat cannot read the saved fight, so its rewards are not known. Several files use fight ID {id}:"
    )));
    assert_eq!(fights.page.file(0), before);
    fs::remove_file(fights.runs.join("copy.json")).unwrap();
    let saved = fs::read(&run).unwrap();
    fs::write(&run, b"{").unwrap();
    fights.press(&add);
    let why = fights.shown().unwrap().notice.unwrap();
    assert!(why.contains(&format!("no readable file for fight {id}")));
    assert!(why.contains("repair it or restore it from a backup"));
    assert_eq!(fights.page.file(0), before);
    fs::write(&run, saved).unwrap();
    let mut outside = Book::default();
    outside.open(Some(fights.page.dir.path()));
    outside.edit_event(&fights.events[0], |event| event.move_run_to(other));
    outside.save();
    fights.press(&add);
    assert_eq!(fights.page.file(0), before);
    assert_eq!(fights.page.it.selected, Some(other));
    assert_eq!(fights.page.words(), typed);

    // A fight over two sessions asks which one. An award with no XP there is the next choice.
    fights.book.edit_event(&fights.events[0], |event| {
        event.move_run_to(mine);
        event.record_play(Some(other), 9);
    });
    fights.book.save();
    assert_eq!(fights.shown().err().as_deref(), Some("2 sessions"));
    let no_xp =
        format!("{LOOT}\n").replacen("\n\n", "\n\n- [[Timeline#^{}|Shrine]]\n  - Key\n\n", 1);
    let no_xp = no_xp.replace("{}", &fights.events[1]);
    fights.page.write(0, &before.replace(LOOT, &no_xp));
    fights.page.it.gv_choose_reward_session(fights.ids[0], mine);
    fights.page.it.refresh();
    let shown = fights.shown().unwrap();
    assert_eq!(shown.offer.note(), mine);
    assert!(!shown.offer.include_xp);
}

#[test]
fn a_linked_session_can_gain_rewards_between_review_and_press() {
    for source in ["closed", "open", "draft", "missing"] {
        let mut fights = Fights::new(LOOT);
        let [mine, other] = [0, 1].map(|at| fights.page.notes[at].id);
        fights.book.edit_event(&fights.events[0], |event| {
            event.record_play(Some(other), 9);
        });
        fights.book.save();
        let original = fights.page.file(1);
        if source == "missing" {
            fs::remove_file(&fights.page.notes[1].path).unwrap();
            fights.page.it.refresh();
        } else if source != "closed" {
            fights.page.it.select(Some(other));
        }
        fights.page.it.gv_choose_reward_session(fights.ids[0], mine);
        let shown = fights.shown().unwrap();
        let before = fights.page.file(0);
        let block = fights.block(0);
        if source == "missing" {
            let name = crate::sessions::path_name(&fights.page.notes[1].path);
            let warning = format!("Splat cannot check for rewards in {name}.");
            assert!(shown.offer.other_notes().any(|(_, words)| words == warning));
            assert_eq!(shown.offer.action(), "Add rewards");
            assert_eq!(shown.offer.xp_warning(), None);
            fights.press(&shown);
            assert!(fights.page.file(0).contains(&block));
            assert_eq!(fights.undo(0), None);
            assert_eq!(fights.page.file(0), before);
        }
        if source == "draft" {
            fights.page.type_words(&block);
        } else {
            let award = original.replace(
                LOOT,
                &format!("## Loot and rewards\n\n{block}\n## Open threads\n"),
            );
            fights.page.write(1, &award);
        }
        let award = fights.page.file(1);
        fights.press(&shown);
        assert_eq!(
            fights.page.file(0),
            before,
            "a stale offer copied the award"
        );
        let reviewed = fights.shown().unwrap();
        assert!(
            reviewed
                .notice
                .as_deref()
                .unwrap()
                .contains("another session changed")
        );
        assert_ne!(reviewed.offer, shown.offer);
        // A second copy is a new choice. Its Undo leaves the first award intact.
        fights.press(&reviewed);
        assert!(fights.page.file(0).contains(&fights.block(0)));
        assert_eq!(fights.undo(0), None);
        assert_eq!(fights.page.file(0), before);
        assert_eq!(fights.page.file(1), award);
        if source == "draft" {
            assert!(fights.page.words().ends_with(&block));
        }
    }
}

#[test]
fn the_players_of_a_played_fight_follow_the_party_bar() {
    let row = |id: u128, player| crate::encounter_run::FightRow {
        id: Uuid::from_u128(id),
        name: id.to_string(),
        player,
        armor_class: None,
        initiative_bonus: None,
        spent_inspiration: false,
        hp: Some(1),
        max_hp: Some(2),
        temporary_hp: 0,
        death_saves: (0, 0),
        conditions: Vec::new(),
        present: true,
        concentration: false,
    };
    let rows = [row(3, true), row(9, false), row(8, true), row(2, true)];
    let party = [1, 2, 3].map(Uuid::from_u128);
    let names = in_party_order(&rows, &party)
        .into_iter()
        .map(|row| row.id.as_u128());
    assert_eq!(names.collect::<Vec<_>>(), [2, 3, 8]);
}
