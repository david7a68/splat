//! The house rules' trackers: the notes in play, the ledger's replay, and the acts that write it.
#[path = "trackers/app.rs"]
mod app;
pub use app::{clock, clock_now, poll};
#[cfg(test)]
#[path = "trackers/tests.rs"]
mod tests;

#[path = "trackers/choices.rs"]
mod choices;
#[path = "trackers/history.rs"]
pub mod history;
#[path = "trackers/view.rs"]
pub mod view;

use crate::design::memo::{Changed, Revised, Revision};
use crate::design::{Acts, HasUndo, ResultOrder, acts::Redo};
use ledger::{Action, Entry, Ledger, NoticeAct, NoticeRef, Op};
pub use splat_campaign::trackers::*;
use splat_campaign::{campaign::Campaign, timeline};
use splat_content::content::Entry as Note;
use splat_content::recovery::Editor;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
};
use uuid::Uuid;
use view::{
    Asked, AskedIn, Asking, DueRoll, DueRow, Field, QuickAction, RollKey, Tick, TrackerLine,
};

const CHECK_DISK_EVERY: f64 = 1.;

/// The part of the Timeline that says which day it is.
pub struct Clock<'a> {
    pub changes: u64,
    pub conflict: bool,
    pub unreadable: Option<&'a str>,
    pub day: Option<u64>,
}

pub fn today(book: &Clock<'_>) -> Today {
    let changed = book.conflict.then_some(timeline::CHANGED_UNDER_DRAFT);
    match book.unreadable.or(changed) {
        Some(why) => Today::NotRead(why.to_owned()),
        None => Today::Day(book.day.unwrap_or(0)),
    }
}

/// The same reason can end a refusal or precede the steps to repair the file.
fn file_reason(mut words: String) -> String {
    words.truncate(words.trim_end().len());
    if !words.ends_with(['.', '?', '!', '…']) {
        words.push('.');
    }
    words
}

pub fn rules_on_disk(campaign: &Campaign, manifest: &str, index: &dyn RuleSource) -> Rules {
    let read = |path: &str| {
        std::fs::read_to_string(campaign.path.join(path)).map_err(|error| {
            let gone = error.kind() == std::io::ErrorKind::NotFound;
            (gone, splat_content::file_fault::cause(&error))
        })
    };
    let campaign_note = read(manifest)
        .map_err(|(_, error)| error)
        .and_then(|text| Note::parse(manifest, &text))
        .and_then(|entry| {
            if entry.kind != "campaign" || entry.id != campaign.id {
                return Err("it is not this campaign’s manifest.".into());
            }
            Ok(entry)
        })
        .map_err(|error| format!("{manifest} cannot be read: {error}"));
    let ids = match campaign_note.and_then(|entry| rules_in_play(&entry)) {
        Ok(ids) if ids.is_empty() => return Rules::default(),
        Ok(ids) => ids,
        Err(error) => return Rules::cannot_read(file_reason(error)),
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
                    Err((id, file_reason(format!("{path} cannot be read: {error}"))))
                }
            }
        })
        .collect();
    read_rules(index.loot_sources(), notes, broken)
}

/// An act of the DM, as its result shows it.
pub struct Made {
    id: ResultOrder,
    notice: Option<NoticePress>,
    object: String,
    entries: Vec<Entry>,
    /// The file before the act and after it.
    swap: ledger::Swap,
    pub session: Option<Uuid>,
    /// The title of the event that `Add to Timeline` makes.
    pub title: String,
    outcome: view::Outcome,
}

impl Made {
    /// The Timeline keeps the original result even after a notice ends.
    pub fn words(&self) -> String {
        self.outcome.words()
    }
}

struct Press {
    made: Rc<Made>,
    quick: Option<ActionRef>,
}

impl Press {
    /// The controls that identify the press, including after its result has gone.
    fn shown_by(&self, target: &Target) -> bool {
        match target {
            Target::Line(line) => self.made.object == *line,
            Target::Quick(action) => self.quick.as_ref() == Some(action),
            // Done can put changes before the notice. A series starts with its displayed day.
            Target::Due(id) => head(&self.made.entries).and_then(Entry::notice) == Some(id),
        }
    }
}

pub enum Target {
    Line(String),
    Quick(ActionRef),
    Due(NoticeRef),
}

