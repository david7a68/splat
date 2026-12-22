//! The house rules' trackers: the notes in play, the ledger's replay, and the acts that write it.
#[path = "trackers/history.rs"]
pub mod history;
#[path = "trackers/view.rs"]
pub mod view;

use crate::design::memo::{Changed, Revised, Revision};
use crate::design::{Acts, parse_signed};
use ledger::{Action, Entry, Fault, Ledger, NoticeAct, NoticeRef, Op};
pub use splat_campaign::trackers::*;
use splat_campaign::{campaign::Campaign, timeline};
use splat_content::content::Entry as Note;
use splat_content::recovery::{Drafts, Editor, Kind};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
use uuid::Uuid;
use view::{Asked, AskedIn, Asking, DueRoll, DueRow, QuickAction, RollKey, Tick, TrackerLine};

const CHECK_DISK_EVERY: Duration = Duration::from_secs(1);

/// The part of the Timeline that says which day it is.
pub struct Clock<'a> {
    pub changes: u64,
    pub conflict: bool,
    pub unreadable: Option<&'a str>,
    pub events: &'a [timeline::Event],
}

pub fn today(book: &Clock<'_>) -> Today {
    let changed = book.conflict.then_some(timeline::CHANGED_UNDER_DRAFT);
    match book.unreadable.or(changed) {
        Some(why) => Today::NotRead(why.to_owned()),
        None => Today::Day(timeline::day_now(book.events).unwrap_or(0)),
    }
}

/// The house rule notes in play as the files hold them now.
pub fn rules_on_disk(campaign: &Campaign, manifest: &str, index: &dyn RuleSource) -> Rules {
    let read = |path: &str| {
        std::fs::read_to_string(campaign.path.join(path)).map_err(|error| {
            let gone = error.kind() == std::io::ErrorKind::NotFound;
            (gone, splat_content::file_fault::cause(&error))
        })
    };
    let in_play = read(manifest)
        .map_err(|(_, error)| error)
        .and_then(|text| Note::parse(manifest, &text))
        .and_then(|entry| {
            if entry.kind != "campaign" || entry.id != campaign.id {
                return Err("it is not this campaign’s manifest.".into());
            }
            read_in_play(entry.fields.get("splat_in_play"))
        });
    let ids = match in_play {
        Ok(ids) if ids.is_empty() => return Rules::default(),
        Ok(ids) => ids,
        Err(error) if error.starts_with("splat_in_play") => {
            return Rules {
                problems: vec![(None, error)],
                ..Rules::default()
            };
        }
        Err(error) => {
            let words = format!("{manifest} cannot be read: {error}");
            return Rules::cannot_read(RulesFile::Manifest, words);
        }
    };
    let mut broken = Vec::new();
    let notes = ids
        .into_iter()
        .map(|id| {
            let Some((entry, in_campaign)) = index.note(id) else {
                return Err((
                    id,
                    format!(
                        "A house rule note in play is not found: {id}. Switch it off in Campaign → Rules and runs."
                    ),
                ));
            };
            if !in_campaign {
                return Ok(entry.clone());
            }
            let path = &entry.path;
            let moved = format!(
                "{} is not where it was. Splat reads the notes again when its window gets focus.",
                entry.name
            );
            let parsed = match read(path) {
                Ok(text) => Note::parse(path, &text),
                Err((true, _)) => return Err((id, moved)),
                Err((false, error)) => Err(error),
            };
            match parsed {
                Ok(entry) if entry.id == id => Ok(entry),
                Ok(_) => Err((id, moved)),
                Err(error) => {
                    broken.push(entry);
                    Err((id, format!("{path} cannot be read: {error}")))
                }
            }
        })
        .collect();
    read_rules(index.loot_sources(), notes, broken)
}

/// An act of the DM, as its result shows it.
pub struct Made {
    object: String,
    entries: Vec<Entry>,
    label: String,
    raised: Option<NoticeRef>,
    pub session: Option<Uuid>,
    /// The title and the notes of the event that `Add to Timeline` makes.
    pub title: String,
    pub words: String,
}

#[derive(Default)]
struct Results {
    acts: Acts<Trackers>,
    deleted: Acts<Trackers>,
    made: HashMap<String, Rc<Made>>,
}

