//! A member's history and the problems list in the house rule note's reader (F4 of the
//! session-cycle design). Each tracker and each day mark of the note has a folded section with
//! its entries in the ledger's order (a tracker's starts with its start value); a row with
//! another session's stamp has `Delete` in its menu. `Delete` takes the entry out of
//! `Trackers.md` through `commit`, with the others of its press and the entries of each notice
//! it raised, as Undo does, and it has one Undo, as the Timeline's removal has. The rows and the
//! problems are worked out when the ledger or the definitions change, never per frame. The GPUI
//! reader draws them (`gui::pages::trackers::history`).
use super::{
    ChangeLookup, NoticeRef, Rules, State, Today, Trackers, Unrecorded, label, ledger, orphaned,
    place_name, result_words, with_dependents,
};
use crate::design::outcome::{FaultMessage, Messages, Said, Sentence, UndoStep, Verb};
use crate::design::{self};
use ledger::{Action, Delta, Entry, Ledger, Op, Placed};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

/// One row of a member's history: the entry as the file held it, its words, and the value it
/// left.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    note: Uuid,
    pub entry: Entry,
    pub words: String,
    pub value: Option<i64>,
}

/// One deletion and the original position of each entry, for Undo.
#[derive(Clone, Debug, PartialEq)]
pub struct Removed {
    /// The house rule note whose reader the DM acted in.
    pub note: Uuid,
    placed: Placed,
    pub words: String,
    /// What its Undo names: the clicked entry's act (`Undo delete Take seal: Keyring +1`).
    name: String,
    /// The campaign it was made in: its owner in the store.
    owner: HistoryOwner,
}

/// A deletion is owned by its campaign and the first entry of the removed press.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryOwner(std::path::PathBuf, String);

crate::design::results::result_scope!(HistoryOwner, 0: std::path::Path);

impl crate::design::results::Kept for Removed {
    type Owner = HistoryOwner;
    // An Undo that found its entries changed or gone on disk ends it.
    // A read of the ledger keeps it: its Undo checks the entries when pressed.
    // Its Undo puts the entries back; it leaves only when that works.
    const ENDS: crate::design::results::Ends =
        crate::design::results::Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> HistoryOwner {
        self.owner.clone()
    }
}

/// All history labels and the preview of related changes use one lookup
/// per entry instead of walking back through the ledger for each notice.
pub(super) struct Changes<'a>(HashMap<&'a str, &'a Entry>);

#[cfg(feature = "test-support")]
thread_local! {
    pub static VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn visit() {
    #[cfg(feature = "test-support")]
    VISITS.set(VISITS.get() + 1);
}

impl<'a> Changes<'a> {
    pub(super) fn new(ledger: &'a Ledger) -> Self {
        Self(
            ledger
                .changes
                .iter()
                .map(|entry| {
                    visit();
                    (entry.id.as_str(), entry)
                })
                .collect(),
        )
    }
}

impl ChangeLookup for Changes<'_> {
    fn change(&self, id: &str) -> Option<&Entry> {
        visit();
        self.0.get(id).copied()
    }
}

/// Each member's history, by key, in the ledger's order: a tracker's changes, and the rolls and
/// ends of its notices; a day mark's rolls and ends.
pub fn rows(rules: &Rules, ledger: &Ledger, state: &State) -> HashMap<String, Vec<Row>> {
    let mut rows: HashMap<String, Vec<Row>> = HashMap::new();
    let changes = Changes::new(ledger);
    let notes: HashMap<_, _> = rules
        .trackers
        .iter()
        .filter(|t| t.def.is_ok())
        .map(|t| (&t.key, t.note))
        .chain(
            rules
                .day_marks
                .iter()
                .filter(|m| m.def.is_ok())
                .map(|m| (&m.key, m.note)),
        )
        .collect();
    for entry in &ledger.changes {
        visit();
        let one = std::slice::from_ref(entry);
        let (key, words) = match &entry.action {
            Action::Change(change) => {
                let place = change
                    .instance
                    .as_ref()
                    .map_or(String::new(), |name| format!("{name} "));
                let label = label(rules, &changes, one);
                (
                    &change.tracker,
                    format!("{label}: {place}{}", amount(change.amount)),
                )
            }
            Action::Notice { notice, .. } => {
                let key = match notice {
                    NoticeRef::Value { change, .. } => {
                        let Some(raised) = changes.change(change).and_then(Entry::change) else {
                            continue;
                        };
                        &raised.tracker
                    }
                    NoticeRef::Day { mark, .. } => mark,
                };
                (key, result_words(rules, &changes, state, one).to_string())
            }
        };
        let Some(&note) = notes.get(key) else {
            continue;
        };
        rows.entry(key.clone()).or_default().push(Row {
            note,
            entry: entry.clone(),
            words,
            value: state.value_after(&entry.id),
        });
    }
    rows
}