/// A button can keep its name and place through a change to its effect.
fn button_key(action: &ActionRef) -> (&str, Option<&str>, &str) {
    (&action.tracker, action.line.as_deref(), &action.label)
}

fn due_ids(rows: &[DueRow]) -> HashSet<&NoticeRef> {
    rows.iter().map(|row| &row.notice.id).collect()
}

#[derive(Default)]
pub struct Trackers {
    draft_editor: Editor,
    campaign: Option<Campaign>,
    index: Option<Arc<dyn RuleSource>>,
    next_id: Option<fn() -> Uuid>,
    last_check: Option<f64>,
    clock_seen: Option<(u64, bool)>,
    today: Today,
    /// The ledger's bytes as read or written last.
    baseline: Option<Option<Vec<u8>>>,
    revision: Revised<u64>,
    /// Ticking a proposal can change the height of a Due row without changing the ledger.
    due_revision: Revised<()>,
    pub rules: Rules,
    pub ledger: Ledger,
    /// Why `Trackers.md` cannot be read.
    pub unreadable: Option<String>,
    pub played: Option<Uuid>,

    pub state: State,
    pub due_rows: Vec<DueRow>,
    pub quick_actions: Arc<[QuickAction]>,
    line_actions: HashMap<String, view::TrackerActions>,
    pub history: HashMap<String, Vec<history::Row>>,
    pub problems: Vec<(Option<Uuid>, String)>,
    ended: HashSet<NoticeRef>,

    pub acts: Acts<Trackers>,
    /// The results of deletions from a history, by house rule note and entry.
    pub deleted: Acts<Trackers>,
    made: HashMap<String, Rc<Made>>,
    /// Each Undo and Redo keeps its own press, even after another on the same line.
    presses: HashMap<ResultOrder, std::rc::Weak<Press>>,
    /// Each add points at the Timeline's own ticket.
    added: HashMap<ResultOrder, (std::rc::Weak<Made>, String, bool)>,
    pub asking: Option<Asking>,
    focus_asking: bool,
    choices: choices::Choices,
    /// The notices that had ended when their file was read: their choices are not known.
    lost: HashSet<NoticeRef>,
    rolls: HashMap<RollKey, String>,

    pub wants_notice: Option<NoticeRef>,
    wants_timeline: Option<Rc<Made>>,
    /// The deletion that the DM looks at in place of a refused Undo.
    pub wants_review: Option<Rc<history::Deletion>>,
}

enum Finish<'a> {
    Cancel,
    Enter,
    Leave,
    SessionChanged,
    RuleLost(Field, &'a str),
}

impl Trackers {
    pub fn with_ids(next_id: fn() -> Uuid) -> Self {
        Self {
            next_id: Some(next_id),
            ..Self::default()
        }
    }

    /// Follow the campaign, its content and the ledger on disk. Called each frame. True when the
    /// notes were read again.
    pub fn poll(
        &mut self,
        index: Option<Arc<dyn RuleSource>>,
        campaign: Option<&Campaign>,
        played: Option<Uuid>,
        timeline: Clock<'_>,
    ) -> bool {
        if self.played != played {
            // A number typed for one session is never recorded in another.
            self.finish(Finish::SessionChanged);
            self.rolls.clear();
            self.played = played;
        }
        if campaign.map(Campaign::place) != self.campaign.as_ref().map(Campaign::place) {
            self.change_campaign(campaign);
        }
        if campaign.is_none() {
            return false;
        }
        self.follow_clock(timeline);
        let read = index.filter(|index| {
            self.index.as_ref().map(|old| old.generation()) != Some(index.generation())
        });
        let again = read.is_some();
        if let Some(index) = read {
            self.index = Some(index);
            self.replace_rules(self.rules_now());
            self.settle();
            self.last_check = None;
        }
        let now = splat_design::frame_clock::now();
        let due = |at: f64| now - at >= CHECK_DISK_EVERY;
        if self.in_play() && self.last_check.is_none_or(due) {
            self.last_check = Some(now);
            self.read_disk();
        }
        again
    }

