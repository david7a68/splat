//! The Trackers view's words and acts: the Due rows' parts, each tracker line's words, the footer's
//! messages and the acts a press asks for. The GPUI page (`gui::pages::trackers`) lays them out
//! and draws them; every press is one act, which the shell applies.
use super::{
    NewestAct, Rules, Says, State, TrackerFault, Trackers, Unrecorded, ledger::Entry,
    ledger::NoticeRef,
};
use crate::design::outcome::PaneFrame;
use crate::design::outcome::{
    Choice, Fault, FaultMessage, KeptOutcome, MessageChoice, Messages, Said, Sentence, UndoStep,
    Verb,
};
use std::collections::HashSet;
use std::sync::Arc;

/// What the views keep between frames: a typed amount, the DM's unticked proposals, and which
/// quick action the newest act was pressed on.
#[derive(Default)]
pub(crate) struct ViewState {
    /// The one number field open in any view: an action's amount or a line's value.
    asking: Option<Asking>,
    rolls: std::collections::HashMap<RollTarget, String>,
    /// An interrupted tile command has no focus and accepts no field events.
    parked: Vec<Asking>,
    focus_asking: bool,
    /// The quick action of the newest act, by the entries that act made: it reads as
    /// nothing once the newest act is another (`Trackers::newest_on`).
    last_press: Option<(Arc<[Entry]>, super::ActionRef)>,
    last_result_view: Option<(Arc<[Entry]>, AskedIn)>,
    /// Proposed changes the DM unticked, by notice and the change's own key. Ticked is the
    /// default.
    unticked: HashSet<Tick>,
    /// Resolved choices are no longer drafts. Keep them for Undo in this campaign.
    resolved: HashSet<Tick>,
    // A previous app session did not save the ticks it retired. Reopen those
    // notices with no proposals selected until the DM chooses again.
    resolutions: std::collections::HashMap<NoticeRef, Resolution>,
    pub(super) review: Option<Sentence>,
    /// The act pressed in this frame, with the view it was pressed in and its owner at the press
    /// ([`Asker`]). The shell applies it after Lookup drew, once it has read the day count again,
    /// so an act uses the day at the click; why it recorded nothing goes to that view alone
    /// (`reason`).
    pressed: Option<(Act, Asker)>,
    /// Every quick action, worked out once for each revision of the trackers
    /// (`Trackers::quick_actions`).
    quick:
        std::cell::RefCell<Option<(crate::design::memo::Revision, std::sync::Arc<[QuickAction]>)>>,
}

/// The view an act was pressed in, and an amount field opened in: the Trackers view (in Lookup's
/// panel or in the Lookup tile: one view, drawn in one place), or a DM screen tile by its grid
/// and tile ids. Every press names it where the DM pressed. Only that view draws the field,
/// gives it the keyboard and closes it on blur, and only that view shows why its act recorded
/// nothing (`reason`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AskedIn {
    Trackers,
    Tile { grid: String, tile: String },
}

/// What a press carries from the DM's event to its write: the view it was pressed in, and its
/// owner, the campaign and the session played at that event. It is made when the DM presses
/// (`Trackers::press_in_view`) or when an amount field opens (`Trackers::ask`), never at the
/// write: the write takes the session it records under from it alone, and records nothing when
/// it is no longer the one played (`Cause::SessionChanged`), so a press for one session never
/// lands in another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asker {
    pub(super) from: AskedIn,
    pub(super) owner: Option<super::Played>,
}

impl Asker {
    /// The view it was pressed in.
    pub fn view(&self) -> &AskedIn {
        &self.from
    }
}

/// The number field open: what it asks for ([`Asked`]), the words typed so far, and its view
/// and owner from its opening ([`Asker`]). Enter presses that act, so the write finds the action
/// or the line again and refuses one that changed since, or one for a session no longer played.
struct Asking {
    asked: Asked,
    typed: String,
    original: String,
    invalid: bool,
    asker: Asker,
}

/// What the one number field asks for: an action's amount, by the action's reference
/// (`ActionRef`, never its place), or a tracker line's new value (`Set value`). One field, so
/// two can never be open at once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    Amount(super::ActionRef),
    Value(TrackerLine),
}

impl Asked {
    /// The action whose amount it asks for, if it asks for one.
    pub fn amount(&self) -> Option<&super::ActionRef> {
        match self {
            Self::Amount(action) => Some(action),
            Self::Value(_) => None,
        }
    }
}

/// One line of a tracker, by its key and the `per` name of the line (none for a tracker
/// without `per`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackerLine {
    pub tracker: String,
    pub line: Option<String>,
}

/// The number field as its own view draws it (`Trackers::asking`).
#[derive(Clone, Copy)]
pub struct AskingView<'a> {
    pub asked: &'a Asked,
    pub typed: &'a str,
    /// Enter could not read these words. The next edit clears the hint.
    pub invalid: bool,
}

enum Resolution {
    Recorded(String),
    ChooseAgain,
}

impl ViewState {
    /// Only successful ledger writes can make a resolution ours, or undo it.
    pub(super) fn recorded(&mut self, op: &super::Op) {
        let (entries, removing) = match op {
            super::Op::Append(entries) => (entries, false),
            super::Op::Remove(entries) => (entries, true),
            super::Op::Restore(_) => return,
        };
        for entry in entries.iter().filter(|e| e.done || e.dismissed) {
            let Some(id) = &entry.notice else { continue };
            if !removing {
                self.resolutions
                    .insert(id.clone(), Resolution::Recorded(entry.id.clone()));
            } else if !matches!(self.resolutions.get(id), Some(Resolution::Recorded(own)) if *own == entry.id)
            {
                self.resolutions.insert(id.clone(), Resolution::ChooseAgain);
            }
        }
    }

    fn needs_choice(&self, id: &NoticeRef) -> bool {
        matches!(self.resolutions.get(id), Some(Resolution::ChooseAgain))
    }

    pub(super) fn reopen(&mut self, rules: &Rules, notice: &super::Notice) {
        if self.needs_choice(&notice.id)
            && let Some(mark) = super::mark_of(rules, notice)
        {
            self.unticked.extend(
                change_keys(notice, mark)
                    .into_iter()
                    .map(|key| (notice.id.clone(), key)),
            );
        }
    }

    /// Only a recorded resolution closes a draft. Reopening its notice restores the
    /// same choices, including after Undo of a grouped dismissal or a history edit.
    pub(super) fn follow_resolutions(&mut self, ledger: &super::Ledger) {
        if self.unticked.is_empty() && self.resolved.is_empty() {
            return;
        }
        let ended: HashSet<_> = ledger
            .changes
            .iter()
            .filter(|change| change.done || change.dismissed)
            .filter_map(|change| change.notice.as_ref())
            .collect();
        (self.resolved, self.unticked) = self
            .unticked
            .drain()
            .chain(self.resolved.drain())
            .partition(|(notice, _)| ended.contains(notice));
    }