/// A change's amount as a row says it: `+1`, `-2` or `set to 4`.
fn amount(delta: Delta) -> String {
    match delta {
        Delta::Set { set, .. } => format!("set to {set}"),
        Delta::Add { add } => crate::design::signed(i64::from(add)),
    }
}

/// What a `Delete` names for one press: its label with each line it changed and by how much
/// (`Take seal: Keyring +1`, the tracker's name for a tracker without lines), so the result says
/// which of two rows with one label went. A notice's press is its label (`Bell done`).
fn removed_words(rules: &Rules, ledger: &impl ChangeLookup, press: &[Entry]) -> String {
    let name = label(rules, ledger, press);
    let changes: Vec<String> = press
        .iter()
        .filter_map(Entry::change)
        .filter_map(|entry| {
            let line = match &entry.instance {
                Some(line) => line.clone(),
                None => rules.def(&entry.tracker).map(|def| def.name.clone())?,
            };
            Some(format!("{line} {}", amount(entry.amount)))
        })
        .collect();
    if changes.is_empty() {
        name
    } else {
        format!("{name}: {}", changes.join(", "))
    }
}

/// Use a member's display name even when its definition does not parse.
pub fn member_problem(rules: &Rules, note: Uuid, key: &str, error: &str) -> (String, bool, String) {
    let (name, pin) = rules
        .member_names
        .get(&(note, key.to_owned()))
        .cloned()
        .unwrap_or_else(|| (key.to_owned(), false));
    let words = format!("{name}: {error}");
    (name, pin, words)
}

/// The problems list, each with the note it belongs to: a note in play that cannot be used, a
/// member that cannot be used, a ledger row that counts for nothing, and a value below its `min`
/// (an edit in Obsidian can force one; Splat changes nothing).
pub fn problems(rules: &Rules, state: &State) -> Vec<(Option<Uuid>, String)> {
    let mut out = rules.problems.clone();
    for key in &state.too_many_days {
        out.push((
            None,
            crate::sentence!("{} has more than 30,000 days due.", rules.day_title(key))
                .then(crate::sentence!(
                    "Check the lengths in Timeline.md and the day mark."
                ))
                .to_string(),
        ));
    }
    for tracker in &rules.trackers {
        if let Err(error) = &tracker.def {
            out.push((
                Some(tracker.note),
                member_problem(rules, tracker.note, &tracker.key, error).2,
            ));
        }
    }
    for mark in &rules.day_marks {
        if let Err(error) = &mark.def {
            out.push((
                Some(mark.note),
                member_problem(rules, mark.note, &mark.key, error).2,
            ));
        }
    }
    for ((key, line), count) in &state.missing_lines {
        let note = rules
            .trackers
            .iter()
            .find(|tracker| tracker.key == *key)
            .map(|t| t.note);
        let place = place_name(rules, key, line.as_deref());
        let missing = if line.is_some() {
            "no longer has this name"
        } else {
            "now needs a name"
        };
        out.push((
            note,
            format!(
                "{place} {missing}. Splat did not count {} in {}.",
                design::count(*count, "entry", "entries"),
                ledger::FILE
            ),
        ));
    }
    for id in &state.overflowed {
        out.push((
            None,
            crate::sentence!(
                "The change {id} in {} would put the value out of range.",
                ledger::FILE
            )
            .then(crate::sentence!("Splat did not count it."))
            .to_string(),
        ));
    }
    for (key, count) in &state.unknown {
        let (names, are) = if *count == 1 {
            ("names", "It is")
        } else {
            ("name", "They are")
        };
        out.push((
            None,
            crate::sentence!(
                "{} in {} {names} {key}, which no house rule note in play has.",
                design::count(*count, "entry", "entries"),
                ledger::FILE
            )
            .then(crate::sentence!("{} not counted.", are))
            .to_string(),
        ));
    }
    for tracker in &rules.trackers {
        let Ok(def) = &tracker.def else { continue };
        let Some(min) = def.min else { continue };
        for instance in def.instances() {
            let value = state.value(rules, &tracker.key, instance);
            if value < min {
                out.push((
                    Some(tracker.note),
                    crate::sentence!(
                        "{} is {value}, below its min of {min}.",
                        place_name(rules, &tracker.key, instance)
                    )
                    .to_string(),
                ));
            }
        }
    }
    out
}