#[derive(Default)]
pub struct Trackers {
    draft_editor: Editor,
    campaign: Option<Campaign>,
    manifest: Option<Result<String, String>>,
    index: Option<Arc<dyn RuleSource>>,
    next_id: Option<fn() -> Uuid>,
    last_check: Option<Instant>,
    clock_seen: Option<(u64, bool)>,
    today: Today,
    /// The ledger's bytes as read or written last.
    baseline: Option<Option<Vec<u8>>>,
    revision: Revised<u64>,
    pub rules: Rules,
    pub ledger: Ledger,
    /// Why `Trackers.md` cannot be read.
    pub unreadable: Option<String>,
    pub played: Option<Uuid>,

    pub state: State,
    pub due_rows: Vec<DueRow>,
    pub quick_actions: Arc<[QuickAction]>,
    pub history: HashMap<String, Vec<history::Row>>,
    pub problems: Vec<(Option<Uuid>, String)>,
    ended: HashSet<NoticeRef>,

    pub acts: Acts<Trackers>,
    /// The results of deletions from a history, by house rule note and entry.
    pub deleted: Acts<Trackers>,
    /// The house rule note of the last deletion: a refusal shows there.
    pub deleted_in: Option<Uuid>,
    /// The last act on each object.
    made: HashMap<String, Rc<Made>>,
    /// The results of the campaigns that were open before.
    shelved: HashMap<PathBuf, Results>,
    /// Where the last act was made: Ctrl+Z works there.
    pub pressed_in: AskedIn,
    pub asking: Option<Asking>,
    focus_asking: bool,
    unticked: HashSet<Tick>,
    /// The notices that had ended when their file was read: their choices are not known.
    lost: HashSet<NoticeRef>,
    choose_again: HashSet<NoticeRef>,
    rolls: HashMap<RollKey, String>,

    pub wants_notice: Option<NoticeRef>,
    wants_timeline: Option<Rc<Made>>,
    /// The deletion that the DM looks at in place of a refused Undo.
    pub wants_review: Option<history::Deletion>,
    pub wants_event: Option<String>,
    pub wants_rules: bool,
    pub wants_house_rule_note: bool,
}

impl Trackers {
    pub fn with_ids(next_id: fn() -> Uuid) -> Self {
        Self {
            next_id: Some(next_id),
            ..Self::default()
        }
    }

    /// Follow the campaign, its content and the ledger on disk. Called each frame.
    pub fn poll(
        &mut self,
        index: Option<Arc<dyn RuleSource>>,
        campaign: Option<&Campaign>,
        played: Option<Uuid>,
        timeline: Clock<'_>,
    ) {
        if self.played != played {
            // A number typed for one session is never recorded in another.
            self.asking = None;
            self.rolls.clear();
            self.played = played;
        }
        let key = |campaign: &Campaign| (campaign.id, campaign.path.clone());
        if campaign.map(key) != self.campaign.as_ref().map(key) {
            self.change_campaign(campaign);
        }
        let Some(campaign) = campaign else { return };
        self.follow_clock(timeline);
        if let Some(index) = index
            && self
                .index
                .as_ref()
                .is_none_or(|old| old.generation() != index.generation())
        {
            self.manifest = Some(index.manifest(campaign));
            self.index = Some(index);
            self.rules = self.rules_now();
            self.settle();
            self.last_check = None;
        }
        let checked = |at: Instant| at.elapsed() < CHECK_DISK_EVERY;
        if self.in_play() && !self.last_check.is_some_and(checked) {
            self.last_check = Some(Instant::now());
            self.read_disk();
        }
    }

    fn change_campaign(&mut self, campaign: Option<&Campaign>) {
        let mut shelved = std::mem::take(&mut self.shelved);
        if let Some(old) = &self.campaign {
            let results = Results {
                acts: std::mem::take(&mut self.acts),
                deleted: std::mem::take(&mut self.deleted),
                made: std::mem::take(&mut self.made),
            };
            shelved.insert(old.path.clone(), results);
        }
        let results = campaign
            .and_then(|campaign| shelved.remove(&campaign.path))
            .unwrap_or_default();
        *self = Self {
            campaign: campaign.cloned(),
            played: self.played,
            next_id: self.next_id,
            acts: results.acts,
            deleted: results.deleted,
            made: results.made,
            shelved,
            ..Self::default()
        };
        self.revision.revise(|_| Changed::Yes);
    }