    /// The amount field again for `asker`, with the number typed for an act that recorded
    /// nothing.
    pub(super) fn ask_again(&mut self, asked: Asked, amount: i64, asker: Asker) {
        self.start_asking(asked, amount.to_string(), asker)
            .original
            .clear();
    }

    fn start_asking(&mut self, asked: Asked, typed: String, asker: Asker) -> &mut Asking {
        self.focus_asking = true;
        self.asking.insert(Asking {
            asked,
            original: typed.clone(),
            typed,
            invalid: false,
            asker,
        })
    }

    /// The words in the amount field, while it is open.
    #[cfg(feature = "test-support")]
    pub(super) fn typed(&self) -> Option<&str> {
        self.asking.as_ref().map(|asking| asking.typed.as_str())
    }
}

/// A proposed change of a Due row, by its notice and its own key (`ChangeKey`).
pub type Tick = (NoticeRef, ChangeKey);

/// A mark's change by its own identity, not its place in the mark (Astra's P2 on PR 897): the
/// tracker it changes, its line, what it does there (its `add` and `set`), and which of the
/// mark's changes that are the same in all of these it is (Astra's P2 on PR 904). A change that
/// leaves the mark before it moves no other change's key, also on the same line: its check box
/// keeps its id (and its focus), and the DM's untick stays with its change.
pub type ChangeKey = (String, Option<String>, String, usize);

/// Each change's key, in the mark's order (`ChangeKey`).
fn change_keys(notice: &super::Notice, mark: Says<'_>) -> Vec<ChangeKey> {
    let mut keys: Vec<ChangeKey> = Vec::with_capacity(mark.changes.len());
    for change in mark.changes {
        let tracker = change.tracker.clone().unwrap_or_else(|| notice.key.clone());
        let instance = change.instance.clone();
        let does = format!("{:?} {:?}", change.add, change.set);
        let nth = keys
            .iter()
            .filter(|(t, i, d, _)| *t == tracker && *i == instance && *d == does)
            .count();
        keys.push((tracker, instance, does, nth));
    }
    keys
}

/// The empty state's route to the switches of the house rules in play.
pub const RULES_ROUTE: &str = "Campaign → Rules and runs";

/// The button that makes a house rule note with an example tracker and puts it in play.
pub const MAKE_HOUSE_RULE: &str = "Make a house rule note";

/// The next step toward a tracker on screen when no house rule note is in play: the one answer
/// for the Trackers empty state and for Rules and runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HouseRuleStep {
    /// The campaign has no house rule note: make one.
    MakeNote,
    /// The campaign has house rule notes, and none is in play: turn one on.
    TurnOn,
}

impl HouseRuleStep {
    /// The empty state's title and words for this step.
    pub fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::MakeNote => (
                "No house rule notes yet",
                "A house rule note holds trackers, such as renown or a countdown. Make one with an example tracker to start.",
            ),
            Self::TurnOn => (
                "No house rules in play",
                "Turn one on to see its trackers here.",
            ),
        }
    }
}

/// The next step for a campaign with `notes` house rule notes (`None`: its settings are not
/// read yet, and the step that needs no list is to turn one on).
pub fn house_rule_step(notes: Option<usize>) -> HouseRuleStep {
    match notes {
        Some(0) => HouseRuleStep::MakeNote,
        _ => HouseRuleStep::TurnOn,
    }
}

/// The Due list's words after the Timeline's own, while the day count is not known.
pub(crate) const DAY_MARKS_WAIT: Sentence =
    crate::sentence!("No day mark shows until the Timeline is read.");

/// One act the DM asked for in this frame.
#[derive(Clone)]
pub enum Act {
    /// A quick action by its reference: the write finds it again (`find_quick`), with the
    /// amount typed in its view's field. An act with an amount that records nothing opens the
    /// field there again, with the number.
    Press {
        action: super::ActionRef,
        amount: Option<i64>,
    },
    /// The value typed for a line. One that records nothing opens the field there again, with
    /// the number.
    SetValue(TrackerLine, i64),
    Roll(super::Notice, RollTarget, Option<i64>),
    Done(super::Notice, Vec<bool>),
    Dismiss(super::Notice),
    DismissAll(super::Notice),
    Undo(Vec<Entry>),
    /// The exact set the press's ticket named, even when dispatch waits a frame.
    UndoSet(super::SetKept),
    AddToTimeline(String, String, String),
    UndoAdd(String, String),
    ReadAgain,
}

impl Trackers {
    /// Does a typed amount of view `from` hold Escape? Then Escape ends the amount, not Lookup.
    pub fn takes_escape(&self, from: &AskedIn) -> bool {
        self.view
            .asking
            .as_ref()
            .is_some_and(|asking| asking.asker.from == *from)
    }

    /// Is an amount field open in any view? Then no tile's digit presses an action.
    pub fn asking_open(&self) -> bool {
        self.view.asking.is_some()
    }

    /// A shortcut can return to a hidden field without submitting the amount.
    pub fn resume_asking(&mut self) {
        self.view.focus_asking = self.asking_open();
    }

    /// Was an act pressed in the view this frame?
    pub fn pressed(&self) -> bool {
        self.view.pressed.is_some()
    }

    /// Apply the act pressed in a view. The shell calls it after `follow_clock`, so an act
    /// on a day notice reads the day count's one answer, also when it is not known.
    pub fn apply_pressed(&mut self) {
        if let Some((act, asker)) = self.view.pressed.take() {
            apply(self, act, asker);
        }
    }

    /// An act pressed by `asker` (its view and the owner the view was drawn for): the shell
    /// applies it (`apply_pressed`) after it has read the day count again.
    pub fn press_in_view(&mut self, act: Act, asker: Asker) {
        self.view.pressed = Some((act, asker));
    }

