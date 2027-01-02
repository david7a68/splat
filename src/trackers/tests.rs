#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use super::*;
use crate::design::acts;
use crate::timeline::{Book, Kind};
use ledger::{Delta, Entry, Ledger, NoticeAct, NoticeRef, Op};
use splat_content_ui::content_workspace::{CampaignDocument, Catalogue};
use splat_content_ui::lookup::ContentIndex;
use splat_encounters_ui::encounter_settings::{Options, house_rule_note_text};
use splat_encounters_ui::tournament_fixtures::{write_race, wrong_rule_list};
use std::fs;
use view::{AskedIn, TrackerLine};

const HERE: AskedIn = AskedIn::Trackers;
const TONIGHT: Uuid = Uuid::from_u128(1);

/// The Tournament note in play, with its tables and the campaign's Timeline.
struct Race {
    _dir: tempfile::TempDir,
    campaign: Campaign,
    trackers: Trackers,
    index: Arc<ContentIndex>,
    timeline: Book,
}

fn race() -> Race {
    let dir = tempfile::tempdir().unwrap();
    let campaign = Campaign::local(Uuid::new_v4(), "Heralds", dir.path());
    CampaignDocument::new(&campaign).unwrap().save().unwrap();
    write_race(&campaign);
    let mut timeline = Book::default();
    timeline.open(Some(dir.path()));
    let mut race = Race {
        _dir: dir,
        index: Arc::new(ContentIndex::load(&[], Some(&campaign)).unwrap()),
        campaign,
        trackers: Trackers::with_ids(crate::hermetic::new_uuid),
        timeline,
    };
    race.poll();
    race
}

impl Race {
    fn poll(&mut self) {
        let (index, campaign) = (Some(self.index.clone()), Some(&self.campaign));
        let trackers = &mut self.trackers;
        poll(trackers, index, campaign, Some(TONIGHT), &self.timeline);
    }

    /// The window got focus: the notes are read again.
    fn read_again(&mut self) {
        self.index = Arc::new(ContentIndex::load(&[], Some(&self.campaign)).unwrap());
        self.poll();
    }

    fn edit_note(&mut self, edit: impl Fn(&str) -> String) {
        let note = self.campaign.path.join("Tournament.md");
        let text = fs::read_to_string(&note).unwrap();
        assert_ne!(edit(&text), text);
        fs::write(&note, edit(&text)).unwrap();
        self.read_again();
    }

    fn add_event(&mut self, kind: Kind, length: &str) -> String {
        let id = self.timeline.add(kind, Some(TONIGHT));
        self.timeline.event_mut(&id).unwrap().duration = length.into();
        self.timeline.touch();
        self.timeline.save();
        self.trackers.follow_clock(clock(&self.timeline));
        id
    }

    fn ledger_file(&self) -> std::path::PathBuf {
        ledger::path(&self.campaign.path)
    }

    fn file(&self) -> String {
        fs::read_to_string(self.ledger_file()).unwrap_or_default()
    }

    /// Another program writes the ledger.
    fn write_file(&mut self, text: &str) {
        fs::write(self.ledger_file(), text).unwrap();
    }
}

fn value(t: &Trackers, key: &str, line: Option<&str>) -> i64 {
    t.state.value(&t.rules, key, line)
}

fn press(t: &mut Trackers, key: &str, line: Option<&str>, label: &str) {
    let quick = &t.rules.def(key).unwrap().quick;
    let quick = quick.iter().find(|quick| quick.label == label).unwrap();
    t.press_quick(&ActionRef::of(key, line, quick), &HERE);
}

fn type_value(t: &mut Trackers, key: &str, line: Option<&str>, words: &str) {
    let at = TrackerLine {
        tracker: key.into(),
        line: line.map(str::to_owned),
    };
    t.ask_value(at, value(t, key, line), &HERE);
    t.set_typed(&HERE, words);
    t.end_asking(&HERE, true);
}

/// The words of the newest act.
fn said(t: &Trackers) -> String {
    let newest = t.acts.newest_first().next();
    newest.map(|act| act.words.clone()).unwrap_or_default()
}

/// Press the Undo of the newest act of `store` whose label holds `label`. Why it did nothing.
fn undo(
    t: &mut Trackers,
    store: fn(&mut Trackers) -> &mut crate::design::Acts<Trackers>,
    label: &str,
) -> Option<String> {
    let holds = |act: &&acts::Act<Trackers>| act.undo.as_ref().is_some_and(|u| u.contains(label));
    let id = store(t).newest_first().find(holds).expect("an Undo").id;
    acts::undo(t, store, id)
}

/// Press the Undo of the oldest act whose label holds `label`.
fn undo_oldest(t: &mut Trackers, label: &str) -> Option<String> {
    let holds = |act: &&acts::Act<Trackers>| act.undo.as_ref().is_some_and(|u| u.contains(label));
    let id = t.acts.newest_first().filter(holds).last().unwrap().id;
    acts::undo(t, |t| &mut t.acts, id)
}

/// Press the button `label` of a result. False: no result has it.
fn offer(t: &mut Trackers, label: &str) -> bool {
    let run = {
        let mut offers = t.acts.newest_first().flat_map(|act| &act.offers);
        let found = offers.find(|(other, _)| other == label);
        found.map(|(_, run)| run.clone())
    };
    run.map(|run| run(t)).is_some()
}

fn undo_act(t: &mut Trackers, label: &str) -> Option<String> {
    undo(t, |t| &mut t.acts, label)
}

fn redo_act(t: &mut Trackers) -> Option<String> {
    let id = t.acts.next(true).expect("a tracker press to redo").id;
    acts::undo(t, |t| &mut t.acts, id)
}

fn undo_delete(t: &mut Trackers, label: &str) -> Option<String> {
    undo(t, |t| &mut t.deleted, label)
}

fn roll_on(t: &mut Trackers, row: &view::DueRow, table: usize, automatic: bool, book: &Book) {
    let (notice, roll) = (&row.notice, &row.rolls[table]);
    t.roll(notice, roll, automatic, clock(book));
}

fn entry(t: &Trackers, key: &str, at: usize) -> Entry {
    t.history[key][at].entry.clone()
}

fn delete(t: &mut Trackers, entry: &Entry) -> String {
    let note = t.rules.trackers[0].note;
    let deletion = t.deletion(history::Place::History(note), entry);
    t.delete(&deletion);
    t.deleted.newest_first().next().unwrap().words.clone()
}

#[test]
fn repeated_actions_name_the_tracker_and_team() {
    let line = Some("Old Guard");
    let mut changed = race();
    press(&mut changed.trackers, "members", line, "Lose member");
    let old = "Undo: Lose member: Old Guard";
    let id = changed.trackers.acts.newest_first().next().unwrap().id;
    let label = |t: &Trackers| {
        let press = t.acts.newest_first().find(|act| act.id == id).unwrap();
        press.undo.clone().unwrap()
    };
    assert_eq!(label(&changed.trackers), old);
    changed.edit_note(|words| words.replace("label: Lose seal", "label: Lose member"));
    let undo = "Undo: Team members left · Lose member: Old Guard";
    let t = &mut changed.trackers;
    assert_eq!(label(t), undo);
    press(t, "seals", line, "Take seal");
    assert_eq!(undo_act(t, undo), None);
    assert_eq!(value(t, "members", line), 3);
    assert_eq!(value(t, "seals", line), 1);
    changed.edit_note(|words| words.replacen("label: Lose member", "label: Lose seal", 1));
    assert_eq!(redo_act(&mut changed.trackers), None);
    assert_eq!(label(&changed.trackers), old);
    assert_eq!(value(&changed.trackers, "members", line), 2);
    assert_eq!(value(&changed.trackers, "seals", line), 1);

    let mut race = race();
    race.edit_note(|words| words.replace("label: Lose member", "label: Lose seal"));
    let t = &mut race.trackers;
    press(t, "seals", line, "Lose seal");
    assert!(said(t).starts_with("Nothing was recorded for Seals · Lose seal: Old Guard."));
    press(t, "members", line, "Lose seal");
    let undo = "Undo: Team members left · Lose seal: Old Guard";
    assert_eq!(
        t.acts.newest_first().next().unwrap().undo.as_deref(),
        Some(undo)
    );
    assert_eq!(undo_act(t, undo), None);
    assert_eq!(value(t, "members", line), 3);
}