/// Is this note in play? It defines a member, or it is in play and its file cannot be used: then
/// its reader keeps its problem and the words of a click that wrote nothing. A note turned off
/// is neither.
pub fn in_play(rules: &Rules, note: Uuid) -> bool {
    rules.trackers.iter().any(|t| t.note == note)
        || rules.day_marks.iter().any(|m| m.note == note)
        || rules.problems.iter().any(|(owner, _)| *owner == Some(note))
}

/// What one Delete will take. The command checks these exact entries again on disk.
#[derive(PartialEq)]
pub struct Deletion {
    owner: HistoryOwner,
    note: Uuid,
    played: Option<Uuid>,
    review_subject: Option<String>,
    pub label: String,
    pub detail: String,
    drawn: Entry,
    entries: Vec<Entry>,
}

#[cfg(feature = "test-support")]
impl Trackers {
    /// Ledger tests can exercise grouped removals independently of the session menu.
    pub fn test_deletion(&self, note: Uuid, drawn: &Entry) -> Deletion {
        self.preview(note, drawn).unwrap()
    }

    pub fn remove(&mut self, note: Uuid, drawn: &Entry) {
        self.remove_entries(&self.test_deletion(note, drawn));
    }
}

impl Trackers {
    /// An unstamped change is not part of an active session. Its menu can
    /// preview a deletion even if a newer change is first in the Undo order.
    fn played_entry(&self, entry: &Entry) -> bool {
        self.played.is_some() && entry.session == self.played
    }

    /// Work this out for the open menu only, once per ledger revision.
    pub fn deletion(&self, row: &Row) -> Option<Deletion> {
        if self.played_entry(&row.entry) {
            return None;
        }
        self.preview(row.note, &row.entry)
    }

    fn preview(&self, note: Uuid, drawn: &Entry) -> Option<Deletion> {
        let entries = with_dependents(&self.ledger, drawn);
        let press: Vec<_> = entries
            .iter()
            .filter(|entry| entry.same_press(drawn))
            .cloned()
            .collect();
        let subject = removed_words(&self.rules, &self.ledger, &press);
        let related = entries.len() - press.len();
        let (detail, review_subject) = if related == 0 {
            (subject, None)
        } else {
            let count = design::count(related, "related entry", "related entries");
            (format!("{subject} and {count}"), Some(subject))
        };
        let label = if entries.len() == 1 {
            "Delete tracker change".to_owned()
        } else {
            format!("Delete {} tracker changes", entries.len())
        };
        Some(Deletion {
            owner: HistoryOwner(
                self.campaign.as_ref()?.path.clone(),
                press.first()?.id.clone(),
            ),
            played: self.played,
            review_subject,
            note,
            label,
            detail,
            entries,
            drawn: drawn.clone(),
        })
    }
}

impl Deletion {
    pub fn has_related(&self) -> bool {
        self.review_subject.is_some()
    }
}