    /// The amount field, to the view it is open in (`from`) and to no other.
    pub fn asking(&self, from: &AskedIn) -> Option<AskingView<'_>> {
        self.view
            .asking
            .as_ref()
            .filter(|asking| asking.asker.from == *from)
            .map(|asking| AskingView {
                asked: &asking.asked,
                typed: &asking.typed,
                invalid: asking.invalid,
            })
    }

    /// An action that asks for an amount was pressed by `asker`: its field opens in its place in
    /// that view, with focus, and keeps the owner it opened for ([`Asker`]).
    fn ask(&mut self, action: super::ActionRef, asker: Asker) {
        self.view
            .start_asking(Asked::Amount(action), String::new(), asker);
    }

    /// The DM pressed a line's value in view `asker`: its field opens there with the value
    /// shown now, selected for typing, and with focus. Enter sets the number typed
    /// (`end_asking`); Escape and focus elsewhere set nothing.
    pub fn ask_value(&mut self, line: TrackerLine, shown: i64, asker: Asker) {
        self.view
            .start_asking(Asked::Value(line), shown.to_string(), asker);
    }

    /// The words typed in the amount field of view `from`.
    pub fn set_typed(&mut self, from: &AskedIn, words: &str) {
        if let Some(asking) = self.view.asking.as_mut().filter(|a| a.asker.from == *from) {
            words.clone_into(&mut asking.typed);
            asking.invalid = false;
        }
    }

    /// Whether view `from`'s amount field takes focus in this frame (once).
    pub fn take_focus_asking(&mut self, from: &AskedIn) -> bool {
        self.takes_escape(from) && std::mem::take(&mut self.view.focus_asking)
    }

    /// A focus change may close an untouched field. Keep a typed command for Enter or Escape.
    pub fn blur_asking(&mut self, from: &AskedIn) {
        if self
            .view
            .asking
            .as_ref()
            .is_some_and(|ask| !ask.invalid && ask.typed == ask.original)
        {
            self.end_asking(from, false);
        }
    }

    /// Enter applies a whole number or keeps the field open for correction.
    /// Escape cancels only the field in this view.
    pub fn end_asking(&mut self, from: &AskedIn, enter: bool) {
        if !self.takes_escape(from) {
            return;
        }
        let Some(mut asking) = self.view.asking.take() else {
            return;
        };
        if !enter {
            return;
        }
        let Some(amount) = crate::design::parse_signed(&asking.typed) else {
            asking.invalid = true;
            self.view.asking = Some(asking);
            return;
        };
        let act = match asking.asked {
            Asked::Amount(action) => Act::Press {
                action,
                amount: Some(amount),
            },
            Asked::Value(line) => Act::SetValue(line, amount),
        };
        self.view.pressed = Some((act, asking.asker));
    }

    pub fn can_resume(&self, asker: &Asker, action: &super::ActionRef) -> bool {
        self.parked_amount(asker, action).is_some()
    }

    fn parked_amount(&self, asker: &Asker, action: &super::ActionRef) -> Option<usize> {
        self.view
            .parked
            .iter()
            .position(|ask| &ask.asker == asker && ask.asked.amount() == Some(action))
    }

    /// Removed tabs must not pass a command to a future tab with the same id.
    pub fn forget_tiles(&mut self, gone: &dyn Fn(&str, &str) -> bool) {
        self.view.parked.retain(
            |ask| !matches!(&ask.asker.from, AskedIn::Tile { grid, tile } if gone(grid, tile)),
        );
    }

    /// DM screen tiles are hidden (another grid shows, Arrange begins, another page shows, the
    /// file no longer holds a tile): an amount field open in one of them (`left`, by its grid and
    /// tile ids) closes without a press. An edited amount can resume only on the same action.
    /// The reason its act recorded nothing ends too, so it
    /// does not show again when the tile does. Both are this object's, so they end here, at the
    /// event that hides the tiles, and no later key of the same batch types into the field or
    /// presses its action.
    pub fn tiles_hidden(&mut self, left: &dyn Fn(&str, &str) -> bool) {
        let gone =
            |from: &AskedIn| matches!(from, AskedIn::Tile { grid, tile } if left(grid, tile));
        if self
            .view
            .asking
            .as_ref()
            .is_some_and(|asking| gone(&asking.asker.from))
        {
            if let Some(ask) = self.view.asking.take()
                && ask.typed != ask.original
            {
                self.view.parked.push(ask);
            }
            self.view.focus_asking = false;
        }
        if self.reason.as_ref().is_some_and(|(from, _)| gone(from)) {
            self.reason = None;
        }
    }

    /// The tile and the Trackers view share the same choices, keyed by what each change does.
    pub fn recover(&mut self, drafts: &mut splat_content::recovery::Drafts) {
        if self.campaign.as_ref().map(|campaign| campaign.id) != drafts.campaign() {
            return;
        }
        let (draft, draft_work) = drafts.claim::<HashSet<Tick>>(
            &self.draft_editor,
            splat_content::recovery::Kind::TRACKER_CHOICES,
        );
        if let Some(saved) = draft_work {
            self.view.unticked.extend(saved);
            self.view.follow_resolutions(&self.ledger);
        }
        draft.changes(drafts, !self.view.unticked.is_empty(), || {
            &self.view.unticked
        });
    }

    /// Whether a proposed change of a Due row is ticked (the default) or the DM unticked it.
    pub fn ticked(&self, tick: &Tick) -> bool {
        !self.view.unticked.contains(tick)
    }

    /// Tick or untick a proposed change of a Due row.
    pub fn set_ticked(&mut self, tick: &Tick, on: bool) {
        if self.view.needs_choice(&tick.0) {
            self.view.resolutions.remove(&tick.0);
            self.count_settle();
        }
        if on {
            self.view.unticked.remove(tick);
        } else {
            self.view.unticked.insert(tick.clone());
        }
    }

    /// The trackers' revision: it moves on at each settle, so a view keeps what it worked out
    /// from the values and definitions until it moves.
    pub fn revision(&self) -> crate::design::memo::Revision {
        self.revision.revision()
    }

    /// The problems list, each with the house rule note it belongs to.
    pub fn problems(&self) -> &[(Option<uuid::Uuid>, String)] {
        &self.problems
    }

    /// A paused clock or a schedule with withheld dates has no forecast.
    pub fn next_day(&self, day: &super::Dated) -> Option<u64> {
        match self.today {
            super::Today::Day(today) if !self.state.too_many_days.contains(&day.key) => {
                day.def.as_ref().ok()?.next_day(today)
            }
            _ => None,
        }
    }

    /// `Try again` on a ledger that cannot be read, pressed by `asker`: read it again now.
    pub fn read_again(&mut self, asker: Asker) {
        self.press_in_view(Act::ReadAgain, asker);
    }

    /// `Done` pressed on this row of Trackers, as a click in the view leaves it for the shell.
    #[cfg(feature = "test-support")]
    pub fn press_done_in_view(&mut self, notice: &super::Notice, ticked: Vec<bool>) {
        let asker = self.asker(AskedIn::Trackers);
        self.press_in_view(Act::Done(notice.clone(), ticked), asker);
    }
}

/// What the DM can press in the view's footer and in its placeholder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackerPress {
    /// `Undo: <label>`: the newest act of the session being played.
    UndoAct,
    CancelUndo,
    ConfirmUndo,
    AddToTimeline,
    /// `Undo add`: the event `Add to Timeline` made.
    UndoAdd,
    ReadAgain,
    ShowFile,
    /// `Undo: <label>` of a typed value that is no longer the newest act: its line's own Undo.
    UndoSet,
    /// Go to the first open notice named by the result.
    ShowNotice,
    /// Reveal the event made by Add to Timeline.
    ShowEvent,
}