#[test]
fn a_race_runs_between_fights() {
    // An unrelated press still anchors Keyring in the file, but it cannot supply Old Guard's turn.
    let mut turns = race();
    let t = &mut turns.trackers;
    press(t, "race_clock", None, "Cistern or Sands");
    let bell = t.due_rows[0].clone();
    roll_on(t, &bell, 0, true, &turns.timeline);
    assert!(said(t).contains("for Old Guard:"));
    press(t, "favor", None, "Crowd loves it");
    let bell = t.due_rows[0].clone();
    roll_on(t, &bell, 0, true, &turns.timeline);
    assert!(said(t).contains("for Keyring:"));
    assert_eq!(undo_act(t, "Rival Track roll"), None);
    let mut outside = t.ledger.clone();
    outside.changes.remove(1);
    let changed = outside.render(&turns.file()).unwrap();
    turns.write_file(&changed);
    assert_eq!(
        redo_act(&mut turns.trackers).as_deref(),
        Some(LEDGER_CHANGED)
    );
    assert_eq!(turns.file(), changed);

    let mut race = race();
    let t = &mut race.trackers;
    let good = |tracker: &Tracker| tracker.def.is_ok();
    assert!(t.rules.trackers.len() == 6 && t.rules.trackers.iter().all(good));
    press(t, "race_clock", None, "Cistern or Sands");
    assert_eq!(said(t), "Elapsed race time changed to 20. Bell is due.");

    // Each name of `for:` gets one roll. A table with no names rolls as often as it is pressed.
    let roll = |t: &mut Trackers, table: usize| {
        let row = t.due_rows[0].clone();
        roll_on(t, &row, table, true, &race.timeline);
    };
    for name in ["Old Guard", "Keyring", "Convicts"] {
        roll(t, 0);
        assert!(said(t).contains(&format!(" on Rival Track for {name}: ")));
    }
    let rolled = (t.ledger.clone(), said(t));
    assert_eq!(undo_act(t, "Rival Track roll"), None);
    assert_eq!(redo_act(t), None);
    assert_eq!((t.ledger.clone(), said(t)), rolled, "no new roll on Redo");
    // Only the latest roll of a turn can go, and a deleted one comes back only to its own turn.
    let words = "Undo or delete “Rival Track roll” first.";
    assert_eq!(undo_oldest(t, "Rival Track roll").as_deref(), Some(words));
    let rolls = [1, 3].map(|at| entry(t, "race_clock", at));
    assert!(delete(t, &rolls[0]).ends_with(words));
    delete(t, &rolls[1]);
    roll(t, 0);
    assert_eq!(undo_delete(t, "Rival Track roll").as_deref(), Some(words));
    assert_eq!(undo_act(t, "Rival Track roll"), None);
    let typed = t.due_rows[0].rolls[0].key.clone();
    t.type_roll(&typed, "5");
    assert_eq!(undo_act(t, "Rival Track roll"), None);
    assert_eq!(
        t.typed_roll(&typed),
        "",
        "the number was for another player"
    );
    roll(t, 0);
    roll(t, 0);
    let kept = t.ledger.clone();
    roll(t, 0);
    assert!(said(t).ends_with("Each name has its roll."));
    assert_eq!(t.ledger, kept, "a refused act writes nothing");
    let row = t.due_rows[0].clone();
    t.type_roll(&row.rolls[1].key, "9");
    roll_on(t, &row, 1, false, &race.timeline);
    assert_eq!(t.ledger, kept, "a d8 has no 9");
    t.type_roll(&row.rolls[1].key, "8");
    roll_on(t, &row, 1, false, &race.timeline);
    assert!(said(t).starts_with("Rolled 8 on Wandering, 0:00 to 0:39: Two Sand Wraiths"));
    roll(t, 1);
    t.press_done(&row.notice, &[], clock_now(&mut race.timeline));
    assert_eq!((said(t).as_str(), t.due()), ("Bell is done.", 0));

    // A line has its own value and its own notice.
    press(t, "seals", Some("Old Guard"), "Take seal");
    assert_eq!(value(t, "seals", Some("Party")), 0);
    assert_eq!(t.due_rows[0].short, "First seal for Old Guard");
    assert!(
        t.due_rows[0]
            .words
            .starts_with("Seals (Old Guard) reached 1. First seal.")
    );
    press(t, "seals", Some("Old Guard"), "Lose seal");
    let words = "Seals for Old Guard changed to 0. First seal for Old Guard is no longer due.";
    assert_eq!((said(t).as_str(), t.due()), (words, 0));

    // One press that changes two trackers is one act.
    let actions = &t.quick_actions;
    let effects = "Elapsed race time +10, Souls in the jar +1";

    for (label, effect, suffix) in [
        ("Enter room", "Elapsed race time +10", Some("+10")),
        ("Lose seal", "Seals (Party) −1", Some("−1")),
        ("Collect soul", effects, None),
    ] {
        let action = actions.iter().find(|a| a.reference.label == label).unwrap();
        assert_eq!(
            (action.effects.as_str(), action.suffix.as_deref()),
            (effect, suffix)
        );
    }
    press(t, "race_clock", None, "Collect soul");
    let words = "Elapsed race time changed to 30. Souls in the jar changed to 1.";
    assert_eq!(said(t), words);
    let both = t.ledger.clone();
    assert_eq!(undo_act(t, "Collect soul"), None);
    assert_eq!(value(t, "race_clock", None), 20);
    assert_eq!(value(t, "souls", None), 0);
    assert_eq!(redo_act(t), None);
    assert_eq!(t.ledger, both, "the whole press returns with the same ids");
    assert_eq!(undo_act(t, "Collect soul"), None);
    // An Undo would take back the old value of a line that changed again.
    type_value(t, "souls", None, "4");
    assert_eq!(t.history["souls"].last().unwrap().words, "Set to 4");
    press(t, "race_clock", None, "Collect soul");
    let why = undo_act(t, "Souls in the jar change");
    assert_eq!(why.as_deref(), Some("Undo or delete “Collect soul” first."));
    assert_eq!(value(t, "souls", None), 5);
    assert!(offer(t, "Review delete…"));
    let review = t.wants_review.take().unwrap();
    assert!(review.related.is_empty());
    t.delete(&review);
    assert_eq!(value(t, "souls", None), 1);
    assert_eq!(undo_act(t, "Undo delete Souls in the jar"), None);
    assert_eq!(value(t, "souls", None), 5);

    // The minimum stops a press or a typed value. The field keeps the number.
    let gift = t.quick_actions.iter();
    let mut gift = gift.filter(|action| action.reference.label == "Throw a gift");
    let gift = gift.next().unwrap().reference.clone();
    let (grid, tile) = ("table".into(), "quick".into());
    t.press_quick(&gift, &AskedIn::Tile { grid, tile });
    let words = "Nothing was recorded for Throw a gift. Crowd Favor cannot go below 0.";
    assert_eq!(said(t), words);
    type_value(t, "favor", None, "-2");
    assert_eq!(t.asking.as_ref().unwrap().typed, "-2");
    type_value(t, "favor", None, "3");
    assert!(t.asking.is_none() && value(t, "favor", None) == 3);
    let was = entry(t, "favor", 0).change().unwrap().amount;
    let set = Delta::Set {
        set: 3,
        was: Some(0),
    };
    assert_eq!(was, set);

    // A value below zero has a minus sign.
    type_value(t, "race_clock", None, "-2");
    assert_eq!(said(t), "Elapsed race time changed to −2.");
    let mut rows = t.history["race_clock"].iter();
    assert!(rows.any(|row| row.words == "Set to −2"));
    assert_eq!(undo_act(t, "Elapsed race time change"), None);

    // The event of an act goes to the act's session, once. The next session has no typed die.
    press(t, "race_clock", None, "Cistern or Sands");
    let typed = t.due_rows[0].rolls[0].key.clone();
    t.type_roll(&typed, "5");
    let (index, campaign) = (Some(race.index.clone()), Some(&race.campaign));
    let later = Some(Uuid::from_u128(2));
    poll(t, index, campaign, later, &race.timeline);
    assert_eq!(t.typed_roll(&typed), "");
    assert!(offer(t, "Add to Timeline"));
    let made = t.event_to_add().unwrap();
    assert_eq!(
        (made.session, made.title.as_str()),
        (Some(TONIGHT), "Cistern or Sands")
    );
    let newest = t.acts.newest_first().next().unwrap();
    assert!(
        newest
            .offers
            .iter()
            .all(|(label, _)| label == "Show notice")
    );
}

const DAY_MARKS: &str = "> day_marks:\n>   month_end:\n>     name: End of month\n>     every: 30\n>     from: 2\n>     say: Move the rival powers.\n>     changes:\n>     - {tracker: favor, add: 1}\n>   wagon:\n>     name: Supply wagon\n>     at: 3\n>     say: The supply wagon arrives.\n>     changes:\n>     - {tracker: seals, for: Party, add: 1}\n>     - {tracker: seals, for: Party, add: 2}\n";

fn with_day_marks(text: &str) -> String {
    text.replacen("> trackers:\n", &format!("{DAY_MARKS}> trackers:\n"), 1)
}