    fn change_campaign(&mut self, campaign: Option<&Campaign>) {
        self.finish(Finish::Cancel);
        let id = campaign.map(|campaign| campaign.id);
        self.acts.campaign(id);
        self.deleted.campaign(id);
        *self = Self {
            campaign: campaign.cloned(),
            played: self.played,
            next_id: self.next_id,
            acts: std::mem::take(&mut self.acts),
            deleted: std::mem::take(&mut self.deleted),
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

    /// The house rule notes in play are read, and hold no tracker and no day mark.
    pub fn holds_none(&self) -> bool {
        let rules = &self.rules;
        self.in_play()
            && self.fault().is_none()
            && !self.due_incomplete()
            && rules.trackers.is_empty()
            && rules.day_marks.is_empty()
    }

    pub fn due_incomplete(&self) -> bool {
        !self.rules.problems.is_empty()
            || self.rules.blocked_marks
            || !self.state.missing_lines.is_empty()
            || !self.state.too_many_days.is_empty()
    }

    pub fn due(&self) -> usize {
        self.due_rows.len()
    }

    pub fn revision(&self) -> Revision {
        self.revision.revision()
    }

    pub fn due_revision(&self) -> Revision {
        self.due_revision.revision()
    }

    /// The changes of a session, for the Undo of its start.
    pub fn written_in(&self, session: Uuid) -> Vec<String> {
        let entries = self.ledger.changes.iter();
        let own = entries.filter(|entry| entry.session == Some(session));
        own.map(|entry| entry.id.clone()).collect()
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
        let (mut message, recovery) = match (&self.unreadable, &self.rules.unreadable) {
            (Some(error), _) => (
                file_reason(format!("{} cannot be read: {error}", ledger::FILE)),
                "The history in the file is safe. Splat writes nothing to it until it can be read.",
            ),
            (None, Some(error)) => (
                error.clone(),
                "Splat shows no tracker and records nothing until you fix the campaign file. It reads the notes again when its window gets focus.",
            ),
            (None, None) => return None,
        };
        message.push(' ');
        message.push_str(recovery);
        Some(message)
    }

    fn replace_rules(&mut self, rules: Rules) {
        if let Some(ask) = &mut self.asking {
            let field = ask.refresh(&rules);
            if field.open() {
                ask.update_advice(&mut self.acts, Some(field));
            } else {
                self.finish(Finish::RuleLost(
                    field,
                    rules.unreadable.as_deref().unwrap_or(RULES_CHANGED),
                ));
            }
        }
        self.line_actions = view::line_actions(&rules);
        self.rules = rules;
        // Another tracker can gain or lose the same label. Only the button's name
        // follows the rules. Its press still owns the original entries and effect.
        if !self.presses.is_empty() {
            let buttons = self
                .line_actions
                .values()
                .flat_map(|tracker| &tracker.actions);
            let names: HashMap<_, _> = buttons
                .map(|button| (button_key(&button.reference), &button.name))
                .collect();
            for (id, label) in self.acts.undo_labels() {
                if let Some(press) = self.presses.get(&id).and_then(std::rc::Weak::upgrade)
                    && let Some(action) = &press.quick
                    && let Some(name) = names.get(&button_key(action))
                {
                    *label = format!("Undo: {name}");
                }
            }
        }
    }

    fn revise(&mut self) {
        self.due_revision.revise(|_| Changed::Yes);
        self.revision.revise(|settles| {
            *settles += 1;
            Changed::Yes
        });
    }

    fn settle(&mut self) {
        self.revise();
        self.state = replay(&self.rules, &self.ledger, &self.today);
        // A field that the DM did not edit follows the value.
        if let Some(Asking {
            asked: Asked::Value(line),
            original: Some(old),
            typed,
            ..
        }) = &mut self.asking
            && *typed == old.to_string()
        {
            let (key, line) = (&line.tracker, line.line.as_deref());
            let now = self.state.value(&self.rules, key, line);
            if *old != now {
                *old = now;
                *typed = now.to_string();
                // The next number that the DM types takes the place of this one.
                self.focus_asking = true;
            }
        }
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
            let trackers = self.rules.trackers.iter();
            let actions = trackers.filter_map(|tracker| self.line_actions.get(&tracker.key));
            self.quick_actions = actions
                .flat_map(|tracker| &tracker.actions)
                .cloned()
                .collect();
            let rolls = self.due_rows.iter().flat_map(|row| &row.rolls);
            let open: HashSet<&RollKey> = rolls.map(|roll| &roll.key).collect();
            self.rolls.retain(|key, _| open.contains(key));
            self.keep_choices();
        }
        let due = due_ids(&self.due_rows);
        for act in self.acts.current_mut() {
            if let Some(made) = self.made.get(&act.object).filter(|made| made.id == act.id) {
                made.outcome.follow(act, &due);
            }
        }
    }

    pub fn tracker_name(&self, key: &str) -> Option<&str> {
        self.line_actions
            .get(key)
            .map(|tracker| tracker.name.as_str())
    }

    // A tile can still hold the original amount after a change to this button's effect.
    fn action_name(&self, action: &ActionRef) -> String {
        self.actions_of(&action.tracker, action.line.as_deref())
            .find(|current| button_key(&current.reference) == button_key(action))
            .map_or_else(|| action.words(), |current| current.name.clone())
    }

    /// The actions of one line of a tracker.
    pub fn actions_of<'a>(
        &'a self,
        key: &str,
        line: Option<&'a str>,
    ) -> impl Iterator<Item = &'a QuickAction> {
        let actions = self
            .line_actions
            .get(key)
            .into_iter()
            .flat_map(|tracker| &tracker.actions);
        actions.filter(move |action| action.reference.line.as_deref() == line)
    }

    pub fn rules_now(&self) -> Rules {
        let (Some(campaign), Some(index)) = (&self.campaign, &self.index) else {
            return Rules::default();
        };
        match index.manifest(campaign) {
            Ok(manifest) => rules_on_disk(campaign, manifest, index.as_ref()),
            Err(error) => Rules::cannot_read(file_reason(format!(
                "The campaign file cannot be read: {error}"
            ))),
        }
    }

    /// Every write passes here. It reads the definitions and the ledger as the files hold them
    /// now, and writes nothing when a definition changed since the views drew it.
    fn commit(
        &mut self,
        undone: Option<&ledger::Swap>,
        build: impl FnOnce(&Rules, &Ledger, &Today) -> Result<Op, String>,
    ) -> Result<(Op, ledger::Swap), String> {
        let path = self.ledger_path().ok_or("No campaign is open.")?;
        let rules = self.rules_now();
        let changed = !rules.same_definitions(&self.rules);
        let today = &self.today;
        let result = ledger::commit(&path, undone, |ledger| {
            if let Some(why) = &rules.unreadable {
                return Err(why.clone());
            }
            if changed {
                return Err(RULES_CHANGED.into());
            }
            build(&rules, ledger, today)
        });
        let why = match result {
            Ok((swap, ledger, op)) => {
                self.baseline = Some(Some(swap.1.clone()));
                self.ledger = ledger;
                self.unreadable = None;
                self.settle();
                return Ok((op, swap));
            }
            Err(why) => why,
        };
        if changed {
            self.replace_rules(rules);
            self.baseline = None;
        }
        self.read_disk();
        Err(why)
    }

    /// One act on `object`, called `name` when it is refused. An act on a notice needs the campaign
    /// day at the click, `now`, to be the one on screen.
    fn act(
        &mut self,
        (object, name): (String, &str),
        now: Option<Clock<'_>>,
        act: Act<'_>,
    ) -> bool {
        match self.try_act(object, now, act) {
            Ok(()) => true,
            Err(why) => {
                let mut words = view::not_recorded(name, &why);
                if why == RULES_CHANGED {
                    words.push_str(" Try again if the action is still available.");
                }
                self.acts.refuse(words);
                false
            }
        }
    }

    fn try_act(
        &mut self,
        object: String,
        now: Option<Clock<'_>>,
        act: Act<'_>,
    ) -> Result<(), String> {
        let quick = match &act {
            Act::Press { action, .. } => Some((*action).clone()),
            _ => None,
        };
        let seen = self.today.clone();
        if let Some(now) = now {
            self.follow_clock(now);
        }
        let (session, next_id) = (self.played, self.next_id.unwrap_or(Uuid::new_v4));
        let mut notice = None;
        let (op, swap) = self.commit(None, |rules, ledger, today| match (&seen, today) {
            (Today::Day(seen), Today::Day(now)) if seen != now => Err(DAY_CHANGED.into()),
            _ => {
                let (op, due) = act.build(rules, ledger, today, session, next_id)?;
                notice = due;
                Ok(op)
            }
        })?;
        let Op::Append(entries) = op else {
            return Ok(());
        };
        let label = label(&self.rules, &self.ledger, &entries);
        let outcome = view::outcome(&self.rules, &self.ledger, &self.state, &entries);
        let line = head(&entries).and_then(|entry| entry.change()?.instance.clone());
        let title = line.map_or_else(|| label.clone(), |line| format!("{label}: {line}"));
        let made = Rc::new(Made {
            notice,
            id: ResultOrder::step(HasUndo::Now),
            object,
            entries,
            swap,
            session,
            title,
            outcome,
        });
        let step = Rc::new(Press {
            made: made.clone(),
            quick,
        });
        self.presses.retain(|_, press| press.strong_count() > 0);
        self.presses.insert(made.id, Rc::downgrade(&step));
        let mut removed = None;
        let label = step
            .quick
            .as_ref()
            .map_or(label, |action| self.action_name(action));
        let undo = format!("Undo: {label}");
        self.acts.swap_at(
            made.id,
            &made.object,
            made.words(),
            undo,
            Redo::NoWords,
            move |trackers| {
                let press = &step.made;
                if let Err(why) = trackers.swap_entries(&press.entries, &mut removed, Some(press)) {
                    if removed.is_none() {
                        trackers.refused_undo(press, &why);
                        if why == LEDGER_CHANGED {
                            return Err(trackers.changed_press(press));
                        }
                    }
                    return Err(why);
                }
                if removed.is_none() {
                    trackers.show(press);
                } else if let Some(event) = trackers.event_of(press) {
                    let words = format!("“{}” stays on the Timeline.", press.title);
                    trackers.acts.say(event.to_owned(), words);
                }
                Ok(())
            },
        );
        self.show(&made);
        Ok(())
    }

    pub fn shows_press(&self, id: ResultOrder, targets: &[Target]) -> bool {
        self.presses
            .get(&id)
            .and_then(std::rc::Weak::upgrade)
            .is_some_and(|press| targets.iter().any(|target| press.shown_by(target)))
    }

    fn event_of(&self, made: &Rc<Made>) -> Option<&str> {
        self.added.values().find_map(|(press, event, there)| {
            (*there && press.ptr_eq(&Rc::downgrade(made))).then_some(event.as_str())
        })
    }

    /// Redo can bring back an earlier press on the same line. Its offers are its own.
    fn show(&mut self, made: &Rc<Made>) {
        self.made.insert(made.object.clone(), made.clone());
        self.acts.changed(&made.object);
        if let Some(event) = self.event_of(made) {
            self.acts.changed(event.to_owned());
        }
        self.offers(made);
    }

    fn offers(&mut self, made: &Rc<Made>) {
        let added = self.event_of(made).is_some();
        let Some(act) = self.acts.show_result(made.id) else {
            return;
        };
        act.offers.clear();
        made.outcome.follow(act, &due_ids(&self.due_rows));
        if !added {
            let made = made.clone();
            let add = move |trackers: &mut Self| trackers.wants_timeline = Some(made.clone());
            act.offers.push(("Add to Timeline".into(), Rc::new(add)));
        }
    }

    /// When later changes need this press, offer to review what would go with it.
    fn refused_undo(&mut self, made: &Made, why: &str) {
        let Some(act) = self.acts.show_result(made.id) else {
            return;
        };
        act.offers.clear();
        if !why.starts_with("Undo or delete “") {
            return;
        }
        let entries = with_dependents(&self.ledger, &made.entries[0]);
        if entries.is_empty()
            || removal(&self.rules, &self.today, &self.ledger, &entries, false).is_err()
        {
            return;
        }
        let place = history::Place::Result(made.object.clone());
        let id = made.id;
        let ask = move |trackers: &mut Self| {
            // A sync since Undo can change the values, or the entries themselves.
            let review = trackers.deletion(place.clone(), &entries[0]);
            if review.entries == entries {
                trackers.wants_review = Some(Rc::new(review));
            } else {
                if let Some(act) = trackers.acts.show_result(id) {
                    act.offers.clear();
                }
                trackers
                    .acts
                    .refuse("Trackers.md changed. Check the tracker’s history.");
            }
        };
        act.offers.push(("Review delete…".into(), Rc::new(ask)));
    }

    /// The act to add to the Timeline, while no later change touched what it changed.
    pub fn event_to_add(&mut self) -> Option<Rc<Made>> {
        let made = self.wants_timeline.take()?;
        let first = &made.entries[0];
        let held = self.ledger.change(&first.id) == Some(first);
        if !held || touched_later(&self.ledger, &made.entries, true).is_some() {
            let words = "Nothing was added to the Timeline. A later change replaced this one.";
            self.acts.refuse(words);
            return None;
        }
        let act = self.acts.show_result(made.id)?;
        act.offers.retain(|(label, _)| label != "Add to Timeline");
        Some(made)
    }

    pub fn event_added(&mut self, made: Rc<Made>, event: String, ticket: ResultOrder) {
        let press = Rc::downgrade(&made);
        self.added.retain(|_, (old, ..)| !old.ptr_eq(&press));
        self.added.insert(ticket, (press, event, true));
    }

    pub fn shows_event(&self, ticket: ResultOrder) -> bool {
        self.added.contains_key(&ticket)
    }

    /// The Timeline owns the event, even while its press is undone.
    pub fn follow_events(&mut self, there: impl Fn(&str) -> bool) {
        let mut changed = Vec::new();
        self.added.retain(|_, (press, event, was)| {
            let Some(made) = press.upgrade() else {
                self.acts.changed(event.as_str());
                return false;
            };
            if *was != there(event) {
                *was = !*was;
                self.acts.changed(event.as_str());
                if self.acts.of(&made.object).is_some_and(|a| a.id == made.id) {
                    changed.push(made);
                }
            }
            true
        });
        for made in changed {
            self.offers(&made);
        }
    }

    /// An action that asks for an amount opens its field in view `from`. Any other is done now.
    pub fn press_quick(&mut self, action: &ActionRef, from: &AskedIn) {
        let def = self.rules.def(&action.tracker);
        let quick = def.and_then(|def| find_quick(def, action));
        if quick.is_some_and(Quick::asks) {
            self.ask(Asked::Amount(action.clone()), None, from);
        } else {
            let object = view::line_object(&action.tracker, action.line.as_deref());
            let act = Act::Press {
                action,
                asked: None,
            };
            self.act((object, &self.action_name(action)), None, act);
        }
    }

    pub fn ask_value(&mut self, line: TrackerLine, shown: i64, from: &AskedIn) {
        self.ask(Asked::Value(line), Some(shown), from);
    }

    fn ask(&mut self, asked: Asked, original: Option<i64>, from: &AskedIn) {
        self.finish(Finish::Leave);
        let Some(note) = asked.owner(&self.rules) else {
            return;
        };
        self.focus_asking = true;
        self.asking = Some(Asking {
            note,
            asked,
            original,
            status: Field::Current,
            typed: original.map(|n| n.to_string()).unwrap_or_default(),
            state: view::InputState::Editing,
            from: from.clone(),
        });
    }

    pub fn asking(&self, from: &AskedIn) -> Option<&Asking> {
        self.asking.as_ref().filter(|asking| asking.from == *from)
    }

    pub fn take_focus_asking(&mut self, from: &AskedIn) -> bool {
        self.asking(from).is_some() && std::mem::take(&mut self.focus_asking)
    }

    pub fn set_typed(&mut self, from: &AskedIn, words: &str) {
        if let Some(asking) = self.asking.as_mut().filter(|asking| asking.from == *from) {
            asking.update_advice(&mut self.acts, None);
            // A press or Undo can change the count under a refused value. Compare a
            // fresh edit with the count the DM sees when typing. A later sync alone
            // must not turn a different spelling of that count into a write.
            if let Asked::Value(line) = &asking.asked {
                asking.original = Some(self.state.value(
                    &self.rules,
                    &line.tracker,
                    line.line.as_deref(),
                ));
            }
            words.clone_into(&mut asking.typed);
            asking.state = view::InputState::Editing;
        }
    }

    /// Keep the pressed control in place until mouse-up. Replacing the field
    /// or editing again cancels this pending blur.
    pub fn defer_blur(&mut self, from: &AskedIn) {
        if let Some(asking) = self.asking.as_mut()
            && asking.from == *from
            && matches!(asking.state, view::InputState::Editing)
        {
            asking.state = view::InputState::Releasing;
        }
    }

    /// A changed value is an edit. An action still needs Enter. A refused
    /// write waits for an explicit retry, even when the panel closes.
    pub fn blur_asking(&mut self, from: &AskedIn) {
        let Some(asking) = self.asking(from) else {
            return;
        };
        if asking.applies_on_leave() {
            self.end_asking(from, true);
            self.focus_asking = false;
        } else if asking.typed.is_empty() && asking.original.is_none() && asking.warning().is_none()
        {
            self.end_asking(from, false);
        }
    }

    /// Enter applies the number, and keeps the field when nothing was recorded. Escape closes it.
    pub fn end_asking(&mut self, from: &AskedIn, enter: bool) {
        if self.asking(from).is_some() {
            self.finish(if enter { Finish::Enter } else { Finish::Cancel });
        }
    }

    /// Only this function removes a field. A refusal belongs to the field while it is
    /// visible, then to the results. Only Enter retries a refused write.
    fn finish(&mut self, end: Finish<'_>) {
        let Some(mut asking) = self.asking.take() else {
            return;
        };
        self.focus_asking = false;
        asking.update_advice(&mut self.acts, None);
        if matches!(end, Finish::Cancel) {
            return;
        }
        let amount = asking.amount();
        if asking.unchanged(amount) {
            return;
        }
        let enter = matches!(end, Finish::Enter);
        let apply = enter || matches!(end, Finish::Leave) && asking.applies_on_leave();
        let (key, instance) = asking.asked.line();
        let name = match &asking.asked {
            Asked::Value(_) => place_name(&self.rules, key, instance),
            Asked::Amount(action) => self.action_name(action),
        };
        let field = match (&end, amount) {
            (Finish::RuleLost(field, _), _) => *field,
            (_, Some(value)) if apply => {
                let act = match &asking.asked {
                    Asked::Amount(action) => Act::Press {
                        action,
                        asked: amount,
                    },
                    Asked::Value(_) => Act::Set {
                        key,
                        instance,
                        value,
                    },
                };
                let object = view::line_object(key, instance);
                let Err(why) = self.try_act(object, None, act) else {
                    return;
                };
                let field = asking.refresh(&self.rules);
                // A visible amount reports in the results and always waits for Enter.
                asking.state = match &asking.asked {
                    Asked::Amount(_) if field.open() => {
                        view::Refusal::new(&name, &why, field).report(&mut self.acts)
                    }
                    Asked::Value(_) if self.unreadable.is_some() => {
                        view::InputState::LedgerRefused(view::not_recorded(&name, &why))
                    }
                    _ => view::InputState::Refused(view::Refusal::new(&name, &why, field)),
                };
                field
            }
            _ => {
                if apply {
                    asking.state = view::InputState::Invalid;
                }
                Field::Current
            }
        };
        if enter && field.open() {
            self.focus_asking = true;
            self.asking = Some(asking);
            return;
        }
        let mut words = match &asking.state {
            view::InputState::LedgerRefused(reason) => {
                format!(
                    "You entered “{}”. The earlier error was “{reason}”",
                    asking.typed
                )
            }
            view::InputState::Refused(refusal) => refusal.closed(&asking.typed, field),
            _ => {
                let why = match end {
                    Finish::RuleLost(_, why) => why,
                    Finish::SessionChanged if amount.is_some() => "The session in play changed.",
                    _ => "Type a whole number.",
                };
                match (&asking.asked, asking.entered()) {
                    (Asked::Amount(_), Some(typed)) if !field.open() => {
                        format!("“{typed}” was not used for {name}. {why}")
                    }
                    (Asked::Amount(_), _) => return,
                    (Asked::Value(_), Some(typed)) => {
                        format!("“{typed}” was not set for {name}. {why}")
                    }
                    (Asked::Value(_), None) => format!("The value for {name} was empty. {why}"),
                }
            }
        };
        words.push_str(field.next_step(&asking, amount.is_some()));
        self.acts.refuse(words);
    }

    /// Keep the reason for a failed write when the panel that would show it closes.
    pub fn leave_trackers(&mut self) {
        if self.asking(&AskedIn::Trackers).is_some() {
            self.finish(Finish::Leave);
        }
    }

    /// These tiles left the screen: a field open in one of them ends.
    pub fn tiles_hidden(&mut self, left: &dyn Fn(&str, &str) -> bool) {
        if self.asking.as_ref().is_some_and(
            |ask| matches!(&ask.from, AskedIn::Tile { grid, tile } if left(grid, tile)),
        ) {
            self.finish(Finish::Cancel);
        }
    }

    pub fn end(&mut self, drawn: &Notice, act: Act<'_>, now: Clock<'_>) {
        let (object, name) = (view::notice_id(&drawn.id), drawn.name(&self.rules));
        self.act((object, &name), Some(now), act);
    }

    pub fn press_done(&mut self, drawn: &Notice, ticks: &[Tick], now: Clock<'_>) {
        let ticked: Vec<bool> = ticks.iter().map(|tick| self.ticked(tick)).collect();
        let ticked = &ticked;
        self.end(drawn, Act::Done { drawn, ticked }, now);
    }

    /// Roll a notice's table, or take the typed die. A wrong typed die rolls nothing.
    pub fn roll(&mut self, drawn: &Notice, roll: &DueRoll, automatic: bool, now: Clock<'_>) {
        let words = self.typed_roll(&roll.key).trim().to_owned();
        let typed = roll.number(&words);
        if typed.is_none() && (!automatic || !words.is_empty()) {
            return;
        }
        let (_, table, count, _) = &roll.key;
        let object = format!("{} {table} {count}", view::notice_id(&drawn.id));
        let act = Act::Roll {
            drawn,
            table,
            typed,
        };
        if self.act((object, &roll.label), Some(now), act) {
            self.rolls.remove(&roll.key);
        }
    }

    pub fn typed_roll(&self, key: &RollKey) -> &str {
        self.rolls.get(key).map_or("", String::as_str)
    }

    pub fn type_roll(&mut self, key: &RollKey, words: &str) {
        self.rolls.insert(key.clone(), words.to_owned());
    }
}