/// Apply `act`, pressed by `asker`: why it records nothing is its view's answer.
fn apply(trackers: &mut Trackers, act: Act, asker: Asker) {
    let records = matches!(
        &act,
        Act::Press { .. }
            | Act::SetValue(..)
            | Act::Roll(..)
            | Act::Done(..)
            | Act::Dismiss(_)
            | Act::DismissAll(_)
    );
    let view = asker.from.clone();
    let before = trackers.newest.first().map(|entry| entry.id.clone());
    let from = &asker;
    match act {
        Act::Press { action, amount } => {
            trackers.press_at(
                &action.tracker,
                action.line.as_deref(),
                action.quick(),
                amount,
                from,
            );
            match amount {
                // A typed number of an act that recorded nothing stays in its field, which opens
                // now, for the owner shown now.
                Some(amount) if trackers.reason.is_some() || trackers.unreadable.is_some() => {
                    let again = trackers.asker(asker.from);
                    trackers
                        .view
                        .ask_again(Asked::Amount(action), amount, again);
                }
                _ if trackers.reason.is_none() => {
                    trackers.view.last_press = Some((trackers.newest.clone(), action));
                }
                _ => {}
            }
        }
        Act::SetValue(line, value) => {
            trackers.set_value(&line.tracker, line.line.as_deref(), value, from);
            if trackers.reason.is_some() || trackers.unreadable.is_some() {
                let again = trackers.asker(asker.from);
                trackers.view.ask_again(Asked::Value(line), value, again);
            } else if trackers.newest.first().map(|entry| &entry.id) != before.as_ref() {
                trackers.record_set(&line.tracker, line.line.as_deref());
            }
        }
        Act::Roll(notice, target, typed) => {
            trackers.act(
                super::Act::Roll {
                    drawn: &notice,
                    table: &target.table,
                    typed,
                },
                from,
            );
            if trackers.reason.is_none() && trackers.unreadable.is_none() {
                trackers.view.rolls.remove(&target);
            }
        }
        Act::Done(notice, ticked) => trackers.done(&notice, &ticked, from),
        Act::Dismiss(notice) => trackers.dismiss(&notice, from),
        Act::DismissAll(notice) => trackers.dismiss_all(&notice, from),
        Act::Undo(entries) => trackers.undo(&entries, from),
        Act::UndoSet(set) => trackers.undo_set(set, from),
        Act::AddToTimeline(entry, label, notes) => {
            trackers.wants_timeline = Some((entry, label, notes))
        }
        // The Timeline's result answers: it goes, or it holds the refusal (`Added::refused`).
        Act::UndoAdd(entry, event) => trackers.wants_undo_add = Some((entry, event)),
        Act::ReadAgain => {
            trackers.baseline = None;
            trackers.read_disk();
        }
    }
    if records
        && trackers.reason.is_none()
        && let Some(first) = trackers.newest.first()
        && Some(&first.id) != before.as_ref()
    {
        trackers.view.last_result_view = Some((trackers.newest.clone(), view));
    }
}

/// A physical roll belongs to this notice, table and next player. A new session,
/// a changed die or another roll must never inherit it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RollTarget {
    notice: NoticeRef,
    session: Option<uuid::Uuid>,
    pub table: String,
    next: Option<String>,
    count: usize,
    range: (i64, i64),
}

impl RollTarget {
    pub fn typed<'a>(&self, trackers: &'a Trackers) -> &'a str {
        trackers.view.rolls.get(self).map_or("", String::as_str)
    }

    pub fn edit(&self, trackers: &mut Trackers, words: &str) {
        if words.is_empty() {
            trackers.view.rolls.remove(self);
        } else {
            trackers.view.rolls.insert(self.clone(), words.to_owned());
        }
    }

    fn number(&self, trackers: &Trackers) -> Option<i64> {
        let (low, high) = self.range;
        crate::design::parse_signed(self.typed(trackers)).filter(|n| (low..=high).contains(n))
    }

    pub fn warning(&self, trackers: &Trackers) -> Option<String> {
        let (low, high) = self.range;
        (!self.typed(trackers).trim().is_empty() && self.number(trackers).is_none())
            .then(|| format!("Enter a whole number from {low} to {high}."))
    }

    pub fn submit(
        &self,
        trackers: &mut Trackers,
        notice: &super::Notice,
        asker: &Asker,
        automatic: bool,
    ) {
        let typed = self.number(trackers);
        if typed.is_none() && (!automatic || !self.typed(trackers).trim().is_empty()) {
            return;
        }
        trackers.press_in_view(
            Act::Roll(notice.clone(), self.clone(), typed),
            asker.clone(),
        );
    }
}

/// A roll and the results it owns. Two tables can have the same heading.
pub struct DueRoll {
    pub label: String,
    pub target: RollTarget,
    pub for_names: Option<String>,
    pub progress: Option<String>,
    pub blocked: Option<&'static str>,
    pub results: Vec<String>,
}

/// One notice, in reading order.
pub struct DueParts {
    pub words: String,
    /// The panel gives a day mark its own heading and History button.
    pub under_heading: Option<String>,
    pub rolls: Vec<DueRoll>,
    /// A note edited since the roll can leave a result without a button.
    pub other_results: Vec<String>,
    pub checks: Vec<String>,
    /// The notice's short name (the row's menu's), `Done`'s label and its accessible name.
    pub short: String,
    pub finish: String,
    pub done_name: String,
    pub dismiss_series: Option<String>,
    /// Each check's place in the DM's unticked set: its notice and its change's own key.
    pub ticks: Vec<Tick>,
}

/// Why a roll is blocked: each name of its table has its roll.
const EACH_ROLLED: &str = "Each name has its roll.";

fn change_words(rules: &Rules, key: &str, line: Option<&str>, change: &super::Change) -> String {
    let key = change.tracker.as_deref().unwrap_or(key);
    let line = change
        .instance
        .as_deref()
        .or(line)
        .filter(|_| rules.def(key).is_some_and(|def| !def.per.is_empty()));
    let name = super::place_name(rules, key, line);
    let amount = match (&change.add, change.set) {
        (_, Some(set)) => format!("set to {set}"),
        (Some(super::Amount::Number(n)), None) => crate::design::signed(*n),
        (Some(super::Amount::Words(words)), None) => match words.trim() {
            "ask" => "+amount".into(),
            "-ask" => "−amount".into(),
            _ => format!("+{words}"),
        },
        (None, None) => String::new(),
    };
    format!("{name} {amount}")
}

fn effects(rules: &Rules, action: &super::ActionRef) -> Option<String> {
    let changes = &action.does.changes;
    (changes.len() > 1
        || changes.iter().any(|change| {
            change
                .tracker
                .as_ref()
                .is_some_and(|key| key != &action.tracker)
                || change
                    .instance
                    .as_ref()
                    .is_some_and(|line| Some(line) != action.line.as_ref())
        }))
    .then(|| {
        changes
            .iter()
            .map(|change| change_words(rules, &action.tracker, action.line.as_deref(), change))
            .collect::<Vec<_>>()
            .join(", ")
    })
}