#[test]
fn day_marks_follow_the_campaigns_day_count() {
    // A sync ended the wagon after the place where Redo would grant its seals.
    let mut sync = race();
    sync.edit_note(with_day_marks);
    sync.add_event(Kind::Day, "");
    sync.add_event(Kind::Travel, "2 days");
    let t = &mut sync.trackers;
    let wagon = t
        .due_rows
        .iter()
        .find(|row| row.notice.key == "wagon")
        .unwrap()
        .clone();
    let ticks: Vec<_> = wagon.checks.into_iter().map(|(_, tick)| tick).collect();
    t.press_done(&wagon.notice, &ticks, clock_now(&mut sync.timeline));
    assert_eq!(value(t, "seals", Some("Party")), 3);
    assert_eq!(undo_act(t, "Supply wagon"), None);
    let dismissed = Entry::test_notice("c-sync", wagon.notice.id, NoticeAct::Dismissed);
    let outside = t.ledger.apply(&Op::Append(vec![dismissed])).unwrap();
    let changed = outside.render(&sync.file()).unwrap();
    sync.write_file(&changed);
    assert_eq!(
        redo_act(&mut sync.trackers).as_deref(),
        Some(LEDGER_CHANGED)
    );
    assert_eq!(sync.file(), changed);
    assert_eq!(value(&sync.trackers, "seals", Some("Party")), 0);
    assert_eq!(sync.trackers.state.finished_days["wagon"], "Dismissed");

    let mut race = race();
    race.edit_note(with_day_marks);
    let days = |t: &Trackers, key: &str| {
        let row = t.due_rows.iter().find(|row| row.notice.key == key);
        row.map_or(Vec::new(), |row| row.notice.days.clone())
    };
    assert_eq!(race.trackers.due(), 0, "the clock has not started");
    race.add_event(Kind::Day, "");
    let file = race.campaign.path.join(crate::timeline::FILE);
    let day_one = fs::read_to_string(&file).unwrap();
    race.add_event(Kind::Travel, "2 days");
    assert_eq!(days(&race.trackers, "wagon"), [3]);
    // A sync puts Day 1 back while Day 3 is on screen: Done reads the day again.
    let (day_three, wagon) = (fs::read(&file).unwrap(), race.trackers.due_rows[0].clone());
    fs::write(&file, day_one).unwrap();
    let now = clock_now(&mut race.timeline);
    race.trackers.press_done(&wagon.notice, &[], now);
    let words = "Nothing was recorded for Supply wagon, Day 3. The campaign day changed.";
    assert!(said(&race.trackers).starts_with(words));
    assert_eq!((race.trackers.due(), race.file().as_str()), (0, ""));
    fs::write(&file, day_three).unwrap();
    race.trackers.follow_clock(clock_now(&mut race.timeline));
    let travel = race.add_event(Kind::Travel, "60 days");
    assert_eq!(race.file(), "", "a day notice writes nothing");
    let t = &mut race.trackers;
    assert_eq!(days(t, "month_end"), [32, 62]);

    // Done ends the oldest day and applies the ticked changes only.
    let wagon = t.due_rows[0].clone();
    let ticks: Vec<_> = wagon.checks.iter().map(|(_, tick)| tick.clone()).collect();
    t.set_ticked(&ticks[0], false);
    t.press_done(&wagon.notice, &ticks, clock_now(&mut race.timeline));
    assert_eq!(value(t, "seals", Some("Party")), 2);
    let month = |t: &Trackers| {
        let mut rows = t.due_rows.iter();
        rows.find(|row| row.notice.key == "month_end")
            .unwrap()
            .clone()
    };
    let row = month(t);
    t.press_done(
        &row.notice,
        &[row.checks[0].1.clone()],
        clock_now(&mut race.timeline),
    );
    assert_eq!(
        (days(t, "month_end"), value(t, "favor", None)),
        (vec![62], 1)
    );

    // The clock goes back and forward again: a done day stays done.
    race.timeline.remove(&travel, &[]);
    race.timeline.save();
    race.trackers.follow_clock(clock(&race.timeline));
    assert_eq!(days(&race.trackers, "month_end"), [0; 0]);
    race.add_event(Kind::Travel, "90 days");
    assert_eq!(days(&race.trackers, "month_end"), [62, 92]);

    // Dismiss all, an unrelated act, then Undo of the first.
    let before = race.file();
    let old = month(&race.trackers);
    race.add_event(Kind::Travel, "30 days");
    let t = &mut race.trackers;
    t.end(
        &old.notice,
        Act::DismissAll { drawn: &old.notice },
        clock_now(&mut race.timeline),
    );
    assert!(said(t).starts_with("Nothing was recorded for End of month"));
    let all = month(t).notice;
    t.end(
        &all,
        Act::DismissAll { drawn: &all },
        clock_now(&mut race.timeline),
    );
    assert_eq!(said(t), "End of month is dismissed for 3 days.");
    press(t, "race_clock", None, "Enter room");
    assert_eq!(undo_act(t, "End of month"), None);
    assert_eq!(days(t, "month_end"), [62, 92, 122]);
    assert_eq!(value(t, "race_clock", None), 10, "the other act stays");
    assert_eq!(undo_act(t, "Enter room"), None);
    assert_eq!(race.file(), before);

    // The Timeline's file changed under an edit: both versions stay, and no day is known.
    let first = race.timeline.events()[0].id.clone();
    race.timeline.event_mut(&first).unwrap().title = "Dawn".into();
    race.timeline.touch();
    let outside = fs::read_to_string(&file).unwrap() + "\nWritten in Obsidian.\n";
    fs::write(&file, &outside).unwrap();
    race.timeline.save();
    race.trackers.follow_clock(clock(&race.timeline));
    let t = &mut race.trackers;
    let why = t.state.clock_not_read.clone().unwrap_or_default();
    assert!(
        why.starts_with(crate::timeline::CHANGED_UNDER_DRAFT),
        "{why}"
    );
    assert_eq!(days(t, "month_end"), [0; 0]);
    t.end(
        &old.notice,
        Act::Dismiss { drawn: &old.notice },
        clock_now(&mut race.timeline),
    );
    assert!(said(t).ends_with("so the campaign day is not known."));
    assert_eq!(race.file(), before);
    assert_eq!(fs::read_to_string(&file).unwrap(), outside);
    assert_eq!(race.timeline.events()[0].title, "Dawn");

    let far = replay(
        &race.trackers.rules,
        &Ledger::default(),
        &Today::Day(900_032),
    );
    assert!(far.too_many_days.contains("month_end"));
}