impl Trackers {
    pub fn deletion_review(
        &self,
        shown: &Deletion,
        number: impl FnMut(Uuid) -> Option<u32>,
    ) -> Sentence {
        let subject = shown.review_subject.as_ref().unwrap_or(&shown.detail);
        self.related_changes(
            crate::sentence!("Deleting “{}” also removes these changes.", subject),
            shown
                .entries
                .iter()
                .filter(|entry| !entry.same_press(&shown.drawn)),
            number,
        )
    }
}

/// The entries that `Delete` takes for the entry the DM clicked, as the file holds them now,
/// with each one's place for its Undo, and the result's words.
fn removal(
    rules: &Rules,
    today: &Today,
    ledger: &Ledger,
    shown: &Deletion,
) -> Result<(Placed, String, String), super::Refused> {
    let drawn = &shown.drawn;
    use super::{Part, Refused};
    let at = ledger
        .position_as_read(drawn, Part::Entry)?
        .ok_or(Refused::Gone(Part::Entry))?;
    let found = &ledger.changes[at];
    let target = with_dependents(ledger, found);
    if target != shown.entries {
        return Err(Refused::LedgerChanged);
    }
    let next = ledger.apply(&Op::Remove(target.clone()))?;
    // A later change can cross a mark only because of this entry's value.
    if let Some(name) = orphaned(rules, today, ledger, &next) {
        return Err(Refused::DependsOn(name));
    }
    let changes = Changes::new(ledger);
    let mut by_press = HashMap::<_, Vec<Entry>>::new();
    let mut order = Vec::new();
    let press_key = |entry: &Entry| {
        (
            entry.press.is_some(),
            entry.press.as_ref().unwrap_or(&entry.id).clone(),
        )
    };
    let first = press_key(found);
    order.push(first.clone());
    for entry in &target {
        let key = press_key(entry);
        if key != first && !by_press.contains_key(&key) {
            order.push(key.clone());
        }
        by_press.entry(key).or_default().push(entry.clone());
    }
    let taken: HashSet<_> = target.iter().map(|entry| &entry.id).collect();
    let placed = ledger
        .changes
        .iter()
        .enumerate()
        .filter(|(_, entry)| taken.contains(&entry.id))
        .map(|(at, entry)| {
            (
                at.checked_sub(1).map(|i| ledger.changes[i].clone()),
                entry.clone(),
            )
        })
        .collect();
    let mut seen = HashSet::new();
    let mut names: Vec<_> = order
        .iter()
        .map(|key| removed_words(rules, &changes, &by_press[key]))
        .filter(|name| seen.insert(name.clone()))
        .collect();
    let mut words = crate::sentence!("Deleted “{}”.", names[0]);
    if names.len() > 1 {
        words = words.then(crate::sentence!("With it: {}.", names[1..].join("; ")));
    }
    // A notice that the removal takes off the Due list says so, as an act's fall does
    // (`result_words`): the DM sees Due go down and reads why.
    for name in ended_notices(rules, today, ledger, &next) {
        words = words.then(crate::sentence!("{} is no longer due.", name));
    }
    Ok((placed, words.to_string(), names.swap_remove(0)))
}

/// The names of the notices due with `ledger` that are not due with `next`, oldest first. A
/// notice at a value stays due when the same tracker and instance are still at or past its
/// mark, whichever change raises it now (removing the first of two seals leaves the first seal
/// due, raised by the second). A day mark's open days share one row, named by its oldest day:
/// each of its days that is no longer open is named, and a day that opens again ends nothing.
fn ended_notices(rules: &Rules, today: &Today, ledger: &Ledger, next: &Ledger) -> Vec<String> {
    let (before, after) = (
        super::replay(rules, ledger, today),
        super::replay(rules, next, today),
    );
    let mut days = HashSet::new();
    let mut values = HashSet::new();
    for notice in &after.due {
        match &notice.id {
            NoticeRef::Day { mark, .. } => days.extend(notice.days.iter().map(|day| (mark, *day))),
            NoticeRef::Value { at, .. } => {
                values.insert((&notice.key, &notice.instance, *at));
            }
        }
    }
    let mut ended = Vec::new();
    for notice in &before.due {
        match &notice.id {
            NoticeRef::Day { mark, .. } => {
                for day in &notice.days {
                    if !days.contains(&(mark, *day)) {
                        ended.push(super::day_name(rules, mark, *day));
                    }
                }
            }
            NoticeRef::Value { at, .. } => {
                if !values.contains(&(&notice.key, &notice.instance, *at)) {
                    ended.push(notice.name(rules));
                }
            }
        }
    }
    ended
}