pub fn due_parts(rules: &Rules, notice: &super::Notice, mark: Says<'_>) -> DueParts {
    let mut by_table = std::collections::HashMap::new();
    let mut headings = std::collections::HashMap::new();
    for table in mark.tables {
        let heading = rules.table_name(table.key());
        *headings.entry(heading).or_insert(0) += 1;
    }
    let mut rolls: Vec<_> = mark
        .tables
        .iter()
        .enumerate()
        .map(|(at, table)| {
            let key = table.key();
            by_table.entry(key).or_insert(at);
            let name = rules.table_name(key);
            DueRoll {
                target: RollTarget {
                    notice: notice.id.clone(),
                    session: None,
                    table: key.to_owned(),
                    next: None,
                    count: 0,
                    range: super::roll_range(rules, key).unwrap_or((i64::MIN, i64::MAX)),
                },
                progress: None,
                for_names: (headings[name] > 1 && !table.names().is_empty())
                    .then(|| format!("For {}", table.names().join(", "))),
                label: if headings[name] > 1 {
                    let number = at + 1;
                    let dice = rules
                        .tables
                        .as_ref()
                        .and_then(|tables| tables.table(key))
                        .map(|source| source.dice.as_str());
                    match dice {
                        Some(dice) => format!("Roll {name} ({number}, {dice})"),
                        None => format!("Roll {name} ({number})"),
                    }
                } else {
                    format!("Roll {name}")
                },
                blocked: None,
                results: Vec::new(),
            }
        })
        .collect();
    let mut other_results = Vec::new();
    for roll in &notice.rolls {
        let name = roll
            .name
            .as_deref()
            .unwrap_or_else(|| rules.table_name(&roll.table));
        let words = format!("{name}: {} · {}", roll.value, roll.row);
        match by_table.get(roll.table.as_str()) {
            Some(&at) => rolls[at].results.push(words),
            None => other_results.push(words),
        }
    }
    for (at, table) in mark.tables.iter().enumerate() {
        let names = table.names();
        let count = rolls[by_table[table.key()]].results.len();
        rolls[at].target.count = count;
        rolls[at].target.next = names.get(count).cloned();
        if let Some(next) = names.get(count) {
            rolls[at].progress = Some(format!("Next {next} · {count} of {} rolled", names.len()));
        } else if !names.is_empty() {
            rolls[at].blocked = Some(EACH_ROLLED);
        }
    }
    let checks = mark
        .changes
        .iter()
        .map(|change| change_words(rules, &notice.key, notice.instance.as_deref(), change))
        .collect();
    let short = notice.name(rules);
    let (words, under_heading) = notice_words(rules, notice, mark);
    DueParts {
        words,
        under_heading,
        ticks: change_keys(notice, mark)
            .into_iter()
            .map(|key| (notice.id.clone(), key))
            .collect(),
        done_name: format!("Done: {short}"),
        finish: finish_label(notice),
        dismiss_series: (notice.days.len() > 1).then(|| {
            format!(
                "Dismiss {} days of {}",
                notice.days.len(),
                rules.day_title(&notice.key)
            )
        }),
        short,
        rolls,
        other_results,
        checks,
    }
}

/// One notice of the Due list as a view draws it: the notice as drawn (an act on it is refused
/// when it changed since), its words and its actions.
pub struct DueRow {
    pub notice: super::Notice,
    pub parts: DueParts,
}

/// The Due list by the trackers' rules, in their order: every open notice whose mark is still
/// in play, or none while the ledger or the definitions cannot be read. Every view of the Due
/// list (Trackers, a DM screen tile) takes it from here, once for each trackers revision.
pub fn due_rows(trackers: &Trackers) -> Vec<DueRow> {
    if trackers.due() == 0 {
        return Vec::new();
    }
    let rules = &trackers.rules;
    let mut names = std::collections::HashMap::new();
    let mut rows: Vec<_> = trackers
        .state
        .due
        .iter()
        .filter_map(|notice| {
            let mark = super::mark_of(rules, notice)?;
            let mut parts = due_parts(rules, notice, mark);
            for roll in &mut parts.rolls {
                roll.target.session = trackers.played;
            }
            if !parts.ticks.is_empty() && trackers.view.needs_choice(&notice.id) {
                let instruction = " Choose the changes again. Earlier choices are unavailable.";
                parts.words.push_str(instruction);
                if let Some(words) = &mut parts.under_heading {
                    words.push_str(instruction);
                }
            }
            *names.entry(parts.short.clone()).or_insert(0) += 1;
            Some(DueRow {
                notice: notice.clone(),
                parts,
            })
        })
        .collect();
    for row in &mut rows {
        let parts = &mut row.parts;
        if names[&parts.short] > 1
            && let NoticeRef::Value { at, .. } = &row.notice.id
        {
            let tracker = rules
                .def(&row.notice.key)
                .map_or(row.notice.key.as_str(), |def| def.name.as_str());
            parts.short = format!("{} at {at} · {tracker}", parts.short);
            parts.done_name = format!("Done: {}", parts.short);
            parts.words = format!("{tracker} at {at}: {}", parts.words);
        }
    }
    rows
}

/// One quick action, as a view outside a tracker's line offers it: its reference (what a DM
/// screen tile keeps and presses), whether it asks for an amount, the tracker's name, and whether
/// its tracker and line have another action of its label (`marked`: its words then say what it
/// does, `ActionRef::words`).
#[derive(Clone, Debug, PartialEq)]
pub struct QuickAction {
    pub reference: super::ActionRef,
    pub asks: bool,
    pub tracker: String,
    pub marked: bool,
    pub effects: Option<String>,
}

/// Every quick action of the trackers, in their order: each tracker in the notes' order, each of
/// its lines once (a line that `per` names twice acts on one line), and each of its actions,
/// also one the Trackers view leaves out of a line (`line_words`): what a reference names does
/// not hang on what a view shows. None while the ledger or the definitions cannot be read.
fn work_out_quick_actions(trackers: &Trackers) -> Vec<QuickAction> {
    let rules = &trackers.rules;
    if !trackers.in_play() || trackers.unreadable.is_some() || rules.unreadable.is_some() {
        return Vec::new();
    }
    let mut actions = Vec::new();
    for tracker in &rules.trackers {
        let Ok(def) = &tracker.def else { continue };
        let instances = def.instances();
        let labels = def.repeated_labels();
        for (at, &line) in instances.iter().enumerate() {
            if instances[..at].contains(&line) {
                continue;
            }
            for quick in &def.quick {
                let marked = labels.contains(quick.label.as_str());
                let reference = super::ActionRef::of(&tracker.key, line, quick);
                actions.push(QuickAction {
                    effects: effects(rules, &reference),
                    reference,
                    asks: quick.asks(),
                    tracker: def.name.clone(),
                    marked,
                });
            }
        }
    }
    actions
}