/// The notes' rules, by the words that say what is wrong with each.
#[test]
fn a_definition_must_fit_its_trackers() {
    let def = |yaml: &str| serde_yaml_ng::from_str::<Definition>(yaml).unwrap();
    let tracker = |key: &str, yaml: &str| Tracker {
        key: key.into(),
        note: Uuid::nil(),
        def: Ok(def(yaml)),
    };
    let rules = Rules {
        trackers: vec![
            tracker("teams", "name: Teams\nper: [Party]"),
            tracker("rivals", "name: Rivals\nper: [Old Guard]"),
        ],
        ..Rules::default()
    };
    for (yaml, error) in [
        (
            "name: Teams\nper: [Party]\nquick: [{label: Score, changes: [{tracker: rivals, add: 1}]}]",
            "Score: rivals has no line for Party.",
        ),
        (
            "name: Purses\nper: [Ann, Ann]",
            "Two lines are named “Ann”. Give each line its own name.",
        ),
        (
            "name: Purses\nquick: [{label: Tip, add: 2}, {label: Tip, add: 1}]",
            "Two actions are named “Tip”. Give each action its own name.",
        ),
        (
            "name: Purses\nquick: [{label: Tip, changes: []}]",
            "Tip needs at least one change.",
        ),
        (
            "name: Purses\nmarks: [{at: 3, say: x, tables: [gifts, gifts]}]",
            "The mark at 3 repeats table “gifts”. Keep one entry.",
        ),
    ] {
        assert_eq!(validate_definition(&def(yaml), &rules), Err(error.into()));
    }
    let both = "name: Purses\nquick: [{label: Tip, add: 2, set: 3}]";
    assert!(serde_yaml_ng::from_str::<Definition>(both).is_err());
    assert!(def("name: Gold\nquick: [{label: Spend, changes: [{add: -ask}]}]").quick[0].asks());

    let mark = |yaml: &str| serde_yaml_ng::from_str::<DayMark>(yaml).unwrap();
    for (yaml, error) in [
        (
            "{every: 7, say: x, changes: [{tracker: rivals, for: Old Guard, add: 1}]}",
            "",
        ),
        ("{at: 3, every: 7, say: x}", "A day mark has at or every."),
        ("{say: x}", "A day mark has at or every."),
        ("{at: 3, from: 2, say: x}", "from works only with every."),
        ("{every: 0, say: x}", "A day mark’s day is 1 or more."),
        (
            "{at: 3, say: x, tables: [gifts, gifts, {table: loot, for: [Ann]}]}",
            "This day mark repeats table “gifts”. Keep one entry.",
        ),
        (
            "{at: 3, say: x, changes: [{add: 1}]}",
            "A day mark’s change names its tracker.",
        ),
        (
            "{at: 3, say: x, changes: [{tracker: rivals, add: 1}]}",
            "rivals has per, so a change to it needs a name.",
        ),
        (
            "{at: 3, say: x, changes: [{tracker: rivals, for: Party, add: 1}]}",
            "rivals has no line for Party.",
        ),
    ] {
        let found = validate_day_mark(&mark(yaml), &rules).err();
        assert_eq!(found.unwrap_or_default(), error, "{yaml}");
    }
    let month = mark("{every: 30, from: 2, say: x}");
    assert!(month.days_until(91).eq([32, 62]) && month.next_day(32) == Some(62));
    assert!(mark("{every: 30, say: x}").days_until(31).eq([31]));

    // A table key has one turn order per mark, whether written alone or with names.
    let mut tables = race();
    tables.edit_note(|note| {
        with_day_marks(note).replace(
            ">     at: 3\n",
            ">     at: 3\n>     tables: [gifts, {table: gifts, for: [Ann]}]\n",
        )
    });
    assert!(
        tables.trackers.due_incomplete(),
        "a day notice can be missing"
    );
    tables.edit_note(|note| {
        note.replacen(
            ">         - Keyring",
            ">       - table: rival_track\n>         for:\n>         - Keyring",
            1,
        )
    });
    let t = &mut tables.trackers;
    assert!(
        t.rules.def("race_clock").is_none(),
        "two groups share a table key"
    );
    assert!(
        t.rules.day_mark("wagon").is_none(),
        "the same key in two forms"
    );
    assert!(t.due_incomplete(), "a bad table can hide a notice");
    assert_eq!(t.problems.len(), 2, "one warning for each rule");
    for (mark, key) in [("20", "rival_track"), ("Supply wagon", "gifts")] {
        assert!(
            t.problems.iter().any(|(note, why)| {
                *note == Some(t.rules.trackers[0].note)
                    && why.contains(mark)
                    && why.contains(key)
                    && why.contains("one list")
            }),
            "{:?}",
            t.problems
        );
    }
    press(t, "favor", None, "Crowd loves it");
    assert_eq!(value(t, "favor", None), 1, "the other tracker still works");

    // An amount out of range is refused, and an entry with no line leaves the count open.
    let mut race = race();
    let t = &mut race.trackers;
    let (key, instance, value) = ("favor", None, 3_000_000_000);
    let act = Act::Set {
        key,
        instance,
        value,
    };
    let built = act.build(&t.rules, &t.ledger, &Today::default(), None, Uuid::new_v4);
    assert_eq!(
        built,
        Err("Crowd Favor cannot use this amount. Check the house rule note.".to_owned())
    );
    race.write_file("---\ntrackers_version: 1\nchanges:\n- {id: c-1, tracker: seals, add: 1}\n- {id: c-2, tracker: favor, add: -2}\n- {id: c-3, tracker: gone, add: 1}\n---\n");
    race.trackers.read_disk();
    let t = &race.trackers;
    assert!(t.due_incomplete(), "a skipped change can hide a notice");
    for words in [
        "Seals now needs a name. Splat did not count 1 entry in Trackers.md.",
        "Crowd Favor is −2, below its min of 0.",
        "Splat did not count 1 entry in Trackers.md: no house rule note in play has gone.",
    ] {
        assert!(
            t.problems.iter().any(|(_, problem)| problem == words),
            "{words}"
        );
    }
}