impl Trackers {
    /// The menu can outlive a session or campaign switch. A change in the played session
    /// belongs to Undo in Trackers, even when a menu used to allow Delete.
    pub fn remove_shown(&mut self, shown: &Deletion) {
        if self
            .campaign
            .as_ref()
            .is_none_or(|campaign| campaign.path != shown.owner.0)
            || self.played_entry(&shown.drawn)
            || (shown.has_related() && self.played != shown.played)
        {
            return;
        }
        self.remove_entries(shown);
    }

    fn remove_entries(&mut self, shown: &Deletion) {
        let note = shown.note;
        let drawn = &shown.drawn;
        let today = self.today.clone();
        let mut made = None;
        // What the act was, for its refusal: the entry by its row's label, from `Trackers.md`.
        let failed = crate::design::results::FailedAct::NotDeleted {
            what: entry_thing(&label(
                &self.rules,
                &self.ledger,
                std::slice::from_ref(drawn),
            )),
            from: super::named(ledger::FILE),
        };
        let done = self.commit(failed, |rules, ledger| {
            let (placed, words, name) = removal(rules, &today, ledger, shown)?;
            let op = Op::Remove(placed.iter().map(|(_, entry)| entry.clone()).collect());
            made = Some((placed, words, name));
            Ok(op)
        });
        match done {
            Ok(()) => {
                if let Some((placed, words, name)) = made {
                    self.removed.record(Removed {
                        note,
                        placed,
                        words,
                        name,
                        owner: shown.owner.clone(),
                    });
                }
            }
            Err(Some(reason)) => self.history_reason = Some((note, reason)),
            Err(None) => {}
        }
    }

    /// `Undo delete`: the entries go back where they were. When one of them, or the entry
    /// before it, changed or is gone on disk, it writes nothing, says so, and the Undo ends.
    /// When a notice raised since needs the entries to stay out, it writes nothing and names it.
    /// `ticket` is the press's: a Remove replaced since its line was drawn does nothing.
    pub fn undo_remove(&mut self, ticket: Option<crate::design::results::Ticket>) {
        let Some(ticket) = ticket else {
            return;
        };
        let Some(removed) = self
            .removed
            .get_by(&ticket)
            .filter(|shown| {
                self.campaign.as_ref().is_some_and(|campaign| {
                    campaign.path == shown.value().owner.0
                        && in_play(&self.rules, shown.value().note)
                })
            })
            .map(|shown| shown.value().clone())
        else {
            return;
        };
        let today = self.today.clone();
        let mut stale = false;
        let failed = crate::design::results::FailedAct::NotPutBack {
            what: entry_thing(&removed.name),
            into: super::named(ledger::FILE),
        };
        let done = self.commit(failed, |rules, ledger| {
            super::restore_op(rules, &today, ledger, removed.placed.clone()).map_err(
                |why| match why {
                    super::RestoreFault::Stale(cause) => {
                        stale = true;
                        cause
                    }
                    super::RestoreFault::Dependent(name) => super::Refused::DependsOn(name),
                },
            )
        });
        match done {
            Ok(()) => {
                let _ = self.removed.undo(&ticket, &removed.owner.0).take();
            }
            Err(Some(reason)) => {
                if stale {
                    self.removed.owner_changed(&removed.owner);
                }
                self.history_reason = Some((removed.note, reason));
            }
            Err(None) => {}
        }
    }

    pub(super) fn removed_positions(
        &self,
        note: Uuid,
    ) -> std::sync::Arc<Vec<crate::design::results::Position>> {
        let Some(campaign) = &self.campaign else {
            return Default::default();
        };
        self.removed_rows.get(
            self.removed.revision(),
            (campaign.path.clone(), note),
            || {
                self.removed
                    .positions(campaign.path.as_path())
                    .filter_map(|(at, shown)| (shown.value().note == note).then_some(at))
                    .collect()
            },
        )
    }