fn ids(entries: &[Entry]) -> HashSet<&str> {
    entries.iter().map(|entry| entry.id.as_str()).collect()
}

/// What a later entry can build on: the turn of a roll for names or, with `values`, the value of a
/// line.
fn touched(entry: &Entry, values: bool) -> Option<String> {
    match &entry.action {
        Action::Change(at) => {
            values.then(|| view::line_object(&at.tracker, at.instance.as_deref()))
        }
        Action::Notice {
            notice,
            act: NoticeAct::Roll(roll),
        } if roll.name.is_some() => Some(format!("{} {}", view::notice_id(notice), roll.table)),
        Action::Notice { .. } => None,
    }
}

/// The newest entry after `entries` that builds on one of them.
fn touched_later<'a>(ledger: &'a Ledger, entries: &[Entry], values: bool) -> Option<&'a Entry> {
    let own = ids(entries);
    let mine = |entry: &Entry| own.contains(entry.id.as_str());
    let touches: HashSet<_> = entries.iter().filter_map(|e| touched(e, values)).collect();
    let first = ledger.changes.iter().position(mine)?;
    let mut later = ledger.changes[first..].iter().rev();
    later.find(|e| !mine(e) && touched(e, values).is_some_and(|what| touches.contains(&what)))
}

/// Take `entries` out of the ledger, only while it holds them as written, with nothing later that
/// needs them. An Undo also puts their values back, so it needs them as the act left them.
fn removal(
    rules: &Rules,
    today: &Today,
    ledger: &Ledger,
    entries: &[Entry],
    undo: bool,
) -> Result<Op, String> {
    let needs = |later| depends_on(&label(rules, ledger, std::slice::from_ref(later)));
    let held = with_dependents(ledger, &entries[0]);
    if held != entries {
        let own = ids(entries);
        let (mine, others): (Vec<&Entry>, Vec<&Entry>) = held
            .iter()
            .partition(|entry| own.contains(entry.id.as_str()));
        return Err(match others.first() {
            Some(later) if mine.iter().copied().eq(entries) => needs(later),
            _ => LEDGER_CHANGED.into(),
        });
    }
    if let Some(later) = touched_later(ledger, entries, undo) {
        return Err(needs(later));
    }
    checked_op(rules, today, ledger, Op::Remove(held))
}