#[test]
fn each_write_path_of_the_ledger_holds() {
    let mut comments = race();
    press(&mut comments.trackers, "race_clock", None, "Enter room");
    let saved = comments.file();
    let comment = |text: &str| text.replace("changes:", "# Check this with the players\nchanges:");
    let commented = comment(&saved);
    assert_ne!(commented, saved);
    comments.write_file(&commented);
    assert_eq!(undo_act(&mut comments.trackers, "Enter room"), None);
    let undone = comments.file();
    assert!(
        undone.contains("# Check this with the players\nchanges: []"),
        "{undone}"
    );
    assert_eq!(redo_act(&mut comments.trackers), None);
    assert_eq!(comments.file(), commented, "the exact file of before");
    // A comment beside a value of the entry would go with it.
    let beside = commented.replace("tracker: race_clock", "tracker: race_clock # mine");
    comments.write_file(&beside);
    let why = undo_act(&mut comments.trackers, "Enter room").unwrap();
    assert!(why.contains("“# mine”"), "{why}");
    assert_eq!(comments.file(), beside);
    // The Undo of a press gives back the file as the DM laid it out.
    let mut mine = race();
    let layout = "---\ntrackers_version: 1\nchanges:   []\n\n---\nMy words.\n";
    mine.write_file(layout);
    mine.trackers.read_disk();
    press(&mut mine.trackers, "race_clock", None, "Enter room");
    assert_ne!(mine.file(), layout);
    assert_eq!(undo_act(&mut mine.trackers, "Enter room"), None);
    assert_eq!(mine.file(), layout);

    // An outside edit to a press can be corrected. An absent press has no retry.
    let mut sync = race();
    press(&mut sync.trackers, "race_clock", None, "Enter room");
    let first = sync.trackers.acts.next(false).unwrap().id;
    let before = sync.file();
    press(&mut sync.trackers, "race_clock", None, "Enter room");
    let second = sync.trackers.acts.next(false).unwrap().id;
    let edited = sync.file().replace("Enter room", "Walk");
    sync.write_file(&edited);
    assert_eq!(
        undo_act(&mut sync.trackers, "Enter room").as_deref(),
        Some(
            "Trackers.md changed. Undo would remove an edited entry. Check Elapsed race time history."
        )
    );
    assert_eq!(sync.trackers.acts.refused().unwrap().id, second);
    assert_eq!(sync.file(), edited);
    sync.write_file(&before);
    let why = undo_act(&mut sync.trackers, "Enter room").unwrap();
    assert!(why.contains("An entry is missing."), "{why}");
    assert_eq!(sync.file(), before);
    assert!(sync.trackers.acts.refused().is_none());
    assert_eq!(sync.trackers.acts.next(false).unwrap().id, first);
    // A moved ledger may come back, so the remaining step can be retried.
    fs::remove_file(sync.ledger_file()).unwrap();
    assert_eq!(
        acts::undo(&mut sync.trackers, |t| &mut t.acts, first).as_deref(),
        Some(LEDGER_CHANGED)
    );
    assert_eq!(sync.trackers.acts.refused().unwrap().id, first);
    assert!(!sync.ledger_file().exists());
    sync.write_file(&before);
    assert_eq!(acts::undo(&mut sync.trackers, |t| &mut t.acts, first), None);
    assert_eq!(value(&sync.trackers, "race_clock", None), 0);

    // A refused Undo keeps its button. Redo of the same press has no second try.
    let mut retry = race();
    let note = retry.campaign.path.join("Tournament.md");
    let rules = fs::read_to_string(&note).unwrap();
    let changed = rules.replace("goal: 120", "goal: 121");
    press(&mut retry.trackers, "favor", None, "Crowd loves it");
    let one = retry.file();
    fs::write(&note, &changed).unwrap();
    let undo = "The house rule note changed. Check it. Use the Undo button to try again.";
    assert_eq!(
        undo_act(&mut retry.trackers, "Crowd loves it").as_deref(),
        Some(undo)
    );
    assert_eq!(retry.file(), one);
    assert_eq!(undo_act(&mut retry.trackers, "Crowd loves it"), None);
    let empty = retry.file();
    assert_ne!(empty, one);
    fs::write(&note, &rules).unwrap();
    assert_eq!(
        redo_act(&mut retry.trackers).as_deref(),
        Some(
            "The house rule note changed. Check it. This Redo is no longer available. Use the action again if it still applies."
        )
    );
    assert!(retry.trackers.acts.next(true).is_none());
    assert_eq!(retry.file(), empty);

    // A deletion goes back with Undo. After a refused Redo, the entry still has its menu.
    press(&mut retry.trackers, "favor", None, "Crowd loves it");
    let favor = entry(&retry.trackers, "favor", 0);
    let one = retry.file();
    delete(&mut retry.trackers, &favor);
    let empty = retry.file();
    fs::write(&note, &changed).unwrap();
    assert_eq!(
        undo_delete(&mut retry.trackers, "Crowd loves it").as_deref(),
        Some(undo)
    );
    assert_eq!(retry.file(), empty);
    assert_eq!(undo_delete(&mut retry.trackers, "Crowd loves it"), None);
    assert_eq!(retry.file(), one);
    let redo = retry.trackers.deleted.next(true).unwrap().id;
    fs::write(&note, &rules).unwrap();
    assert_eq!(
        acts::undo(&mut retry.trackers, |t| &mut t.deleted, redo).as_deref(),
        Some(
            "The house rule note changed. Check it. If the entry is still in the history, open its menu to try again."
        )
    );
    assert!(retry.trackers.deleted.next(true).is_none());
    assert_eq!(retry.file(), one);
    assert_eq!(
        delete(&mut retry.trackers, &favor),
        "Deleted “Crowd loves it: Crowd Favor +1”."
    );
    assert_eq!(retry.file(), empty);

    let mut race = race();
    press(&mut race.trackers, "race_clock", None, "Enter room");
    assert_eq!(undo_act(&mut race.trackers, "Enter room"), None);
    fs::remove_file(race.ledger_file()).unwrap();
    assert_eq!(
        redo_act(&mut race.trackers).as_deref(),
        Some(LEDGER_CHANGED)
    );
    assert!(
        !race.ledger_file().exists(),
        "Redo did not recreate a moved file"
    );
    // Press: the act is applied to the file as it is now, with another program's entry.
    let outside = "---\ntrackers_version: 1\nchanges:\n- id: c-0b51de00\n  tracker: favor\n  add: 2\n  why: Typed in Obsidian\n---\n";
    race.write_file(outside);
    let t = &mut race.trackers;
    press(t, "favor", None, "Throw a gift");
    assert_eq!(t.ledger.changes[0].id, "c-0b51de00");
    assert_eq!(value(t, "favor", None), 1);

    // Undo leaves an unrelated act.
    press(t, "favor", None, "Crowd loves it");
    press(t, "race_clock", None, "Enter room");
    let both = race.file();
    assert_eq!(undo_act(&mut race.trackers, "Crowd loves it"), None);
    assert_eq!(value(&race.trackers, "favor", None), 1);
    assert_eq!(value(&race.trackers, "race_clock", None), 10);
    assert_eq!(redo_act(&mut race.trackers), None);
    assert_eq!(race.file(), both, "A goes back before unrelated B");
    assert_eq!(undo_act(&mut race.trackers, "Crowd loves it"), None);

    // Delete, and Undo of an entry that changed on disk: the file's words stay.
    let text = race.file();
    let older = entry(&race.trackers, "favor", 0);
    let edited = text.replace("why: Typed in Obsidian", "why: Typed again");
    race.write_file(&edited);
    let said_deleted = delete(&mut race.trackers, &older);
    assert!(said_deleted.contains(" was not deleted. Trackers.md changed."));
    assert_eq!(race.file(), edited);
    race.write_file(&text);
    let t = &mut race.trackers;
    t.read_disk();
    let words = "Deleted “Typed in Obsidian: Crowd Favor +2”.";
    assert_eq!(delete(t, &older), words);
    press(t, "race_clock", None, "Enter room");
    assert_eq!(undo_delete(t, "Typed in Obsidian"), None);
    assert_eq!(t.ledger.changes[0], older, "back in its place");
    assert_eq!(value(t, "race_clock", None), 20, "the other act stays");
    press(t, "favor", None, "Crowd loves it");
    let renamed = race.file().replace("Crowd loves it", "Revised");
    race.write_file(&renamed);
    let why = undo_act(&mut race.trackers, "Crowd loves it");
    assert_eq!(
        why.as_deref(),
        Some("Trackers.md changed. Undo would remove an edited entry. Check Crowd Favor history.")
    );
    assert_eq!(race.file(), renamed);

    // A house rule note that changed on disk stops each act; the number typed stays.
    let note = race.campaign.path.join("Tournament.md");
    let rules = fs::read_to_string(&note).unwrap();
    fs::write(&note, rules.replace("goal: 120", "goal: 121")).unwrap();
    type_value(&mut race.trackers, "favor", None, "7");
    let field = race.trackers.asking(&HERE).unwrap();
    assert_eq!(
        field.warning(),
        Some(
            "Nothing was recorded for Crowd Favor. The house rule note changed. Check it. If the field still shows your number, press Enter to try again."
        )
    );
    assert_eq!(field.typed, "7");
    assert_eq!(race.file(), renamed);
    fs::write(&note, &rules).unwrap();
    race.read_again();

    // Editing an amount retires just its advice. Cancelling cannot touch a newer refusal.
    let goal = rules.replace("goal: 120", "goal: 121");
    let t = &mut race.trackers;
    press(t, "race_clock", None, "Fight minute");
    t.set_typed(&HERE, "+03");
    fs::write(&note, &goal).unwrap();
    t.end_asking(&HERE, true);
    assert!(said(t).contains("press Enter to try again"));
    t.set_typed(&HERE, "2");
    assert_eq!(
        said(t),
        "Nothing was recorded for Fight minute. The house rule note changed. Check it."
    );
    let edited = said(t);
    race.edit_note(|words| words.replace("goal: 121", "goal: 122"));
    let t = &mut race.trackers;
    assert_eq!(said(t), edited);
    fs::write(&note, &rules).unwrap();
    t.end_asking(&HERE, true);
    assert!(said(t).contains("press Enter to try again"));
    fs::write(&note, &goal).unwrap();
    press(t, "favor", None, "Crowd loves it");
    let unrelated = "Nothing was recorded for Crowd loves it. The house rule note changed. Check it. Try again if the action is still available.";
    assert_eq!(said(t), unrelated);
    race.edit_note(|words| words.replace("goal: 121", "goal: 123"));
    let t = &mut race.trackers;
    assert_eq!(said(t), unrelated);
    assert_eq!(t.asking(&HERE).unwrap().typed, "2");
    t.end_asking(&HERE, false);
    assert_eq!(said(t), unrelated);
    assert_eq!(race.file(), renamed);
    fs::write(&note, rules).unwrap();
    race.read_again();

    // A failed save: the view shows the file, and the number and the Undo stay.
    use std::os::unix::fs::PermissionsExt;
    let folder = race.campaign.path.clone();
    let mode = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
    press(&mut race.trackers, "favor", None, "Crowd loves it");
    let saved = race.file();
    mode(0o555);
    // Root can write in any folder: then no save fails.
    if fs::write(folder.join(".probe"), "").is_err() {
        let t = &mut race.trackers;
        type_value(t, "favor", None, "9");
        let field = t.asking(&HERE).unwrap();
        let why = field.warning().unwrap();
        assert!(
            why.starts_with("Nothing was recorded for Crowd Favor. Trackers.md was not saved: "),
            "{why}"
        );
        assert_eq!(field.typed, "9");
        let why = undo_act(t, "Crowd loves it").unwrap();
        assert!(why.starts_with("Trackers.md was not saved: "));
        assert!(delete(t, &older).contains(" was not deleted. "));
        assert_eq!(race.file(), saved);
    }
    mode(0o755);
    assert_eq!(undo_act(&mut race.trackers, "Crowd loves it"), None);

    // A manifest or a ledger that cannot be read: no old value, and nothing written over it.
    let manifest = folder.join("Campaign.md");
    let words = fs::read_to_string(&manifest).unwrap();
    let before = race.file();
    // The tracker was on screen before sync damaged the rule list.
    let wrong = wrong_rule_list(&words);
    fs::write(&manifest, &wrong).unwrap();
    press(&mut race.trackers, "favor", None, "Crowd loves it");
    assert_eq!(
        said(&race.trackers),
        "Nothing was recorded for Crowd loves it. Campaign.md: “splat_in_play” must be a list of house rules. Give each rule a valid “id”."
    );
    let why = race.trackers.fault().unwrap_or_default();
    assert!(
        why.contains("Campaign.md") && why.contains("splat_in_play"),
        "{why}"
    );
    assert_eq!(race.file(), before);
    assert_eq!(fs::read_to_string(&manifest).unwrap(), wrong);
    fs::write(&manifest, &words).unwrap();
    race.read_again();
    assert!(race.trackers.fault().is_none());
    fs::write(&manifest, "---\nbroken: [\n---\n").unwrap();
    press(&mut race.trackers, "favor", None, "Crowd loves it");
    let t = &race.trackers;
    assert_eq!(
        said(t),
        "Nothing was recorded for Crowd loves it. Campaign.md cannot be read: Splat cannot read the properties: did not find expected node content at line 2 column 1, while parsing a flow node."
    );
    assert!(t.fault().is_some() && value(t, "favor", None) == 0);
    assert_eq!(race.file(), before);
    fs::write(&manifest, words).unwrap();
    race.read_again();
    // A legacy editor saved the body in Windows-1252. The properties are valid.
    let legacy = b"---\ntrackers_version: 1\nchanges: []\n---\nRen\xe9e\n";
    fs::write(race.ledger_file(), legacy).unwrap();
    press(&mut race.trackers, "favor", None, "Crowd loves it");
    assert_eq!(
        fs::read(race.ledger_file()).unwrap(),
        legacy,
        "keep every byte"
    );
    for why in [said(&race.trackers), race.trackers.fault().unwrap()] {
        assert!(
            why.contains("Trackers.md") && why.contains("save it as UTF-8"),
            "{why}"
        );
    }
    assert!(race.trackers.quick_actions.is_empty());
    let day = race.add_event(Kind::Day, "");
    let timeline = fs::read_to_string(folder.join("Timeline.md")).unwrap();
    assert!(timeline.contains(&day), "other notes still save");
    let repaired = "---\ntrackers_version: 1\nchanges: []\n---\nRenée\n";
    race.write_file(repaired);
    race.trackers.read_disk();
    assert!(race.trackers.fault().is_none());
    assert_eq!(race.file(), repaired, "repair does not retry the action");
    press(&mut race.trackers, "favor", None, "Crowd loves it");
    assert_eq!(value(&race.trackers, "favor", None), 1);
    assert!(race.file().ends_with("Renée\n"));
    assert_eq!(undo_act(&mut race.trackers, "Crowd loves it"), None);
    assert_eq!(race.file(), repaired);

    let broken = "---\nchanges: [\n---\n";
    race.write_file(broken);
    press(&mut race.trackers, "favor", None, "Crowd loves it");
    assert!(race.trackers.unreadable.is_some() && race.trackers.due() == 0);
    assert_eq!(race.file(), broken);
}