    /// A member's history, by its key: its rows in the ledger's order (none while it has none).
    pub fn history_rows(&self, key: &str) -> &[Row] {
        self.history.get(key).map_or(&[][..], Vec::as_slice)
    }
}

impl Removed {
    /// What its Undo names, and the name a refused Undo gives the entry.
    pub fn name(&self) -> String {
        self.name.clone()
    }
}

/// A history entry as a refusal names it: `entry “Take seal”`.
fn entry_thing(label: &str) -> crate::design::results::Thing {
    crate::design::results::Thing::new(crate::design::results::Kind::Entry, super::named(label))
}

fn history_fault(trackers: &Trackers, note: Uuid) -> Option<&Unrecorded> {
    let (owner, reason) = trackers.history_reason.as_ref()?;
    (*owner == note).then_some(reason)
}

#[cfg(feature = "test-support")]
pub struct FooterLine {
    pub words: String,
}

#[cfg(feature = "test-support")]
pub fn footer_lines(trackers: &Trackers, note: Uuid) -> Vec<FooterLine> {
    if !in_play(&trackers.rules, note) {
        return Vec::new();
    }
    let fault = history_fault(trackers, note).map(|reason| match reason {
        Unrecorded::Refused(refusal) => refusal.words().to_string(),
        Unrecorded::NotSaved(error) => super::view::not_saved(error).to_string(),
    });
    let positions = trackers.removed_positions(note);
    let removed = positions
        .iter()
        .filter_map(|&at| trackers.removed.at_position(at));
    fault
        .into_iter()
        .chain(removed.map(|shown| shown.value().words.clone()))
        .map(|words| FooterLine { words })
        .collect()
}

/// The reader's footer messages of the history of `note` (`footer_lines`), typed. The last
/// Remove is a kept line of its store (M0567, M0569): its Undo's press carries the store's
/// ticket, so it reaches only the Remove its line showed.
pub fn footer<'f, A: Clone + 'static>(
    trackers: &Trackers,
    note: Uuid,
    frame: &'f crate::design::outcome::PaneFrame,
    messages: &mut Messages<'f, A>,
    said: fn(&str) -> Sentence,
    undo: A,
) {
    if !in_play(&trackers.rules, note) {
        return;
    }
    if let Some(reason) = history_fault(trackers, note) {
        match reason {
            Unrecorded::Refused(refusal) => {
                messages.outcome(FaultMessage::new(&super::TrackerFault::Refused(
                    refusal.clone(),
                )));
            }
            Unrecorded::NotSaved(error) => {
                messages.outcome(FaultMessage::new(&NotSaved(super::view::not_saved(error))));
            }
        }
    }
    for shown in trackers
        .removed
        .visible(frame, &trackers.removed_positions(note))
    {
        let line = shown.outcome(frame, |removed| {
            Said::new(said(&removed.words))
                .undo(UndoStep::of(Verb::Delete, removed.name.clone()).pressed_as(undo.clone()))
                .into()
        });
        messages.kept(line);
    }
}

/// A failed save of the history, in the words `view::not_saved` gives it.
struct NotSaved(crate::design::outcome::Sentence);

impl crate::design::outcome::Fault for NotSaved {
    fn severity(&self) -> crate::design::outcome::Severity {
        crate::design::outcome::Severity::NotSaved
    }
    fn cause(&self) -> crate::design::outcome::Sentence {
        self.0.clone()
    }
}

/// `Start: 0`, or each name's start value.
pub fn start_words(def: &super::Definition) -> String {
    match &def.start {
        super::Start::Value(value) => format!("Start: {value}"),
        super::Start::Per(_) => {
            let each: Vec<String> = def
                .instances()
                .into_iter()
                .map(|name| format!("{} {}", name.unwrap_or_default(), def.start(name)))
                .collect();
            format!("Start: {}", each.join(", "))
        }
    }
}

/// Why `Delete` is off on a row of the session being played: its own Undo takes it back.
pub const REMOVE_PLAYED: &str = "Use Undo in Trackers for a change of this session.";