    pub fn follow_clock(&mut self, timeline: Clock<'_>) {
        let seen = Some((timeline.changes, timeline.conflict));
        if self.clock_seen != seen {
            self.clock_seen = seen;
            let today = today(&timeline);
            if today != self.today {
                self.today = today;
                self.settle();
            }
        }
    }

    pub fn ledger_path(&self) -> Option<PathBuf> {
        Some(ledger::path(&self.campaign.as_ref()?.path))
    }

    pub fn read_again(&mut self) {
        self.baseline = None;
        self.read_disk();
    }

    /// Take the ledger's text when it changed. A file that cannot be read shows nothing old.
    pub fn read_disk(&mut self) {
        let Some(path) = self.ledger_path() else {
            return;
        };
        let bytes = match ledger::read_bytes(&path) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.baseline = None;
                if self.unreadable.as_ref() != Some(&error) {
                    self.unreadable = Some(error);
                    self.ledger = Ledger::default();
                    self.settle();
                }
                return;
            }
        };
        if self.baseline.as_ref() == Some(&bytes) {
            return;
        }
        (self.ledger, self.unreadable) = match ledger::parse_bytes(bytes.as_deref()) {
            Ok(ledger) => (ledger, None),
            Err(error) => (Ledger::default(), Some(error)),
        };
        self.baseline = Some(bytes);
        let known = std::mem::take(&mut self.ended);
        self.settle();
        self.lost.extend(self.ended.difference(&known).cloned());
    }

    pub fn in_play(&self) -> bool {
        self.rules.in_play()
    }

    /// Something left out of the count can hide notices.
    pub fn due_incomplete(&self) -> bool {
        !self.rules.problems.is_empty()
            || !self.state.missing_lines.is_empty()
            || !self.state.overflowed.is_empty()
            || !self.state.too_many_days.is_empty()
    }

    pub fn due(&self) -> usize {
        self.due_rows.len()
    }

    /// Moves on at each change of what the views show.
    pub fn revision(&self) -> Revision {
        self.revision.revision()
    }

    pub fn next_day(&self, day: &Dated) -> Option<u64> {
        match self.today {
            Today::Day(today) if !self.state.too_many_days.contains(&day.key) => {
                day.def.as_ref().ok()?.next_day(today)
            }
            _ => None,
        }
    }

    pub fn fault(&self) -> Option<String> {
        match (&self.unreadable, &self.rules.unreadable) {
            (Some(error), _) => Some(format!(
                "{} cannot be read: {error} The history in the file is safe. Splat writes nothing to it until it can be read.",
                ledger::FILE
            )),
            (None, Some(error)) => Some(format!(
                "{error} Splat shows no tracker and records nothing until it can be read. It reads the notes again when its window gets focus."
            )),
            (None, None) => None,
        }
    }

    fn settle(&mut self) {
        self.revision.revise(|settles| {
            *settles += 1;
            Changed::Yes
        });
        self.state = replay(&self.rules, &self.ledger, &self.today);
        self.ended = self
            .ledger
            .changes
            .iter()
            .filter_map(|entry| entry.ended().cloned())
            .collect();
        self.history = history::rows(&self.rules, &self.ledger, &self.state);
        self.problems = history::problems(&self.rules, &self.state);
        let readable = self.unreadable.is_none() && self.rules.unreadable.is_none();
        self.due_rows = Vec::new();
        self.quick_actions = Arc::default();
        if self.in_play() && readable {
            self.due_rows = view::due_rows(&self.rules, &self.state);
            self.quick_actions = view::quick_actions(&self.rules);
            let rolls = self.due_rows.iter().flat_map(|row| &row.rolls);
            let open: HashSet<&RollKey> = rolls.map(|roll| &roll.key).collect();
            self.rolls.retain(|key, _| open.contains(key));
            self.ask_again();
        }
    }

    /// A notice that opens again with no choices kept has no change ticked.
    fn ask_again(&mut self) {
        self.choose_again.retain(|id| !self.ended.contains(id));
        for row in self
            .due_rows
            .iter_mut()
            .filter(|row| !row.checks.is_empty())
        {
            let mut ticks = row.checks.iter().map(|(_, tick)| tick);
            let id = &row.notice.id;
            if self.lost.remove(id) && !ticks.any(|tick| self.unticked.contains(tick)) {
                let ticks = row.checks.iter().map(|(_, tick)| tick.clone());
                self.unticked.extend(ticks);
                self.choose_again.insert(id.clone());
            }
            if self.choose_again.contains(id) {
                let words = " Choose the changes again. Earlier choices are unavailable.";
                row.words.push_str(words);
                row.under_heading.iter_mut().for_each(|w| w.push_str(words));
            }
        }
    }

    fn rules_now(&self) -> Rules {
        match (&self.campaign, &self.manifest, &self.index) {
            (Some(campaign), Some(Ok(manifest)), Some(index)) => {
                rules_on_disk(campaign, manifest, index.as_ref())
            }
            (_, Some(Err(error)), _) => Rules::cannot_read(
                RulesFile::Manifest,
                format!("Campaign.md cannot be read: {error}"),
            ),
            _ => Rules::default(),
        }
    }

    /// Every write passes here. It reads the definitions and the ledger as the files hold them
    /// now, and writes nothing when a definition changed since the views drew it.
    fn commit(
        &mut self,
        build: impl FnOnce(&Rules, &Ledger, &Today) -> Result<Op, Refused>,
    ) -> Result<Op, String> {
        let path = self.ledger_path().ok_or("No campaign is open.")?;
        let rules = self.rules_now();
        let changed = !rules.same_definitions(&self.rules);
        let today = &self.today;
        let result = ledger::commit(&path, |ledger| {
            if rules.unreadable.is_some() {
                let file = rules.unreadable_file.unwrap_or(RulesFile::HouseRuleNote);
                return Err(Refused::RulesUnreadable(file));
            }
            if changed {
                return Err(Refused::RulesChanged);
            }
            build(&rules, ledger, today)
        });
        let why = match result {
            Ok((bytes, ledger, op)) => {
                self.baseline = Some(Some(bytes));
                self.ledger = ledger;
                self.unreadable = None;
                self.settle();
                return Ok(op);
            }
            Err(Fault::NotRead(error)) => format!("{} cannot be read: {error}", ledger::FILE),
            Err(Fault::Refused(cause)) => view::refusal(cause),
            Err(Fault::NotSaved(error)) => format!("{} was not saved: {error}", ledger::FILE),
        };
        if changed {
            self.rules = rules;
            self.baseline = None;
        }
        self.read_disk();
        Err(why)
    }

    /// One act on `object`, called `name` when it is refused. Its result keeps the Undo.
    fn act(&mut self, from: &AskedIn, object: String, name: &str, act: Act<'_>) -> bool {
        let (session, next_id) = (self.played, self.next_id.unwrap_or(Uuid::new_v4));
        let entries = match self
            .commit(|rules, ledger, today| act.build(rules, ledger, today, session, next_id))
        {
            Ok(Op::Append(entries)) => entries,
            Ok(_) => return true,
            Err(why) => return self.refuse(name, &why),
        };
        let label = label(&self.rules, &self.ledger, &entries);
        let words = view::result_words(&self.rules, &self.ledger, &self.state, &entries);
        let line = head(&entries).and_then(|entry| entry.change()?.instance.clone());
        let title = line.map_or_else(|| label.clone(), |line| format!("{label}: {line}"));
        let raised = self.state.due.iter().find(|notice| {
            let change = notice.id.change();
            entries.iter().any(|entry| change == Some(&entry.id))
        });
        let made = Rc::new(Made {
            raised: raised.map(|notice| notice.id.clone()),
            object,
            entries,
            label,
            session,
            title,
            words,
        });
        self.pressed_in = from.clone();
        self.made.insert(made.object.clone(), made.clone());
        self.show(&made, true);
        true
    }

    fn refuse(&mut self, name: &str, why: &str) -> bool {
        let words = format!("Nothing was recorded for {name}. {why}");
        self.acts.refuse(words);
        false
    }

    /// The result of an act. It offers `Add to Timeline` until the event is there.
    fn show(&mut self, made: &Rc<Made>, add: bool) {
        let (undone, added) = (made.clone(), made.clone());
        let undo = format!("Undo: {}", made.label);
        self.acts
            .done(&made.object, &made.words, undo, move |trackers| {
                trackers.take_back(&undone)
            });
        if let Some(notice) = made.raised.clone() {
            self.acts.offer("Show notice", move |trackers| {
                trackers.wants_notice = Some(notice.clone());
            });
        }
        if add {
            self.acts.offer("Add to Timeline", move |trackers| {
                trackers.wants_timeline = Some(added.clone());
            });
        }
    }

    /// Undo an act. When later changes need it, its result offers to delete it in their place.
    fn take_back(&mut self, made: &Made) -> Result<(), String> {
        let undo = |rules: &Rules, ledger: &Ledger, today: &Today| {
            removal(rules, today, ledger, &made.entries, true)
        };
        let Err(why) = self.commit(undo) else {
            return Ok(());
        };
        let refused = undo(&self.rules, &self.ledger, &self.today);
        if matches!(refused, Err(Refused::DependsOn(_))) {
            let review = {
                let (object, entry) = (made.object.clone(), made.entries[0].clone());
                move |trackers: &Trackers| {
                    let place = history::Place::Result(object.clone());
                    trackers.deletion(place, &entry)
                }
            };
            if review(self).stands(self) {
                self.acts
                    .offer_on(&made.object, "Review delete…", move |trackers| {
                        let review = review(trackers);
                        trackers.wants_review = review.stands(trackers).then_some(review);
                    });
            }
        }
        Err(why)
    }

    /// The act to add to the Timeline, while no later change touched what it changed.
    pub fn event_to_add(&mut self) -> Option<Rc<Made>> {
        let made = self.wants_timeline.take()?;
        let now = self.ledger.changes.iter().map(|e| (e.id.as_str(), e));
        let now: HashMap<&str, &Entry> = now.collect();
        let held = |entry: &Entry| now.get(entry.id.as_str()) == Some(&entry);
        let whole = made.entries.iter().all(held);
        if !whole || touched_later(&self.ledger, &made.entries, true).is_some() {
            let words = "Nothing was added to the Timeline. A later change replaced this one.";
            self.acts.refuse(words);
            return None;
        }
        self.show(&made, false);
        Some(made)
    }

    /// The event of `made` left the Timeline: its result offers the add again.
    pub fn event_removed(&mut self, made: &Rc<Made>) {
        let last = self.made.get(&made.object);
        if last.is_some_and(|last| Rc::ptr_eq(last, made)) && self.acts.of(&made.object).is_some() {
            self.show(made, true);
        }
    }

    fn press(&mut self, action: &ActionRef, asked: Option<i64>, from: &AskedIn) -> bool {
        let object = view::line_object(&action.tracker, action.line.as_deref());
        let act = Act::Press {
            key: &action.tracker,
            instance: action.line.as_deref(),
            action: action.quick(),
            asked,
        };
        self.act(from, object, &action.label, act)
    }

    /// An action that asks for an amount opens its field in view `from`. Any other is done now.
    pub fn press_quick(&mut self, action: &ActionRef, from: &AskedIn) {
        let def = self.rules.def(&action.tracker);
        let quick = def.and_then(|def| find_quick(def, action.quick()).ok());
        if quick.is_some_and(Quick::asks) {
            self.ask(Asked::Amount(action.clone()), String::new(), from);
        } else {
            self.press(action, None, from);
        }
    }

    pub fn ask_value(&mut self, line: TrackerLine, shown: i64, from: &AskedIn) {
        self.ask(Asked::Value(line), shown.to_string(), from);
    }

    fn ask(&mut self, asked: Asked, typed: String, from: &AskedIn) {
        self.focus_asking = true;
        self.asking = Some(Asking {
            asked,
            original: typed.clone(),
            typed,
            invalid: false,
            from: from.clone(),
        });
    }

    pub fn asking(&self, from: &AskedIn) -> Option<&Asking> {
        self.asking.as_ref().filter(|asking| asking.from == *from)
    }

    /// Whether the field in view `from` takes the keyboard in this frame.
    pub fn take_focus_asking(&mut self, from: &AskedIn) -> bool {
        self.asking(from).is_some() && std::mem::take(&mut self.focus_asking)
    }

    pub fn set_typed(&mut self, from: &AskedIn, words: &str) {
        if let Some(asking) = self.asking.as_mut().filter(|asking| asking.from == *from) {
            words.clone_into(&mut asking.typed);
            asking.invalid = false;
        }
    }

    /// Leaving the field closes it only while nothing was typed.
    pub fn blur_asking(&mut self, from: &AskedIn) {
        if self
            .asking(from)
            .is_some_and(|asking| !asking.invalid && asking.typed == asking.original)
        {
            self.asking = None;
        }
    }

    /// Enter applies the number, and keeps the field when nothing was recorded. Escape closes it.
    pub fn end_asking(&mut self, from: &AskedIn, enter: bool) {
        let Some(mut asking) = self.asking.take_if(|asking| asking.from == *from) else {
            return;
        };
        if !enter {
            return;
        }
        let amount = parse_signed(&asking.typed).filter(|n| i32::try_from(*n).is_ok());
        let done = match (&asking.asked, amount) {
            (_, None) => false,
            (Asked::Amount(action), amount) => self.press(action, amount, from),
            (Asked::Value(line), Some(value)) => {
                let (key, instance) = (line.tracker.as_str(), line.line.as_deref());
                let name = place_name(&self.rules, key, instance);
                let act = Act::Set {
                    key,
                    instance,
                    value,
                };
                self.act(from, view::line_object(key, instance), &name, act)
            }
        };
        if !done {
            asking.invalid = amount.is_none();
            self.focus_asking = true;
            self.asking = Some(asking);
        }
    }

    /// These tiles left the screen: a field open in one of them ends.
    pub fn tiles_hidden(&mut self, left: &dyn Fn(&str, &str) -> bool) {
        self.asking.take_if(
            |asking| matches!(&asking.from, AskedIn::Tile { grid, tile } if left(grid, tile)),
        );
    }

    /// An act on a notice, on the campaign day at the click.
    fn act_on(
        &mut self,
        drawn: &Notice,
        (object, name): (String, &str),
        from: &AskedIn,
        now: Clock<'_>,
        act: Act<'_>,
    ) -> bool {
        let seen = self.today.clone();
        self.follow_clock(now);
        if let (NoticeRef::Day { .. }, Today::Day(seen), Today::Day(now)) =
            (&drawn.id, seen, &self.today)
            && seen != *now
        {
            return self.refuse(name, &view::refusal(Refused::Changed(Part::DayCount)));
        }
        self.act(from, object, name, act)
    }

    fn end(&mut self, drawn: &Notice, from: &AskedIn, now: Clock<'_>, act: Act<'_>) {
        let name = drawn.name(&self.rules);
        self.act_on(drawn, (view::notice_id(&drawn.id), &name), from, now, act);
    }

    pub fn press_done(&mut self, drawn: &Notice, ticks: &[Tick], from: &AskedIn, now: Clock<'_>) {
        let ticked: Vec<bool> = ticks.iter().map(|tick| self.ticked(tick)).collect();
        let ticked = &ticked;
        self.end(drawn, from, now, Act::Done { drawn, ticked });
    }

    pub fn press_dismiss(&mut self, drawn: &Notice, from: &AskedIn, now: Clock<'_>) {
        self.end(drawn, from, now, Act::Dismiss { drawn });
    }

    /// End all open days of a day mark.
    pub fn dismiss_all(&mut self, drawn: &Notice, from: &AskedIn, now: Clock<'_>) {
        self.end(drawn, from, now, Act::DismissAll { drawn });
    }

    /// Roll a notice's table, or take the typed die. A wrong typed die rolls nothing.
    pub fn roll(
        &mut self,
        drawn: &Notice,
        roll: &DueRoll,
        automatic: bool,
        from: &AskedIn,
        now: Clock<'_>,
    ) {
        let words = self.typed_roll(&roll.key).trim().to_owned();
        let typed = roll.number(&words);
        if typed.is_none() && (!automatic || !words.is_empty()) {
            return;
        }
        let table = roll.key.table.as_str();
        let object = format!("{} {table} {}", view::notice_id(&drawn.id), roll.key.count);
        let act = Act::Roll {
            drawn,
            table,
            typed,
        };
        if self.act_on(drawn, (object, &roll.label), from, now, act) {
            self.rolls.remove(&roll.key);
        }
    }

    pub fn typed_roll(&self, key: &RollKey) -> &str {
        self.rolls.get(key).map_or("", String::as_str)
    }

    pub fn type_roll(&mut self, key: &RollKey, words: &str) {
        self.rolls.insert(key.clone(), words.to_owned());
    }

    /// A proposed change is ticked until the DM unticks it, or its notice asks again.
    pub fn ticked(&self, tick: &Tick) -> bool {
        !self.unticked.contains(tick)
    }

    pub fn set_ticked(&mut self, tick: &Tick, on: bool) {
        self.choose_again.remove(&tick.0);
        if on {
            self.unticked.remove(tick);
        } else {
            self.unticked.insert(tick.clone());
        }
    }

    /// The unticked changes of the open notices survive a close.
    pub fn recover(&mut self, drafts: &mut Drafts) {
        if self.campaign.as_ref().map(|campaign| campaign.id) != drafts.campaign() {
            return;
        }
        let (draft, saved) =
            drafts.claim::<HashSet<Tick>>(&self.draft_editor, Kind::TRACKER_CHOICES);
        self.unticked.extend(saved.into_iter().flatten());
        let open = |(notice, _): &&Tick| !self.ended.contains(notice);
        let open: HashSet<&Tick> = self.unticked.iter().filter(open).collect();
        draft.changes(drafts, !open.is_empty(), || open);
    }
}