#[test]
fn a_typed_number_and_the_files_new_words_both_stay() {
    let mut race = race();
    press(&mut race.trackers, "race_clock", None, "Fight minute");
    race.trackers.set_typed(&HERE, "38");
    let outside = "---\ntrackers_version: 1\nchanges:\n- {id: c-0b51de00, tracker: race_clock, add: 2, why: Typed in Obsidian}\n---\n";
    race.write_file(outside);
    race.trackers.read_disk();
    let t = &mut race.trackers;
    assert_eq!(t.asking.as_ref().unwrap().typed, "38");
    assert_eq!(value(t, "race_clock", None), 2);
    t.end_asking(&HERE, true);
    let words = "Elapsed race time changed to 40. Bell at 20 and Bell at 40 are due.";
    assert_eq!(said(t), words);
    assert!(race.file().contains("Typed in Obsidian"));

    // A typed value is recorded as a set over the value that the file has now.
    let line = TrackerLine {
        tracker: "favor".into(),
        line: None,
    };
    race.trackers.ask_value(line.clone(), 0, &HERE);
    race.trackers.set_typed(&HERE, "4");
    let text = race.file().replace(
        "changes:\n",
        "changes:\n- {id: c-0b51de01, tracker: favor, add: 9}\n",
    );
    race.write_file(&text);
    race.trackers.end_asking(&HERE, true);
    let t = &mut race.trackers;
    assert_eq!(value(t, "favor", None), 4);
    assert_eq!(undo_act(t, "Crowd Favor"), None);
    assert_eq!(value(t, "favor", None), 9);

    // A field that the DM did not edit shows the value that Undo gives back.
    let t = &mut race.trackers;
    press(t, "favor", None, "Crowd loves it");
    t.ask_value(line.clone(), 10, &HERE);
    assert_eq!(undo_act(t, "Crowd loves it"), None);
    assert_eq!(t.asking.as_ref().unwrap().typed, "9");
    t.end_asking(&HERE, false);

    // A different spelling of the original number must not overwrite a later value from disk.
    let nine = race.file();
    let seven = nine.replace("add: 9", "add: 7");
    for spelling in ["+7", "07"] {
        for saved in [&seven, &nine] {
            race.write_file(&seven);
            race.trackers.read_disk();
            assert_eq!(value(&race.trackers, "favor", None), 7);
            race.trackers.ask_value(line.clone(), 7, &HERE);
            race.trackers.set_typed(&HERE, spelling);
            race.write_file(saved);
            race.trackers.read_disk();
            race.trackers.blur_asking(&HERE);
            assert!(race.trackers.asking.is_none());
            assert_eq!(&race.file(), saved, "{spelling}");
        }
    }
    // Focus can bring in a damaged rule list before the field tries to save.
    let manifest = race.campaign.path.join("Campaign.md");
    let saved = fs::read_to_string(&manifest).unwrap();
    let wrong = wrong_rule_list(&saved);
    for (typed, retry) in [
        ("+11", "enter the value again"),
        ("7x", "type a whole number"),
    ] {
        race.trackers.ask_value(line.clone(), 9, &HERE);
        race.trackers.set_typed(&HERE, typed);
        fs::write(&manifest, &wrong).unwrap();
        race.read_again();
        assert!(race.trackers.asking.is_none());
        assert_eq!(
            said(&race.trackers),
            format!(
                "“{typed}” was not set for Crowd Favor. Campaign.md: “splat_in_play” must be a list of house rules. Give each rule a valid “id”. When the tracker returns, {retry}."
            )
        );
        assert_eq!(fs::read_to_string(&manifest).unwrap(), wrong);
        fs::write(&manifest, &saved).unwrap();
        race.read_again();
        assert_eq!(race.file(), nine);
    }
    // If the tracker goes away, name the old field while the rule still has its name.
    race.trackers.ask_value(line, 9, &HERE);
    race.trackers.set_typed(&HERE, "11");
    race.edit_note(|note| note.replace("favor:", "cheers:"));
    assert!(race.trackers.asking.is_none());
    assert_eq!(
        said(&race.trackers),
        "“11” was not set for Crowd Favor. The house rule note changed. Check it. When the tracker returns, enter the value again."
    );
    assert_eq!(race.file(), nine);
}

#[test]
fn a_deletion_takes_the_notices_it_raised_and_its_undo_only_its_own() {
    let mut race = race();
    let t = &mut race.trackers;
    press(t, "race_clock", None, "Enter room");
    press(t, "race_clock", None, "Enter room");
    let bell = t.due_rows[0].clone();
    roll_on(t, &bell, 1, true, &race.timeline);
    // The Undo of the crossing would leave the roll with no notice.
    let why = undo_act(t, "Enter room");
    let words = "Undo or delete “Wandering, 0:00 to 0:39 roll” first.";
    assert_eq!(why.as_deref(), Some(words));
    t.press_done(&bell.notice, &[], clock_now(&mut race.timeline));
    let first = entry(t, "race_clock", 0);
    assert!(delete(t, &first).ends_with(words));
    let kept = t.ledger.clone();
    let second = entry(t, "race_clock", 1);
    let place = history::Place::History(t.rules.trackers[0].note);
    let shown = t.deletion(place, &second);
    assert_eq!(shown.label, "Delete 3 tracker changes");
    assert!(shown.detail.ends_with("and 2 related entries") && shown.related.len() == 2);
    delete(t, &second);
    assert_eq!((value(t, "race_clock", None), t.due()), (10, 0));

    // A second deletion has its own Undo: the Undo of A leaves B out, and the other way.
    press(t, "favor", None, "Crowd loves it");
    let favor = entry(t, "favor", 0);
    delete(t, &favor);
    assert!(t.acts.of("favor/").is_none(), "its result ends with it");
    assert_eq!(undo_delete(t, "Enter room"), None);
    assert_eq!(t.ledger, kept, "A is back whole, and B stays out");
    let redo = t.deleted.next(true).unwrap().id;
    assert_eq!(acts::undo(t, |t| &mut t.deleted, redo), None);
    assert_eq!(
        t.ledger.changes,
        std::slice::from_ref(&first),
        "Redo deletes the same three entries"
    );
    assert_eq!(undo_delete(t, "Crowd loves it"), None);
    assert_eq!(t.ledger.changes, [first, favor]);

    // A notice with a roll on it stays when an older change below it goes.
    let raised = NoticeRef::Value {
        change: "c-0000000a".into(),
        at: 20,
    };
    let roll = NoticeAct::Roll(ledger::TableRoll {
        table: "wander_early".into(),
        name: None,
        value: 3,
        row: "Nothing comes.".into(),
    });
    let room = |id: &str, add| Entry::test_change(id, "race_clock", None, Delta::Add { add }, None);
    let entries = vec![
        room("c-0000000a", 20),
        room("c-0000000b", 10),
        room("c-0000000c", -10),
        Entry::test_notice("c-0000000d", raised, roll),
    ];
    fs::remove_file(race.ledger_file()).unwrap();
    ledger::commit(&race.ledger_file(), None, |_| Ok(Op::Append(entries))).unwrap();
    let t = &mut race.trackers;
    t.read_disk();
    let b = entry(t, "race_clock", 1);
    delete(t, &b);
    assert_eq!(value(t, "race_clock", None), 10);
    assert_eq!((t.due(), t.state.due[0].rolls.len()), (1, 1));
    // A ledger that cannot be opened counts nothing.
    fs::remove_file(race.ledger_file()).unwrap();
    fs::create_dir(race.ledger_file()).unwrap();
    race.trackers.read_disk();
    assert!(race.trackers.unreadable.is_some() && race.trackers.due() == 0);
}

