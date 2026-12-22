//! Combat sync: the live values of one D&D Beyond sheet, edited in Splat and written back. A
//! value that also changed on D&D Beyond waits as a conflict for the DM's choice.
use crate::auth::Session;
use crate::state_context::StateContext;
use serde_json::Value;
use splat::character::EntitySnapshot;
use splat_content::recovery;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Weak, mpsc},
    time::{Duration, Instant},
};

#[path = "combat_sync/editor.rs"]
pub mod editor;
#[path = "combat_sync/wire.rs"]
mod wire;
pub use crate::design::fraction;
pub use splat_campaign::encounter_run::effect::CONDITIONS;
use wire::*;
pub use wire::{HitDice, Sending, SentOnce, send_once};

const INTERVAL: Duration = Duration::from_secs(15);
/// The setting applies immediately in Party. An encounter draft sets it for the next fight.
pub const COMBAT_SYNC: &str = "Combat sync";
pub const START_COMBAT_SYNC: &str = "Start combat sync";
pub const UNSENT_SHEET_CHANGES: &str = "Unsent sheet changes";
pub const READ_ONLY: &str = "This sign-in cannot edit this character on D&D Beyond.";
const WAIT_FOR_READ: &str = "Wait for the current sheet read.";
/// The largest maximum HP modifier Splat sends, either way.
const MAX_HP_BONUS: i64 = 999;
const SESSION_LOST: &str = "The D&D Beyond sign-in ended, so this sync stopped. Changes since then are kept in Splat and have not been sent. Connect in Settings. Combat sync then starts again if it was on. Splat reads the sheet first, and asks before it replaces a value you changed.";
const CHANGED_WHILE_OFF: &str =
    "Splat and D&D Beyond differ, and you changed this while sync was off. Choose which to keep.";
/// Groups the run holds as its own values, so a saved run keeps them.
const KEPT_BY_THE_RUN: [&str; 3] = ["hp", "death", "conditions"];

/// A change that D&D Beyond applies itself, so sending it twice would apply it twice. Splat
/// sends one only when the DM asks. As a form it is also the draft that survives a close.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum SheetAction {
    #[serde(rename = "Short")]
    ShortRest {
        /// Hit dice to spend now, by class mapping ID.
        hit_dice: BTreeMap<u64, i64>,
        /// Amounts typed that are not numbers of dice, as typed. While one stands, nothing goes.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        rejected: BTreeMap<u64, String>,
        reset_max_hp_bonus: bool,
    },
    #[serde(rename = "Long")]
    LongRest {
        reset_max_hp_bonus: bool,
        reduce_exhaustion: bool,
    },
    /// Back from death, with full HP or with 1 HP.
    #[serde(skip)]
    RestoreLife { full: bool },
}

impl SheetAction {
    pub fn name(&self) -> &'static str {
        match self {
            Self::ShortRest { .. } => "short rest",
            Self::LongRest { .. } => "long rest",
            Self::RestoreLife { .. } => "restore to life",
        }
    }

    /// A rest as its form opens: no hit dice, and a long rest reduces Exhaustion.
    pub fn rest(long: bool) -> Self {
        if long {
            Self::LongRest {
                reset_max_hp_bonus: false,
                reduce_exhaustion: true,
            }
        } else {
            Self::ShortRest {
                hit_dice: BTreeMap::new(),
                rejected: BTreeMap::new(),
                reset_max_hp_bonus: false,
            }
        }
    }
}

struct Pending {
    receiver: mpsc::Receiver<Reply>,
    /// All values as they stood at the start of the read, for comparison on reply.
    sent: Groups,
    /// Only those the request can send.
    writes: BTreeSet<String>,
    /// A thread that has not written yet writes nothing after this goes.
    _alive: Arc<()>,
}