/// What the newest act of the session being played was made on: a quick action pressed in a
/// view (its reference), a quick action read from the ledger (by its tracker, line and label, as
/// its entries keep it: after a restart, or an act made by another view of this file), or a
/// notice of the Due list (its `Done`, `Dismiss` or a roll). A view that offers only some acts (a
/// DM screen tile) shows the act's result only when it is its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActOn {
    Pressed(super::ActionRef),
    Named {
        tracker: String,
        line: Option<String>,
        label: String,
    },
    Notice,
}

impl Trackers {
    /// Every quick action (`work_out_quick_actions`), from the list kept for this revision of the
    /// trackers: a frame where they did not change works out nothing.
    pub fn quick_actions(&self) -> std::sync::Arc<[QuickAction]> {
        let revision = self.revision();
        let mut kept = self.view.quick.borrow_mut();
        match kept.as_ref() {
            Some((made, actions)) if *made == revision => actions.clone(),
            _ => {
                let actions: std::sync::Arc<[QuickAction]> = work_out_quick_actions(self).into();
                *kept = Some((revision, actions.clone()));
                actions
            }
        }
    }

    /// The view that made the current result, when this window saw the act.
    pub fn result_origin(&self) -> Option<&AskedIn> {
        let (made, view) = self.view.last_result_view.as_ref()?;
        (made == &self.newest).then_some(view)
    }

    /// What the newest act was made on, while there is one.
    pub fn newest_on(&self) -> Option<ActOn> {
        let entries = self.last_press_entries();
        let first = entries.first()?;
        if entries.iter().any(|entry| entry.notice.is_some()) {
            return Some(ActOn::Notice);
        }
        if let Some((made, key)) = &self.view.last_press
            && made.as_ref() == entries
        {
            return Some(ActOn::Pressed(key.clone()));
        }
        Some(ActOn::Named {
            tracker: first.tracker.clone()?,
            line: first.instance.clone(),
            label: first.why.clone()?,
        })
    }

    /// A quick action pressed by `asker` (the view, and the owner it was drawn for), by its
    /// reference: an action that asks opens its amount field there, any other is pressed
    /// (`press_in_view`); one the reference no longer names is pressed too, and the write refuses
    /// it with its reason. Every view's press passes here.
    pub fn press_quick(&mut self, action: &super::ActionRef, from: Asker) {
        let asks = self
            .rules
            .def(&action.tracker)
            .and_then(|def| super::find_quick(def, action.quick()).ok())
            // Read on the press only: a dice amount is parsed to tell it from `ask`.
            .is_some_and(super::Quick::asks);
        if asks {
            if let Some(at) = self.parked_amount(&from, action) {
                self.view.asking = Some(self.view.parked.swap_remove(at));
                self.view.focus_asking = true;
            } else {
                self.ask(action.clone(), from);
            }
        } else {
            self.press_in_view(
                Act::Press {
                    action: action.clone(),
                    amount: None,
                },
                from,
            );
        }
    }

    /// A press in a footer line of the trackers' kept result, by `from`, with the ticket of
    /// the line it was made on. An old ticket or a result from another session does
    /// nothing. A link returns its destination to the view without recording an act.
    pub fn press_footer(
        &mut self,
        press: TrackerPress,
        ticket: &crate::design::results::Ticket,
        from: Asker,
        session_number: impl FnMut(uuid::Uuid) -> Option<u32>,
    ) -> Option<NoticeRef> {
        let owner = self.played_owner()?;
        if let Some(shown) = self.set_results.get_by(ticket) {
            let super::SetKept(line, entries) = shown.value();
            if line.root != owner.root || line.session != owner.session {
                return None;
            }
            match (press, self.added_for(&entries.first()?.id)) {
                (TrackerPress::ShowNotice, _) => return result_notice(self, entries).cloned(),
                (TrackerPress::UndoSet, None) => {
                    self.press_in_view(Act::UndoSet(shown.value().clone()), from)
                }
                (TrackerPress::ShowEvent, Some(added)) => {
                    self.wants_event = Some(added.event.clone())
                }
                (TrackerPress::UndoAdd, Some(added)) => self.press_in_view(added.undo(), from),
                _ => {}
            }
            return None;
        }
        let current = self.results.get_by(ticket).is_some_and(|shown| {
            let NewestAct(made_for, made) = shown.value();
            *made_for == owner && *made == self.newest
        });
        if !current {
            return None;
        }
        match press {
            TrackerPress::UndoAct if self.last_press_entries().len() != self.newest.len() => {
                self.view.review = self.undo_review(session_number);
                return None;
            }
            TrackerPress::CancelUndo => {
                self.view.review = None;
                return None;
            }
            TrackerPress::ConfirmUndo if self.view.review.take().is_none() => return None,
            _ => {}
        }
        if press == TrackerPress::ShowNotice {
            return result_notice(self, &self.newest).cloned();
        }
        if press == TrackerPress::ShowEvent {
            self.wants_event = Some(self.added()?.event.clone());
            return None;
        }
        if let Some(act) = footer_act(self, press) {
            self.press_in_view(act, from);
        }
        None
    }

    /// Only the original press names this result. A later roll or resolution
    /// can have a different owner and must be disclosed before it goes too.
    fn undo_review(&self, number: impl FnMut(uuid::Uuid) -> Option<u32>) -> Option<Sentence> {
        let (name, _) = self.result.as_ref()?;
        Some(self.related_changes(
            crate::sentence!("Undoing “{}” also removes these changes.", name),
            self.newest[self.last_press_entries().len()..].iter(),
            number,
        ))
    }

    pub(super) fn related_changes<'a>(
        &self,
        lead: Sentence,
        entries: impl Iterator<Item = &'a Entry>,
        mut number: impl FnMut(uuid::Uuid) -> Option<u32>,
    ) -> Sentence {
        let changes = super::history::Changes::new(&self.ledger);
        let details = entries
            .map(|entry| {
                let session = match entry.session {
                    None => "No session".to_owned(),
                    Some(id) => number(id)
                        .map_or_else(|| format!("Session {id}"), |n| format!("Session {n}")),
                };
                let what = super::result_words(
                    &self.rules,
                    &changes,
                    &self.state,
                    std::slice::from_ref(entry),
                );
                format!("{} · {}", session, what.as_str().trim_end_matches('.'))
            })
            .collect::<Vec<_>>()
            .join(". ");
        lead.then(crate::sentence!("{}.", details))
    }

    /// `Done` pressed on a Due row's notice as drawn, by `from`, with its proposed changes'
    /// `ticks` (`DueParts::ticks`): each as the DM ticked it.
    pub fn press_done(&mut self, notice: &super::Notice, ticks: &[Tick], from: Asker) {
        let ticked = ticks.iter().map(|tick| self.ticked(tick)).collect();
        self.press_in_view(Act::Done(notice.clone(), ticked), from);
    }

    /// `Dismiss` pressed on a Due row as drawn, by `from`.
    pub fn press_dismiss(&mut self, notice: &super::Notice, from: Asker) {
        self.press_in_view(Act::Dismiss(notice.clone()), from);
    }
}