#[test]
fn an_unticked_change_stays_with_its_notice_through_a_restart() {
    const ONE: &str = ">     - {tracker: seals, for: Party, add: 1}\n";
    const TWO: &str = ">     - {tracker: seals, for: Party, add: 2}\n";
    let mut race = race();
    race.edit_note(with_day_marks);
    race.add_event(Kind::Day, "");
    race.add_event(Kind::Travel, "2 days");
    let checks = |t: &Trackers| t.due_rows[0].checks.clone();
    let [one, two] = checks(&race.trackers).try_into().unwrap();
    race.trackers.set_ticked(&one.1, false);
    let mut drafts = splat_content::recovery::Drafts::new(Some(race.campaign.id));
    race.trackers.recover(&mut drafts);
    let restart = |race: &mut Race, drafts: &mut splat_content::recovery::Drafts| {
        race.trackers = Trackers::with_ids(crate::hermetic::new_uuid);
        race.poll();
        drafts.restart();
        race.trackers.recover(drafts);
    };
    restart(&mut race, &mut drafts);
    assert!(!race.trackers.ticked(&one.1) && race.trackers.ticked(&two.1));
    assert_eq!(race.file(), "", "recovery did not act on the notice");
    // The earlier draft held the occurrence, without the number of copies.
    let mut drafts = splat_content::recovery::Drafts::new(Some(race.campaign.id));
    let editor = splat_content::recovery::Editor::default();
    let key = splat_content::recovery::Kind::TRACKER_CHOICES;
    let old_key = ("seals", Some("Party"), "Some(Number(1)) None", 0);
    drafts
        .claim::<()>(&editor, key)
        .0
        .update(&mut drafts, [(&one.1.0, old_key)]);
    restart(&mut race, &mut drafts);
    assert!(!race.trackers.ticked(&one.1) && race.trackers.ticked(&two.1));
    let asks = |t: &Trackers| t.due_rows[0].words.contains("Choose the changes again.");
    let chosen = |t: &Trackers| {
        let checks = t.due_rows[0].checks.iter();
        checks.map(|(_, tick)| t.ticked(tick)).collect::<Vec<_>>()
    };
    // The unticked change leaves the note: the other keeps its own tick.
    race.edit_note(|text| text.replace(ONE, ""));
    assert_eq!(checks(&race.trackers), std::slice::from_ref(&two));
    assert!(race.trackers.ticked(&two.1));
    let only_two = |t: &mut Trackers, drafts: &mut splat_content::recovery::Drafts| {
        assert_eq!(chosen(t), [true]);
        assert!(!asks(t));
        assert_eq!(t.first_unticked(), None);
        t.recover(drafts);
        assert!(drafts.is_empty(), "a removed change left a draft");
    };
    only_two(&mut race.trackers, &mut drafts);
    // A save between Cut and Paste must not turn the refused change back on.
    race.edit_note(|text| text.replace(TWO, &format!("{TWO}{ONE}")));
    assert_eq!(checks(&race.trackers), [two.clone(), one.clone()]);
    assert_eq!(
        chosen(&race.trackers),
        [true, false],
        "pasting re-ticked +1"
    );
    assert!(!asks(&race.trackers));
    assert_eq!(race.trackers.first_unticked(), Some(one.1.0.clone()));
    race.trackers.recover(&mut drafts);
    assert!(!drafts.is_empty());
    restart(&mut race, &mut drafts);
    assert_eq!(chosen(&race.trackers), [true, false]);
    race.edit_note(|text| text.replace(ONE, ""));
    let wagon = race.trackers.due_rows[0].notice.clone();
    race.trackers.end(
        &wagon,
        Act::Dismiss { drawn: &wagon },
        clock_now(&mut race.timeline),
    );
    race.trackers.recover(&mut drafts);
    assert!(drafts.is_empty(), "Dismiss ends the notice's draft");

    // The notice opens again: with its choices, or after a restart with a question for them.
    race.trackers.set_ticked(&two.1, false);
    assert_eq!(undo_act(&mut race.trackers, "Supply wagon"), None);
    assert!(!race.trackers.ticked(&two.1) && !asks(&race.trackers));
    let now = clock_now(&mut race.timeline);
    race.trackers
        .end(&wagon, Act::Dismiss { drawn: &wagon }, now);
    race.trackers = Trackers::with_ids(crate::hermetic::new_uuid);
    race.poll();
    let t = &mut race.trackers;
    let dismissal = entry(t, "wagon", 0);
    delete(t, &dismissal);
    assert!(!t.ticked(&two.1) && asks(t));
    t.set_ticked(&two.1, true);
    race.read_again();
    assert!(race.trackers.ticked(&two.1) && !asks(&race.trackers));

    // Adding a different change keeps the first +1 off, live and on reopening.
    race.edit_note(|text| text.replace(TWO, &ONE.repeat(2)));
    let [first, second] = checks(&race.trackers).try_into().unwrap();
    race.trackers.set_ticked(&first.1, false);
    race.trackers.recover(&mut drafts);
    race.edit_note(|text| text.replace(&ONE.repeat(2), &format!("{ONE}{ONE}{TWO}")));
    let added = |t: &Trackers| {
        assert_eq!(chosen(t), [false, true, true], "adding +2 re-ticked a +1");
        assert!(!asks(t));
        assert_eq!(checks(t), [first.clone(), second.clone(), two.clone()]);
    };
    added(&race.trackers);
    restart(&mut race, &mut drafts);
    added(&race.trackers);
    // Even with both copies missing, clearing the last visible refusal
    // must leave their separate choices available for Paste.
    race.edit_note(|text| text.replace(ONE, ""));
    race.trackers.set_ticked(&two.1, false);
    race.trackers.set_ticked(&two.1, true);
    only_two(&mut race.trackers, &mut drafts);
    race.edit_note(|text| text.replace(TWO, &format!("{ONE}{ONE}{TWO}")));
    added(&race.trackers);
    race.trackers.set_ticked(&two.1, false);
    race.trackers.recover(&mut drafts);
    restart(&mut race, &mut drafts);
    assert_eq!(chosen(&race.trackers), [false, true, false]);

    // Delete the unticked copy. Splat cannot tell which one left. The survivor
    // is a new decision, and the separate +2 stays off by the DM's choice.
    race.edit_note(|text| text.replacen(ONE, "", 1));
    let pending = |t: &Trackers| {
        assert_eq!(chosen(t), [false, false]);
        assert!(asks(t), "a changed number of copies needs a fresh choice");
        let words = t.due_rows[0].under_heading.as_ref().unwrap();
        assert_eq!(words.matches("Choose the changes again.").count(), 1);
    };
    let remaining = |t: &mut Trackers| {
        pending(t);
        t.set_ticked(&two.1, true);
        assert!(asks(t), "changing +2 cannot answer for +1");
        t.set_ticked(&two.1, false);
        t.set_ticked(&one.1, true);
        assert!(!asks(t));
        assert_eq!(
            chosen(t),
            [true, false],
            "only the newly selected +1 should apply"
        );
        t.set_ticked(&two.1, true);
        assert_eq!(
            t.first_unticked(),
            None,
            "a deleted choice kept a draft link"
        );
        t.set_ticked(&two.1, false);
    };
    remaining(&mut race.trackers);
    // The same edit while Splat is closed, with the original choices on disk.
    restart(&mut race, &mut drafts);
    pending(&race.trackers);
    // Even a restart after the new draft was saved still calls for a choice.
    restart(&mut race, &mut drafts);
    race.read_again();
    let t = &mut race.trackers;
    remaining(t);
    let ticks: Vec<_> = checks(t).into_iter().map(|(_, tick)| tick).collect();
    t.press_done(&wagon, &ticks, clock_now(&mut race.timeline));
    assert_eq!(value(t, "seals", Some("Party")), 1);
    press(t, "favor", None, "Crowd loves it");
    assert_eq!(undo_act(t, "Supply wagon"), None);
    assert_eq!(value(t, "seals", Some("Party")), 0);
    assert_eq!(value(t, "favor", None), 1);
    assert_eq!(chosen(t), [true, false]);
    race.edit_note(|text| text.replace(ONE, &ONE.repeat(2)));
    assert_eq!(
        chosen(&race.trackers),
        [true, true, false],
        "no stale untick"
    );
    let [_, second, _] = checks(&race.trackers).try_into().unwrap();
    race.trackers.set_ticked(&second.1, false);
    race.trackers.recover(&mut drafts);
    race.edit_note(|text| text.replace(&format!("{ONE}{TWO}"), &format!("{TWO}{ONE}")));
    assert_eq!(chosen(&race.trackers), [true, false, false]);
    restart(&mut race, &mut drafts);
    assert_eq!(chosen(&race.trackers), [true, false, false]);
    assert!(!asks(&race.trackers));

    // Delete the ticked copy instead. Done must not add the refused +1.
    race.edit_note(|text| text.replacen(ONE, "", 1));
    pending(&race.trackers);
    restart(&mut race, &mut drafts);
    let t = &mut race.trackers;
    pending(t);
    let ticks: Vec<_> = checks(t).into_iter().map(|(_, tick)| tick).collect();
    t.press_done(&wagon, &ticks, clock_now(&mut race.timeline));
    assert!(t.due_rows.iter().all(|row| row.notice.id != wagon.id));
    assert_eq!(value(t, "seals", Some("Party")), 0);
    t.recover(&mut drafts);
    assert!(drafts.is_empty());
    assert_eq!(undo_act(t, "Supply wagon"), None);
    assert_eq!(chosen(t), [false, false]);
    assert_eq!(value(t, "favor", None), 1);

    // Adding another copy cannot revive an old occurrence, even after a read.
    race.edit_note(|text| text.replace(ONE, &ONE.repeat(2)));
    assert_eq!(chosen(&race.trackers), [false, false, false]);
    assert!(asks(&race.trackers));
    let [_, _, last] = checks(&race.trackers).try_into().unwrap();
    race.trackers.set_ticked(&last.1, true);
    assert_eq!(chosen(&race.trackers), [false, false, true]);
    assert!(!asks(&race.trackers));
    race.edit_note(|text| text.replacen(ONE, "", 1));
    pending(&race.trackers);
    race.edit_note(|text| text.replace(ONE, ""));
    assert_eq!(chosen(&race.trackers), [false]);
    assert!(!asks(&race.trackers));

    // An unanswered choice goes quiet while absent, then asks again.
    race.trackers.set_ticked(&two.1, true);
    only_two(&mut race.trackers, &mut drafts);
    race.edit_note(|text| text.replace(TWO, &format!("{ONE}{TWO}")));
    assert_eq!(chosen(&race.trackers), [false, true]);
    assert!(asks(&race.trackers));
    race.trackers.set_ticked(&one.1, true);
    race.trackers.set_ticked(&one.1, false);
    // A refusal cannot pick a copy when a different number returns.
    race.edit_note(|text| text.replace(ONE, ""));
    only_two(&mut race.trackers, &mut drafts);
    race.edit_note(|text| text.replace(TWO, &format!("{ONE}{ONE}{TWO}")));
    assert_eq!(chosen(&race.trackers), [false, false, true]);
    assert!(asks(&race.trackers));
    let t = &mut race.trackers;
    let ticks: Vec<_> = checks(t).into_iter().map(|(_, tick)| tick).collect();
    t.press_done(&wagon, &ticks, clock_now(&mut race.timeline));
    assert_eq!(value(t, "seals", Some("Party")), 2);
    assert_eq!(undo_act(t, "Supply wagon"), None);
    assert_eq!(chosen(t), [false, false, true]);
    assert!(asks(t));
}