fn ids(entries: &[Entry]) -> HashSet<&str> {
    entries.iter().map(|entry| entry.id.as_str()).collect()
}

/// A roll in turn: its notice, its table and the name it is for.
fn turn(entry: &Entry) -> Option<(&NoticeRef, &str, &str)> {
    match &entry.action {
        Action::Notice {
            notice,
            act: NoticeAct::Roll(roll),
        } => Some((notice, &roll.table, roll.name.as_deref()?)),
        _ => None,
    }
}

/// The newest entry after `entries` that takes the next turn of one of their rolls or, with
/// `values`, changes one of their lines.
fn touched_later<'a>(ledger: &'a Ledger, entries: &[Entry], values: bool) -> Option<&'a Entry> {
    let own = ids(entries);
    let line = |change: &'_ ledger::ValueChange| (change.tracker.clone(), change.instance.clone());
    let changes = entries.iter().filter(|_| values).filter_map(Entry::change);
    let lines: HashSet<_> = changes.map(line).collect();
    let turns = entries.iter().filter_map(turn);
    let turns: HashSet<_> = turns.map(|(notice, table, _)| (notice, table)).collect();
    let touches = |entry: &&Entry| {
        entry
            .change()
            .is_some_and(|change| lines.contains(&line(change)))
            || turn(entry).is_some_and(|(notice, table, _)| turns.contains(&(notice, table)))
    };
    let mine = |entry: &Entry| own.contains(entry.id.as_str());
    let first = ledger.changes.iter().position(mine)?;
    let mut later = ledger.changes[first..].iter().rev();
    later.find(|entry| !mine(entry) && touches(entry))
}

/// Take `entries` out of the ledger, only while it holds them as written, with nothing later that
/// needs them. An Undo also puts their values back, so it needs them as the act left them.
fn removal(
    rules: &Rules,
    today: &Today,
    ledger: &Ledger,
    entries: &[Entry],
    undo: bool,
) -> Result<Op, Refused> {
    let needs =
        |later| Refused::DependsOn(label(rules, ledger, std::slice::from_ref::<Entry>(later)));
    let held = with_dependents(ledger, &entries[0]);
    if held != entries {
        let own = ids(entries);
        let (mine, others): (Vec<&Entry>, Vec<&Entry>) = held
            .iter()
            .partition(|entry| own.contains(entry.id.as_str()));
        return Err(match others.first() {
            Some(later) if mine.iter().copied().eq(entries) => needs(later),
            _ => Refused::LedgerChanged,
        });
    }
    if let Some(later) = touched_later(ledger, entries, undo) {
        return Err(needs(later));
    }
    let op = Op::Remove(held);
    match orphaned(rules, today, ledger, &ledger.apply(&op)?) {
        Some(name) => Err(Refused::DependsOn(name)),
        None => Ok(op),
    }
}