/// A Due row's words. A mark at a value names its line: `Old Guard: First seal.` A day mark
/// names its day, and a row for several days says how many and which comes next, so an older
/// period says so before it runs: `End of month · 3 days due. Next: Day 32. Move the rival powers.`
fn notice_words(rules: &Rules, notice: &super::Notice, mark: Says<'_>) -> (String, Option<String>) {
    if let NoticeRef::Day { mark: key, day } = &notice.id {
        let body = match notice.days.len() {
            1 => format!("Day {day}: {}", mark.say),
            count => format!("{count} days due. Next: Day {day}. {}", mark.say),
        };
        return (format!("{} · {body}", rules.day_title(key)), Some(body));
    }
    let words = match &notice.instance {
        Some(name) => format!("{name}: {}", mark.say),
        None => mark.say.to_owned(),
    };
    (words, None)
}

/// The row's last action: `Done`, which applies the ticked changes and ends one notice. On a
/// day mark's row of several days it names the day it ends, the oldest: `Done: Day 32`.
fn finish_label(notice: &super::Notice) -> String {
    match (&notice.id, notice.days.len()) {
        (NoticeRef::Day { day, .. }, 2..) => format!("Done: Day {day}"),
        _ => "Done".to_owned(),
    }
}

/// One line of a tracker as words, before any layout: its name (the instance's, or the
/// tracker's), its value (with its goal), the actions it shows (by their place in `quick`, each
/// with its accessible name, `Pay: Ann` on an instance's line), its instance with how many lines
/// before it have the same one, and, of two amount fields with one owner (`Repeat`), the fault
/// the line that leaves one out says under it, once for the tracker.
pub struct LineWords {
    pub name: String,
    pub goal: Option<i64>,
    /// The line's value as a number: what its `Set value` field opens with.
    pub number: i64,
    /// Each action's place in `quick` (for its element's id) and the reference that
    /// supplies its label, accessible name, press and amount field.
    pub actions: Vec<(usize, super::ActionRef, Option<String>)>,
    pub instance: Option<String>,
    pub twin: usize,
    pub fault: Option<TrackerFault>,
}

/// Each line of a tracker as words (`LineWords`), in its order: one line, or one for each
/// instance. The GPUI view lays them out and draws them.
pub fn line_words(
    rules: &Rules,
    state: &State,
    key: &str,
    def: &super::Definition,
) -> Vec<LineWords> {
    let repeat = def.repeat.as_ref();
    let (mut word_seen, mut said) = (false, false);
    let instances = def.instances();
    let mut lines = Vec::with_capacity(instances.len());
    for (line, &instance) in instances.iter().enumerate() {
        // The line by its own identity: its instance, and how many lines before it have the same
        // one (`per` can name a line twice).
        let twin = instances[..line].iter().filter(|&&i| i == instance).count();
        // The first line of a repeated name keeps its fields; a later one leaves them out.
        let repeated_line = match repeat {
            Some(super::Repeat::Line { word, .. }) if instance == Some(word.as_str()) => {
                std::mem::replace(&mut word_seen, true)
            }
            _ => false,
        };
        let left_out = |at: usize| match repeat {
            Some(super::Repeat::Line { asking, .. }) => repeated_line && asking.contains(&at),
            Some(super::Repeat::Label { label, keep }) => {
                at != *keep && def.quick[at].label == *label
            }
            None => false,
        };
        let leaves_out = match repeat {
            Some(super::Repeat::Line { .. }) => repeated_line,
            Some(super::Repeat::Label { .. }) => true,
            None => false,
        };
        let fault = repeat
            .filter(|_| leaves_out && !said)
            .map(|repeat| TrackerFault::Problem(super::repeat_words(repeat)));
        said |= fault.is_some();
        let actions = (0..def.quick.len())
            .filter(|at| !left_out(*at))
            .map(|at| {
                let action = super::ActionRef::of(key, instance, &def.quick[at]);
                let hint = effects(rules, &action);
                (at, action, hint)
            })
            .collect();
        let number = state.value(rules, key, instance);
        lines.push(LineWords {
            name: instance.unwrap_or(&def.name).to_owned(),
            goal: def.goal,
            number,
            actions,
            instance: instance.map(str::to_owned),
            twin,
            fault,
        });
    }
    lines
}

/// Done can raise a new notice through a checked change. Follow only notices
/// that the entries in this result raised and that are still open.
fn result_notice<'a>(trackers: &'a Trackers, entries: &[Entry]) -> Option<&'a NoticeRef> {
    if trackers.due() == 0 {
        return None;
    }
    entries
        .iter()
        .find_map(|entry| trackers.first_due.get(&entry.id))
}

fn with_notice(
    said: Said<TrackerPress>,
    trackers: &Trackers,
    entries: &[Entry],
) -> Said<TrackerPress> {
    if result_notice(trackers, entries).is_some() {
        said.choice(Choice::new(
            MessageChoice::Link {
                word: "Show notice",
                hover: None,
            },
            TrackerPress::ShowNotice,
        ))
    } else {
        said
    }
}

/// The Trackers view's footer messages, made before the body runs: why its last act recorded
/// nothing, then the last act of the session being played with `Undo: <label>` and `Add to Timeline`, or,
/// after `Add to Timeline`, `Added to the Timeline.` with `Undo add`. Nothing shows while
/// `Trackers.md` cannot be read.
pub fn messages(
    frame: &PaneFrame,
    trackers: &Trackers,
) -> Vec<crate::design::outcome::plain::PlainLine<TrackerPress>> {
    let mut messages = Messages::new();
    if let Some(line) = kept(frame, trackers) {
        messages.kept(line);
    }
    for line in set_lines(frame, trackers) {
        messages.kept(line);
    }
    // The failed press belongs to the view, independently of the saved acts.
    let mut lines = messages.into_plain();
    if let Some(fault) = reason(trackers, &AskedIn::Trackers) {
        lines.insert(0, FaultMessage::new(&fault).into_plain());
    }
    lines
}