#[derive(Debug, Default)]
enum ActionState {
    #[default]
    Idle,
    /// The next exchange takes it.
    Queued(SheetAction),
    /// It went with the exchange in flight.
    Sent(&'static str),
}

/// What the stop dialog names. New exchanges pause until its answer, and a request which has
/// left Splat can still finish.
#[derive(Default)]
pub struct StopSync {
    pub changes: Vec<String>,
    pub queued: Vec<String>,
    pub sent: Vec<String>,
}

impl StopSync {
    pub fn review<'a>(sheets: impl Iterator<Item = (String, &'a CombatSync)>) -> Option<Self> {
        let mut review = Self::default();
        for (name, sync) in sheets {
            match &sync.action {
                ActionState::Queued(action) => {
                    review.queued.push(format!("{name} · {}", action.name()));
                }
                ActionState::Sent(action) => review.sent.push(format!("{name} · {action}")),
                ActionState::Idle if sync.writing() => {
                    review.sent.push(format!("{name} · sheet update"));
                }
                ActionState::Idle => {}
            }
            if sync.pending_changes() {
                review.changes.push(name);
            }
        }
        let empty = review.changes.is_empty() && review.queued.is_empty() && review.sent.is_empty();
        (!empty).then_some(review)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum SyncState {
    Off,
    FirstRead,
    Matching,
    Pending,
    Conflict,
    ReadOnly,
    Error,
    /// The session ended under a running sync.
    Stopped,
    /// Sync is off, and this row has a change it has not sent.
    NotSent,
}

/// One value that Splat and D&D Beyond both changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictRow {
    pub key: String,
    /// `HP conflict`.
    pub title: String,
    pub message: String,
    pub splat: String,
    pub beyond: String,
    pub use_label: String,
    pub keep_label: String,
    /// Why neither choice works now.
    pub busy: Option<&'static str>,
    pub keep_blocked: Option<&'static str>,
}

/// The DM's unsent edits, as a local draft keeps them.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct SheetEdits {
    values: Groups,
    names: BTreeMap<String, String>,
    max_hp: i64,
}

/// What a completed exchange tells the sheet's owner.
#[derive(Default)]
pub struct Confirmation {
    pub sheet: Option<Arc<EntitySnapshot>>,
    pub long_rest: bool,
}

#[derive(Default)]
pub struct CombatSync {
    draft_editor: recovery::Editor,
    pub enabled: bool,
    /// The sign-in, the campaign and the character.
    scope: Option<(u64, String, String)>,
    /// The last read. It stays as the base of the edits when sync starts again; a group that
    /// D&D Beyond may hold in either form has none.
    remote: Option<Remote>,
    /// The sheet was read since sync started.
    fresh: bool,
    /// Every value as Splat has it. What differs from the last read is an edit.
    desired: Groups,
    /// Each conflict's reason, by group.
    blocked: BTreeMap<String, String>,
    pending: Option<Pending>,
    next: Option<Instant>,
    changed: Option<Instant>,
    refresh_only: bool,
    pub error: Option<String>,
    pub updated: bool,
    /// The DM chose the sheet's value in a conflict. The run makes it a named Undo step.
    pub chose_remote: bool,
    session_lost: bool,
    first_read: bool,
    /// The values before the first read, for the run to compare with its own.
    matched: Option<Groups>,
    action: ActionState,
    /// The last action's end: the name of one D&D Beyond took, or why one did not go.
    pub notice: Option<Result<&'static str, String>>,
    /// The rest or revival that the DM is setting up.
    pub form: Option<SheetAction>,
    /// The Party page holds no values itself, so HP, death saves and conditions last here too.
    keeps_all_unsent: bool,
    /// Never talks to D&D Beyond. It only shows the state it was given.
    #[cfg(any(test, feature = "test-support"))]
    simulated: bool,
}

impl CombatSync {
    /// The sync of a Party sheet.
    pub(crate) fn for_party() -> Self {
        Self {
            keeps_all_unsent: true,
            ..Self::default()
        }
    }

    /// Follow the owner's setting and the availability of this sheet.
    pub fn set_enabled(&mut self, enabled: bool) {
        match (self.enabled, enabled) {
            (true, false) => self.stop(),
            (false, true) => self.start(),
            _ => {}
        }
    }