fn put_in_play(campaign: &Campaign, ids: &[Uuid]) {
    let catalogue = Catalogue::load(&[], Some(campaign)).unwrap();
    let mut options = Options::load(campaign, &catalogue).unwrap();
    options.rules.in_play = Ok(ids.to_vec());
    let document = CampaignDocument::load(campaign).unwrap();
    options.save(campaign, &document.text).unwrap();
}

#[test]
fn a_broken_rule_keeps_the_unrelated_notices() {
    let mut race = race();
    let (first, other) = (race.trackers.rules.trackers[0].note, Uuid::new_v4());
    let path = race.campaign.path.join("Other.md");
    let text = house_rule_note_text(other, "Other");
    fs::write(&path, text.replace("renown:", "favor:")).unwrap();
    put_in_play(&race.campaign, &[first, other]);
    race.index = Arc::new(ContentIndex::load(&[], Some(&race.campaign)).unwrap());
    fs::write(&path, "---\nbroken: [\n---\n").unwrap();
    race.poll();
    let t = &mut race.trackers;
    press(t, "race_clock", None, "Cistern or Sands");
    assert_eq!(t.due(), 1, "the Bell is due");
    assert!(t.due_incomplete() && t.rules.def("favor").is_none());
    let named = |(_, words): &(Option<Uuid>, String)| words.starts_with("Other.md cannot be read");
    assert!(t.problems.iter().any(named), "{:?}", t.problems);

    // Two marks at one value: only the first gives the words and the change.
    let plain = "    - {at: 20, say: Elapsed race time reached 20.}";
    race.edit_note(|note| {
        note.replacen(
            ">       tables:\n",
            ">       changes: [{tracker: souls, add: 1}]\n>       tables:\n",
            1,
        )
        .replacen(
            ">     - at: 60\n",
            &format!("> {plain}\n>     - at: 60\n"),
            1,
        )
    });
    let row = &race.trackers.due_rows[0].words;
    assert!(row.contains("A Brown Bear enters the Pit"), "{row}");
    let t = &mut race.trackers;
    assert_eq!(t.due(), 1, "the first mark raises just one Bell");
    assert!(
        t.problems.iter().any(|(note, why)| {
            *note == Some(first)
                && why.contains("Tournament.md")
                && why.contains("Elapsed race time")
                && why.contains("20")
                && why.contains("first")
        }),
        "{:?}",
        t.problems
    );
    let bell = t.due_rows[0].clone();
    let ticks = [bell.checks[0].1.clone()];
    let mut done =
        |t: &mut Trackers| t.press_done(&bell.notice, &ticks, clock_now(&mut race.timeline));
    done(t);
    assert_eq!((t.due(), value(t, "souls", None)), (0, 1));
    let saved = t.ledger.clone();
    done(t);
    assert_eq!(
        t.ledger, saved,
        "a stale Done cannot apply the change again"
    );
    press(t, "members", Some("Old Guard"), "Lose member");
    assert_eq!(undo_act(t, "Bell done"), None);
    assert_eq!(value(t, "members", Some("Old Guard")), 2);
    assert_eq!((t.due(), value(t, "souls", None)), (1, 0));
    assert_eq!(t.due_rows[0].notice, bell.notice);

    // The file has a hyphen, and the screen a minus sign.
    let below = plain.replace("20", "-2");
    race.edit_note(|note| note.replacen(plain, &below, 1));
    let rules = &race.trackers.rules;
    let words = plain_reminder(rules, "race_clock", None, -2);
    assert_eq!(words.as_deref(), Some("Elapsed race time reached −2"));
    // Two marks with one name also show their values.
    let bells = "    - {at: -4, say: Bell. Ask.}\n>     - {at: -2, say: Bell. Ask.}";
    race.edit_note(|note| note.replacen(&below, bells, 1));
    let t = &mut race.trackers;
    type_value(t, "race_clock", None, "-5");
    type_value(t, "race_clock", None, "0");
    let words = said(t);
    assert!(
        words.contains("Bell at −4 and Bell at −2 are due."),
        "{words}"
    );
    let mut names = t.due_rows.iter().map(|row| &*row.short);
    assert!(names.any(|name| name == "Bell at −2 · Elapsed race time"));
    // The link follows the remaining Bell. Repairing the rule restores both names.
    let one = "    - {at: -2, say: Bell. Ask.}";
    race.edit_note(|note| note.replacen(bells, one, 1));
    let t = &mut race.trackers;
    assert_eq!(said(t), "Elapsed race time changed to 0. Bell is due.");
    assert!(offer(t, "Show notice"));
    assert_eq!(t.due(), 1);
    assert_eq!(
        t.wants_notice.take().as_ref(),
        Some(&t.due_rows[0].notice.id)
    );
    race.edit_note(|note| note.replacen(one, bells, 1));
    assert_eq!(said(&race.trackers), words);

    // No note in play: the ledger is not read, and nothing shows.
    put_in_play(&race.campaign, &[]);
    race.write_file("not a ledger");
    race.trackers = Trackers::with_ids(crate::hermetic::new_uuid);
    race.read_again();
    let t = &race.trackers;
    assert!(!t.in_play() && t.due() == 0 && t.unreadable.is_none());
}

#[test]
fn a_result_says_the_total_of_dice_with_a_modifier() {
    let mut race = race();
    for dice in ["2d6+3", "2d20kh1"] {
        race.edit_note(|note| {
            let at = note.find("label: Crowd loves it\n").unwrap();
            let add = at + note[at..].find("add: ").unwrap() + "add: ".len();
            let end = add + note[add..].find('\n').unwrap();
            format!("{}{dice}{}", &note[..add], &note[end..])
        });
        let t = &mut race.trackers;
        let before = value(t, "favor", None);
        press(t, "favor", None, "Crowd loves it");
        let total = value(t, "favor", None) - before;
        let words = said(t);
        assert!(
            words.contains(&format!("Rolled {total} on {dice}")),
            "{words}"
        );
    }
}