/// Each typed value of the session played that is not the newest act, with its line's own Undo,
/// newest first. The newest act's line (`kept`) already shows the newest one.
pub fn set_lines<'f>(
    frame: &'f PaneFrame,
    trackers: &Trackers,
) -> Vec<crate::design::outcome::KeptLine<'f, TrackerPress>> {
    let Some(owner) = trackers
        .played_owner()
        .filter(|_| trackers.unreadable.is_none())
    else {
        return Vec::new();
    };
    let results = &trackers.set_results;
    let rows = trackers.set_rows.get(
        results.revision(),
        (owner.clone(), trackers.revision.revision()),
        || {
            results
                .positions(owner.root.as_path())
                .filter_map(|(at, shown)| {
                    let super::SetKept(line, entries) = shown.value();
                    (line.session == owner.session
                        && entries.as_ref() != trackers.last_press_entries())
                    .then_some(at)
                })
                .collect()
        },
    );
    results
        .visible(frame, &rows)
        .map(|shown| {
            let entries = &shown.value().1;
            let label = super::label(&trackers.rules, &trackers.ledger, entries);
            let words =
                super::result_words(&trackers.rules, &trackers.ledger, &trackers.state, entries);
            shown.outcome(frame, |_| {
                if let Some(added) = entries.first().and_then(|e| trackers.added_for(&e.id)) {
                    return added.outcome(trackers, entries, words);
                }
                let said = Said::new(words)
                    .undo(UndoStep::act(label.as_str()).pressed_as(TrackerPress::UndoSet));
                with_notice(said, trackers, entries).into()
            })
        })
        .collect()
}

/// Why the last act recorded nothing, while that is said, to view `view` when that view asked
/// for the act, and to no other view; nothing while `Trackers.md` cannot be read. Every view's
/// footer takes it from here, naming itself.
pub fn reason(trackers: &Trackers, view: &AskedIn) -> Option<TrackerFault> {
    if trackers.unreadable.is_some() {
        return None;
    }
    match &trackers.reason {
        Some((asked, why)) if asked == view => Some(match why {
            Unrecorded::Refused(refusal) => TrackerFault::Refused(refusal.clone()),
            Unrecorded::NotSaved(error) => TrackerFault::NotSaved(error.clone()),
        }),
        _ => None,
    }
}

impl super::Added {
    fn undo(&self) -> Act {
        Act::UndoAdd(self.entry.clone(), self.event.clone())
    }

    fn outcome(
        &self,
        trackers: &Trackers,
        entries: &[Entry],
        words: Sentence,
    ) -> KeptOutcome<TrackerPress> {
        // The event waits in the Timeline's draft when its save failed: say so, not success.
        match (&self.refused, &self.not_saved) {
            // The Timeline refused the Undo: its reason, and the Undo to press again.
            (Some(refusal), _) => KeptOutcome::Fault(
                FaultMessage::new(&TrackerFault::Refused(refusal.clone())),
                UndoStep::of(Verb::Add, self.title.clone()).pressed_as(TrackerPress::UndoAdd),
            ),
            (None, Some(words)) => KeptOutcome::Fault(
                FaultMessage::new(&TrackerFault::TimelineNotSaved(words.clone())),
                UndoStep::of(Verb::Add, self.title.clone()).pressed_as(TrackerPress::UndoAdd),
            ),
            (None, None) => with_notice(
                Said::new(words.then(crate::sentence!("Added to the Timeline.")).then(
                    crate::sentence!("Undo the add first, then undo the tracker change."),
                )),
                trackers,
                entries,
            )
            .choice(Choice::new(
                MessageChoice::Link {
                    word: "Show event",
                    hover: None,
                },
                TrackerPress::ShowEvent,
            ))
            .undo(UndoStep::of(Verb::Add, self.title.clone()).pressed_as(TrackerPress::UndoAdd))
            .into(),
        }
    }
}

/// The newest act of the session being played as the trackers' kept result: its words with
/// `Undo: <label>` and `Add to Timeline`, or, after `Add to Timeline`, `Added to the Timeline.`
/// with `Undo add`. Its ticket is the trackers' store's, so every view that shows it shows one
/// result. Nothing while `Trackers.md` cannot be read.
pub fn kept<'f>(
    frame: &'f PaneFrame,
    trackers: &Trackers,
) -> Option<crate::design::outcome::KeptLine<'f, TrackerPress>> {
    if trackers.unreadable.is_some() {
        return None;
    }
    let entries = trackers.newest();
    let (label, words) = trackers.result.as_ref()?;
    let added = trackers.added();
    let shown = trackers
        .played_owner()
        .and_then(|owner| trackers.results.get(&owner))?;
    let line = shown.outcome(frame, |_| match added {
        Some(added) => added.outcome(trackers, entries, words.clone()),
        None if let Some(review) = &trackers.view.review => crate::design::outcome::Offer::new(
            review.clone(),
            Choice::new(MessageChoice::Choice("Cancel"), TrackerPress::CancelUndo),
        )
        .choice(Choice::new(
            MessageChoice::Lose("Undo together"),
            TrackerPress::ConfirmUndo,
        ))
        .into(),
        None => {
            let words = if trackers.reason.is_some()
                || trackers.view.asking.as_ref().is_some_and(|ask| ask.invalid)
            {
                words.with_lead(splat_design::lead!("Last change:"))
            } else {
                words.clone()
            };
            let preview;
            let undo = if entries.len() == trackers.press_len {
                label.as_str()
            } else {
                preview = format!(
                    "{label} and {}…",
                    crate::design::count(
                        entries.len() - trackers.press_len,
                        "related entry",
                        "related entries"
                    )
                );
                &preview
            };
            let said = Said::new(words).undo(UndoStep::act(undo).pressed_as(TrackerPress::UndoAct));
            with_notice(said, trackers, entries)
                .choice(Choice::new(
                    MessageChoice::Choice(ADD_TO_TIMELINE),
                    TrackerPress::AddToTimeline,
                ))
                .into()
        }
    });
    Some(line)
}

/// The act a footer press asks for, from the newest act now (`Trackers::press_footer`, which
/// checks the press's ticket first).
fn footer_act(trackers: &Trackers, pressed: TrackerPress) -> Option<Act> {
    let entries = trackers.newest();
    let first = entries.first();
    let added = trackers.added();
    match (pressed, first, added) {
        (TrackerPress::UndoAdd, _, Some(added)) => Some(added.undo()),
        (TrackerPress::UndoAct | TrackerPress::ConfirmUndo, Some(_), None) => {
            Some(Act::Undo(entries.to_vec()))
        }
        (TrackerPress::AddToTimeline, Some(first), None) => {
            let title = super::timeline_title(
                &trackers.rules,
                &trackers.ledger,
                trackers.last_press_entries(),
            );
            Some(Act::AddToTimeline(
                first.id.clone(),
                title,
                trackers.result.as_ref()?.1.to_string(),
            ))
        }
        _ => None,
    }
}

/// The result's choice that makes a Major event of the act.
const ADD_TO_TIMELINE: &str = "Add to Timeline";

/// The words of a failed save: the file, the reason, and that nothing was recorded.
pub fn not_saved(error: &str) -> Sentence {
    TrackerFault::NotSaved(error.to_owned()).cause()
}