    /// Turn sync on. It reads the sheet before it writes anything.
    pub fn start(&mut self) {
        self.stop();
        self.enabled = true;
        let unsettled = std::mem::take(&mut self.blocked);
        self.forget_base(unsettled.keys());
        self.fresh = false;
        self.next = None;
        self.error = None;
    }

    /// The next read asks about these edits, whatever the sheet has.
    fn forget_base<'a>(&mut self, keys: impl Iterator<Item = &'a String>) {
        if let Some(remote) = &mut self.remote {
            keys.for_each(|key| drop(remote.groups.remove(key)));
        }
    }

    pub fn stop(&mut self) {
        if let Some(pending) = self.pending.take() {
            self.forget_base(pending.writes.iter());
        }
        match std::mem::take(&mut self.action) {
            ActionState::Idle => {}
            ActionState::Queued(action) => {
                let name = action.name();
                self.notice = Some(Err(format!(
                    "Sync stopped. The {name} did not go to D&D Beyond."
                )));
            }
            ActionState::Sent(name) => {
                self.notice = Some(Err(format!(
                    "Sync stopped before Splat heard back about the {name}. Check the sheet on D&D Beyond before you try again."
                )));
            }
        }
        self.enabled = false;
        if std::mem::take(&mut self.session_lost) {
            self.error = None;
        }
    }

    /// The sign-in ended. This sync stops, and says so until it starts again.
    pub fn session_ended(&mut self) {
        #[cfg(any(test, feature = "test-support"))]
        if self.simulated {
            return;
        }
        if self.enabled {
            self.stop();
            self.error = Some(SESSION_LOST.into());
            self.session_lost = true;
        }
    }

    pub fn session_lost(&self) -> bool {
        self.session_lost
    }

    /// Changes D&D Beyond has not confirmed: on their way, or left behind with sync off.
    pub fn unconfirmed(&self) -> bool {
        !self.read_only()
            && ((self.enabled && (self.writing() || self.dirty() || !self.blocked.is_empty()))
                || self.stranded())
    }

    /// `unconfirmed`, and the values that a close would lose.
    pub fn pending_changes(&self) -> bool {
        self.unconfirmed() || self.unsent_only_here()
    }

    pub fn pending_work(&self) -> bool {
        self.awaiting_action() || self.pending_changes()
    }

    pub fn blocks_close(&self) -> bool {
        self.awaiting_action() || (self.unconfirmed() && !self.stranded())
    }

    /// This sign-in cannot edit the sheet, so a value that differs is Splat's own to keep.
    pub fn read_only(&self) -> bool {
        self.sheet().is_some_and(|remote| !remote.can_edit)
    }

    fn writing(&self) -> bool {
        let pending = self.pending.as_ref();
        pending.is_some_and(|pending| !pending.writes.is_empty())
    }

    /// Sync is off, and these changes have not gone.
    pub fn stranded(&self) -> bool {
        !self.enabled && self.dirty() && !self.read_only()
    }

    pub fn stopped_after_read(&self) -> bool {
        !self.enabled && self.sheet().is_some()
    }

    /// A close loses these edits: nothing else holds them.
    pub fn unsent_only_here(&self) -> bool {
        self.sheet_edits().is_some()
    }

    pub fn unsent_group_names(&self) -> Vec<String> {
        let edits = self.sheet_edits().unwrap_or_default();
        edits.names.into_values().collect()
    }

    pub fn hp_conflicts_only(&self) -> bool {
        self.blocked.keys().all(|key| key == "hp")
    }

    pub fn hp_conflict(&self) -> bool {
        self.enabled && self.blocked.contains_key("hp")
    }

    /// The sheet as read since sync started.
    fn sheet(&self) -> Option<&Remote> {
        self.remote.as_ref().filter(|_| self.fresh)
    }

    fn sheet_value(&self, key: &str) -> Option<&Value> {
        self.remote.as_ref()?.groups.get(key)
    }

    /// The DM's edits that only this sync holds.
    pub(crate) fn sheet_edits(&self) -> Option<SheetEdits> {
        let mut edits = SheetEdits::default();
        for (key, value) in &self.desired {
            let differs = self.sheet_value(key) != Some(value);
            // Back to the last match while another value is on its way is an edit too.
            let on_its_way = |pending: &Pending| {
                pending.writes.contains(key) && pending.sent.get(key) != Some(value)
            };
            let reverted = !differs
                && (self.blocked.contains_key(key)
                    || self.pending.as_ref().is_some_and(on_its_way));
            let ours = self.keeps_all_unsent || !KEPT_BY_THE_RUN.contains(&key.as_str());
            if reverted || (differs && ours) {
                edits.values.insert(key.clone(), value.clone());
                edits.names.insert(key.clone(), self.group_name(key));
            }
        }
        edits.max_hp = self.remote.as_ref().map_or(0, |remote| remote.max_hp);
        (!edits.values.is_empty()).then_some(edits)
    }

    /// Only a fresh read may move these into the editor, as conflicts.
    pub(crate) fn restore_edits(&mut self, edits: SheetEdits) {
        let base = self.remote.get_or_insert_with(|| Remote {
            max_hp: edits.max_hp,
            ..Remote::default()
        });
        base.labels.extend(edits.names);
        self.forget_base(edits.values.keys());
        self.desired.extend(edits.values);
        if self.enabled {
            self.start();
        }
    }

    pub(crate) fn discard_edits(&mut self) {
        self.blocked.clear();
        let remote = self.remote.as_ref();
        self.desired = remote.map_or_else(Groups::new, |remote| remote.groups.clone());
    }

    pub fn awaiting_action(&self) -> bool {
        !matches!(self.action, ActionState::Idle)
    }

    pub fn failed_action(&self) -> bool {
        matches!(self.notice, Some(Err(_)))
    }

    /// The read error, unless the failed action already says it.
    pub fn separate_error(&self) -> Option<&str> {
        let said = matches!(&self.notice, Some(Err(words)) if Some(words) == self.error.as_ref());
        self.error.as_deref().filter(|_| !said)
    }

    /// A failed background read, with no unconfirmed write or action to review.
    pub fn read_failed(&self) -> bool {
        self.enabled && self.error.is_some() && !self.dirty() && !self.failed_action()
    }

    pub(crate) fn has_work(&self) -> bool {
        self.busy() || self.pending_work()
    }

    pub(crate) fn retain_for_party(&self) -> bool {
        self.has_work()
            || self.preparing_rest()
            || self.notice.is_some()
            || (self.enabled && self.error.is_some())
    }

    /// What D&D Beyond last confirmed.
    pub fn confirmed(&self) -> Option<&Groups> {
        self.sheet().map(|remote| &remote.groups)
    }

    pub fn ready(&self) -> bool {
        self.enabled && self.sheet().is_some()
    }

    pub fn state(&self) -> SyncState {
        if self.enabled && !self.blocked.is_empty() {
            SyncState::Conflict
        } else if self.stranded() || (!self.enabled && self.unsent_only_here()) {
            SyncState::NotSent
        } else if self.session_lost {
            SyncState::Stopped
        } else if self.error.is_some() {
            SyncState::Error
        } else if !self.enabled {
            SyncState::Off
        } else if !self.fresh {
            SyncState::FirstRead
        } else if self.read_only() {
            SyncState::ReadOnly
        } else if self.writing() || self.dirty() || self.awaiting_action() {
            SyncState::Pending
        } else {
            SyncState::Matching
        }
    }

    pub fn progress(&self) -> Option<&'static str> {
        if self.writing() || matches!(self.action, ActionState::Sent(_)) {
            Some("Waiting for confirmation")
        } else if self.busy() {
            Some("Reading…")
        } else if self.state() == SyncState::Pending {
            Some("Sending changes…")
        } else {
            None
        }
    }

    /// After a failed read, the seconds until the next one.
    pub fn retry_in(&self) -> Option<u64> {
        self.error.as_ref()?;
        let left = self.next?.checked_duration_since(Instant::now())?;
        Some(left.as_secs() + 1)
    }

    /// `Read now`: the next read starts at once, and sends nothing.
    pub fn check_now(&mut self) {
        self.refresh_only = true;
        self.next = None;
    }

    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn dirty(&self) -> bool {
        self.confirmed().is_some_and(|sheet| *sheet != self.desired)
    }

    pub fn record(&self) -> Option<&EntitySnapshot> {
        self.sheet().filter(|_| self.enabled)?.record.as_deref()
    }

    pub fn max_hp(&self) -> Option<i64> {
        self.sheet().map(|remote| remote.max_hp)
    }

    pub fn values(&self) -> &Groups {
        &self.desired
    }

    pub fn set_group(&mut self, key: &str, value: Value) {
        if self.ready()
            && let Some(group) = self.desired.get_mut(key)
            && *group != value
        {
            *group = value;
            self.changed = Some(Instant::now());
        }
    }

    pub fn tick(
        &mut self,
        ctx: &StateContext,
        session: Option<Session>,
        campaign: &str,
        id: &str,
    ) -> Confirmation {
        // Run fixtures set their own reads. Party tests use the real path over a fake transport.
        #[cfg(any(test, feature = "test-support"))]
        if self.simulated || !self.keeps_all_unsent {
            return Confirmation::default();
        }
        if self.session_lost {
            return Confirmation::default();
        }
        let epoch = session.as_ref().map_or(0, Session::epoch);
        let scope = (epoch, campaign.to_owned(), id.to_owned());
        if self.scope.as_ref() != Some(&scope) {
            self.enter_scope(scope);
        }
        let Some(session) = session.filter(|_| self.enabled) else {
            self.stop();
            return Confirmation::default();
        };
        let confirmed = self.poll_exchange();
        let to_send = !self.read_only()
            && self.fresh
            && self.desired.iter().any(|(key, value)| {
                !self.blocked.contains_key(key) && self.sheet_value(key) != Some(value)
            });
        let settled = self
            .changed
            .is_none_or(|at| at.elapsed() >= Duration::from_millis(500));
        let due = self.next.is_none_or(|at| at <= Instant::now())
            || matches!(self.action, ActionState::Queued(_))
            || (to_send && settled);
        if self.pending.is_none() && due {
            if cfg!(any(test, feature = "test-support")) {
                #[cfg(test)]
                if let Some(mut wire) = ctx.take(tests::NETWORK.with((campaign, id))) {
                    self.dispatch(|request, _| {
                        let (sender, receiver) = mpsc::channel();
                        let result = request.send(&mut wire);
                        ctx.set(tests::REPLY.with(id), (wire, sender, result));
                        receiver
                    });
                }
                return confirmed;
            }
            let (campaign, id) = (campaign.to_owned(), id.to_owned());
            self.dispatch(|request, alive| {
                ctx.background(move || request.send_live(session, campaign, id, alive))
            });
        }
        ctx.request_repaint_after(Duration::from_millis(500));
        confirmed
    }

    /// Freeze the values for one exchange, to compare with when its answer comes.
    fn dispatch(&mut self, send: impl FnOnce(Exchange, Weak<()>) -> mpsc::Receiver<Reply>) {
        let action = match std::mem::take(&mut self.action) {
            ActionState::Queued(action) => {
                self.action = ActionState::Sent(action.name());
                Some(action)
            }
            state => {
                self.action = state;
                None
            }
        };
        let request = Exchange {
            baseline: self.sheet().cloned(),
            desired: self.desired.clone(),
            blocked: self.blocked.keys().cloned().collect(),
            read_only: std::mem::take(&mut self.refresh_only),
            action,
        };
        let reads = request.read_only || request.action.is_some();
        let writes = outbound(
            request.baseline.as_ref(),
            &request.desired,
            &request.blocked,
            reads,
        )
        .map(|(_, key, _)| key.clone())
        .collect();
        let alive = Arc::new(());
        self.pending = Some(Pending {
            sent: request.desired.clone(),
            writes,
            receiver: send(request, Arc::downgrade(&alive)),
            _alive: alive,
        });
    }

    /// Settle this request against both the sent value and the latest local edit. A failed
    /// read-back does not tell which value reached the sheet.
    fn poll_exchange(&mut self) -> Confirmation {
        let mut confirmed = Confirmation::default();
        let Some(pending) = self.pending.take() else {
            return confirmed;
        };
        let result = match pending.receiver.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("Combat sync stopped unexpectedly.".into())
            }
            Err(mpsc::TryRecvError::Empty) => {
                self.pending = Some(pending);
                return confirmed;
            }
        };
        let sent = pending.sent;
        let action = match self.action {
            ActionState::Sent(name) => {
                self.action = ActionState::Idle;
                Some(name)
            }
            _ => None,
        };
        let mut wait = INTERVAL;
        match result {
            Ok((outcome, taken)) => {
                confirmed.sheet = outcome.remote.record.clone();
                confirmed.long_rest = matches!(taken, Some(Ok(SheetAction::LongRest { .. })));
                self.accept(outcome, &sent);
                // A success says so until the next read. A failure stays until closed.
                if self.notice.as_ref().is_some_and(Result::is_ok) {
                    self.notice = None;
                }
                if let Some(taken) = taken {
                    self.notice = Some(taken.map(|action| action.name()));
                }
            }
            Err(error) => {
                if action.is_some() {
                    self.notice = Some(Err(error.clone()));
                }
                self.error = Some(error);
                wait = Duration::from_secs(60);
                if let Some(remote) = self.remote.as_ref().filter(|_| self.fresh) {
                    for (key, value) in &self.desired {
                        if remote.groups.get(key) != Some(value) || sent.get(key) != Some(value) {
                            let why =
                                "D&D Beyond may hold this change or not. Read the sheet again.";
                            self.blocked.insert(key.clone(), why.into());
                        }
                    }
                }
            }
        }
        self.next = Some(Instant::now() + wait);
        confirmed
    }

    /// A new sign-in or character starts clean. For the same character, what was last matched
    /// stays: that is how the next read tells the DM's changes from the sheet's.
    fn enter_scope(&mut self, scope: (u64, String, String)) {
        let same_character = self
            .scope
            .as_ref()
            .is_none_or(|old| old.1 == scope.1 && old.2 == scope.2);
        let enabled = self.enabled;
        self.start();
        if !same_character {
            *self = Self {
                keeps_all_unsent: self.keeps_all_unsent,
                ..Self::default()
            };
        }
        self.enabled = enabled;
        self.scope = Some(scope);
    }

    /// True once for each first read, for the run to compare with its own values.
    pub fn take_first_read(&mut self) -> bool {
        std::mem::take(&mut self.first_read)
    }

    pub fn take_matched(&mut self) -> Option<Groups> {
        self.matched.take()
    }

    pub fn hold_conflict(&mut self, key: &str, local: Value) {
        self.desired.insert(key.into(), local);
        self.blocked.insert(key.into(), CHANGED_WHILE_OFF.into());
    }

    /// A change the DM recorded while sync was off. It cannot be sent yet, and it counts.
    pub fn note_while_stopped(&mut self, key: &str, local: Value) {
        self.desired.insert(key.into(), local);
    }

    pub fn use_remote(&mut self, key: &str) {
        self.chose_remote = true;
        self.updated = true;
        match self.sheet_value(key).cloned() {
            Some(value) => self.desired.insert(key.to_owned(), value),
            None => self.desired.remove(key),
        };
        self.blocked.remove(key);
    }

    pub fn keep_local(&mut self, key: &str) {
        self.blocked.remove(key);
        self.changed = None;
        self.next = None;
    }

    fn accept(&mut self, outcome: Outcome, sent: &Groups) {
        let first = !self.fresh;
        let (old, new) = (self.remote.take().unwrap_or_default(), &outcome.remote);
        let sent = if first { &old.groups } else { sent };
        let editable_again = !first && !old.can_edit && new.can_edit;
        let keys: BTreeSet<_> = self.desired.keys().chain(new.groups.keys()).collect();
        for key in keys.into_iter().cloned().collect::<Vec<_>>() {
            let (local, before) = (self.desired.get(&key), old.groups.get(&key));
            let (went, now) = (sent.get(&key), new.groups.get(&key));
            let settled = !outcome.blocked.contains_key(&key) && !self.blocked.contains_key(&key);
            let ours = self.keeps_all_unsent || !KEPT_BY_THE_RUN.contains(&key.as_str());
            let follows = local.is_none()
                || (local == went && settled && (before == went || went == now))
                || (first && before.is_some() && !ours);
            if follows {
                match now {
                    Some(value) => self.desired.insert(key, value.clone()),
                    None => self.desired.remove(&key),
                };
                continue;
            }
            let why = if local == now {
                self.blocked.remove(&key);
                continue;
            } else if first {
                CHANGED_WHILE_OFF
            } else if now.is_none() {
                "This resource is no longer on the sheet."
            } else if editable_again {
                "This sheet is editable again. Choose which values to keep."
            } else if before != now && before != local && went != now {
                "Splat and D&D Beyond both changed this. Choose which to keep."
            } else {
                continue;
            };
            self.blocked.insert(key, why.into());
        }
        self.blocked.extend(outcome.blocked);
        if first {
            self.first_read = true;
            self.matched = Some(old.groups);
        }
        self.remote = Some(outcome.remote);
        self.fresh = true;
        self.error = None;
        self.updated = true;
    }

    pub fn conflict_rows(&self) -> Vec<ConflictRow> {
        let max = self.max_hp().unwrap_or(0);
        let busy = if self.busy() {
            Some(WAIT_FOR_READ)
        } else {
            let failed = self.error.is_some();
            failed.then_some("Wait for a fresh sheet read before choosing.")
        };
        let read_only = self.read_only();
        self.blocked
            .iter()
            .map(|(key, message)| {
                let (splat, sheet) = (self.desired.get(key), self.sheet_value(key));
                let mine = describe_change(key, splat, sheet, max);
                ConflictRow {
                    key: key.clone(),
                    title: format!("{} conflict", self.group_name(key)),
                    message: message.clone(),
                    splat: describe(key, splat, max),
                    beyond: describe(key, sheet, max),
                    use_label: match sheet {
                        None => format!("Discard {mine} in Splat"),
                        _ => format!("Use {} in Splat", describe_change(key, sheet, splat, max)),
                    },
                    keep_label: if read_only {
                        format!("Keep {mine} in Splat only")
                    } else {
                        format!("Send {mine} to D&D Beyond")
                    },
                    busy,
                    keep_blocked: busy.or_else(|| {
                        let gone = sheet.is_none() && !read_only;
                        gone.then_some("The sheet no longer has this.")
                    }),
                }
            })
            .collect()
    }

    /// A group's name on the sheet, where it has one.
    fn group_name(&self, key: &str) -> String {
        match self.remote.as_ref().and_then(|sheet| sheet.labels.get(key)) {
            Some(name) if key.starts_with("creature/") => format!("{name} HP"),
            Some(name) => name.clone(),
            None => group_label(key).into(),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn keep_without_connection(&mut self) {
        self.simulated = true;
    }
    #[cfg(not(any(test, feature = "test-support")))]
    pub fn keep_without_connection(&mut self) {}
}

/// Test builds cannot read a live sheet.
#[cfg(any(test, feature = "test-support"))]
fn simulated_sheet(character: u64, max_hp: i64, damage: i64, can_edit: bool) -> Remote {
    let raw = serde_json::json!({"id":character,"canEdit":can_edit,"removedHitPoints":damage,"temporaryHitPoints":0,"deathSaves":{"successCount":0,"failCount":0},"conditions":[]});
    Remote::from_raw(character, max_hp, &raw).expect("simulated sheet")
}

#[cfg(any(test, feature = "test-support"))]
impl CombatSync {
    /// A sync in a state that test builds cannot read from a live sheet.
    pub fn simulated_state(state: SyncState, character: u64, max_hp: i64, damage: i64) -> Self {
        let mut sync = Self {
            simulated: true,
            enabled: state != SyncState::Off,
            ..Self::default()
        };
        if matches!(state, SyncState::FirstRead | SyncState::Off) {
            return sync;
        }
        let read = simulated_sheet(character, max_hp, damage, state != SyncState::ReadOnly);
        sync.desired = read.groups.clone();
        sync.remote = Some(read);
        sync.fresh = true;
        let mut edit = |more: i64| {
            sync.desired.get_mut("hp").unwrap()["removedHitPoints"] = (damage + more).into();
        };
        match state {
            SyncState::Pending => edit(1),
            SyncState::Conflict => {
                edit(4);
                sync.accept_read(simulated_sheet(character, max_hp, damage + 9, true));
            }
            SyncState::Error => {
                sync.error = Some("Could not read this character from D&D Beyond.".into());
            }
            _ => {}
        }
        sync
    }

    pub fn simulated_conflict(character: u64, max_hp: i64, damage: i64) -> Self {
        Self::simulated_state(SyncState::Conflict, character, max_hp, damage)
    }

    pub fn request(&mut self, action: SheetAction) -> Result<(), &'static str> {
        self.queue_action(action)
    }

    pub fn end_action_notice(&mut self) {
        self.notice = None;
    }

    pub fn stop_simulating(&mut self) {
        self.simulated = false;
    }

    pub fn simulate_read_error(&mut self, error: &str) {
        assert!(!self.busy() && !self.awaiting_action());
        self.check_now();
        self.simulate_failure(error);
    }

    pub fn simulate_lost_action(&mut self) {
        assert!(matches!(self.action, ActionState::Queued(_)));
        self.simulate_failure(
            "No reply about the rest. Check the sheet on D&D Beyond before trying again.",
        );
    }

    pub fn simulate_failure(&mut self, error: &str) -> Option<SheetAction> {
        let mut sent = None;
        self.dispatch(|request, _| {
            sent = request.action;
            let (sender, receiver) = mpsc::channel();
            let _ = sender.send(Err(error.into()));
            receiver
        });
        self.poll_exchange();
        sent
    }

    pub fn simulate_read(&mut self, character: u64, max_hp: i64, damage: i64) {
        self.accept_read(simulated_sheet(character, max_hp, damage, true));
    }

    /// A read of a sheet given in full, in D&D Beyond's own fields.
    pub fn simulate_sheet(&mut self, character: u64, max_hp: i64, sheet: &Value) {
        self.accept_read(Remote::from_raw(character, max_hp, sheet).expect("simulated sheet"));
    }

    /// Hold a real pending read across frames, then return the same sheet.
    pub fn hold_read(&mut self) -> impl FnOnce(&mut Self) + use<> {
        assert!(self.ready() && !self.busy() && !self.awaiting_action());
        let remote = self.remote.clone().unwrap();
        let (sender, receiver) = mpsc::channel();
        self.dispatch(|_, _| receiver);
        move |sync| {
            let pending = sync.pending.take().expect("the pending read");
            drop(sender);
            let blocked = BTreeMap::new();
            sync.accept(Outcome { remote, blocked }, &pending.sent);
        }
    }

    fn accept_read(&mut self, remote: Remote) {
        let sent = self.desired.clone();
        let blocked = BTreeMap::new();
        self.accept(Outcome { remote, blocked }, &sent);
    }

    pub fn conflict_keys(&self) -> Vec<String> {
        self.blocked.keys().cloned().collect()
    }
}

#[cfg(test)]
#[path = "combat_sync/editor_tests.rs"]
mod editor_tests;
#[cfg(test)]
#[path = "combat_sync/tests.rs"]
mod tests;
