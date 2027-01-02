//! What an act left behind: its words and its Undo, ordered across the stores of one campaign visit.
use super::{HasUndo, ResultOrder};
use splat_campaign::history;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use uuid::Uuid;

type UndoFn<W> = Box<dyn FnMut(&mut W) -> Result<(), String>>;
type OfferFn<W> = Rc<dyn Fn(&mut W)>;
type Offers<W> = Vec<(String, OfferFn<W>)>;
/// The one line for an act that did nothing.
const REFUSED: &str = "\0refused";
/// The tone of a finished act that offers the next steps. A warning and a question have others.
const NEXT_STEPS: super::Tone = super::Tone::Success;

thread_local! {
    /// The last step that refused an Undo and the last that refused a Redo, each with the newest act
    /// then. It stays when the step leaves its store.
    static STUCK: std::cell::Cell<[Option<(ResultOrder, ResultOrder)>; 2]> =
        const { std::cell::Cell::new([None; 2]) };
}

/// How a try of a step ended, by key or by button.
pub fn tried(id: ResultOrder, redo: bool, refused: bool) {
    let mut stuck = STUCK.get();
    let last = &mut stuck[usize::from(redo)];
    if refused {
        *last = Some((id, ResultOrder::latest_with_undo()));
    } else if last.is_some_and(|(stuck, _)| stuck == id) {
        *last = None;
    }
    STUCK.set(stuck);
}

/// The DM pressed for a step that refused, and the keys come to another one. They name it and ask.
/// A new act ends this. When an old act refused its button, Ctrl+Z still takes the newest act at once.
pub fn past_refused(id: ResultOrder, redo: bool) -> bool {
    let newest = ResultOrder::latest_with_undo();
    let passes = |(stuck, then)| stuck != id && then == newest && (redo || id != newest);
    STUCK.get()[usize::from(redo)].is_some_and(passes)
}

/// The DM went on past the step that refused.
pub fn go_past_refused(redo: bool) {
    let mut stuck = STUCK.get();
    stuck[usize::from(redo)] = None;
    STUCK.set(stuck);
}

enum Kind {
    // These one-way callbacks rely on changed() to protect newer words.
    UntilChanged,
    Checked,
    Swap(Redo),
}

/// Each two-way action declares what Undo takes out of the DM's reach.
pub enum Redo {
    NoWords,
    Text(RedoWords),
    Note(RedoWords),
    /// The DM can keep typing until Undo. Supply the removed text with `keep_redo_at`.
    OnUndo,
}

impl Redo {
    pub fn copy(text: impl Into<Arc<str>>) -> Self {
        Self::Text(RedoWords::Copy(text.into()))
    }

    pub fn retry(text: impl Into<Arc<str>>) -> Self {
        Self::Text(RedoWords::Retry(text.into()))
    }
}

impl Kind {
    fn redo_words(&self) -> Option<(&RedoWords, RedoPreview)> {
        let (words, preview) = match self {
            Self::Swap(Redo::Text(words)) => (words, RedoPreview::Excerpt),
            Self::Swap(Redo::Note(words)) => (words, RedoPreview::Named),
            Self::Swap(Redo::NoWords | Redo::OnUndo) | Self::UntilChanged | Self::Checked => {
                return None;
            }
        };
        (!words.text().is_empty()).then_some((words, preview))
    }
}

/// Undo took these words out of the file. The owner can allow another checked
/// attempt, or offer only a copy when the action itself must end.
pub enum RedoWords {
    Retry(Arc<str>),
    /// The step owns the words, but only the original object can take them back.
    RetryWhile(Arc<str>, Weak<()>),
    Copy(Arc<str>),
}

/// A complete note has a name in the result. Its first lines are file properties.
#[derive(Clone, Copy)]
pub enum RedoPreview {
    Excerpt,
    Named,
}

impl RedoWords {
    fn text(&self) -> &Arc<str> {
        match self {
            Self::Retry(text) | Self::RetryWhile(text, _) | Self::Copy(text) => text,
        }
    }

    fn can_retry(&self) -> bool {
        match self {
            Self::Retry(_) => true,
            Self::RetryWhile(_, owner) => owner.strong_count() > 0,
            Self::Copy(_) => false,
        }
    }

    fn advise(&self, why: &mut String) {
        if !self.can_retry() {
            why.push_str(" Copy the text from Recent actions.");
            return;
        }
        // The file repair can end with a system quotation. Keep that detail verbatim.
        let repair = why
            .split_once(" (The system said: ")
            .map_or(why.as_str(), |(s, _)| s);
        if repair.ends_with(" try again.") || repair.ends_with("Try again.") {
            why.insert_str(repair.len() - " again.".len(), " Redo");
        } else if !repair.ends_with("try Redo again.") {
            why.push_str(" Try Redo again or copy the text from Recent actions.");
            return;
        }
        why.push_str(" You can also copy the text from Recent actions.");
    }
}

#[derive(Clone, Copy, Debug)]
enum State {
    Applied,
    /// The owner refused its Undo, and the reason went away then.
    Again(ResultOrder),
    Undone(ResultOrder),
    /// Keep the original Undo time for expiry. Rotate retries by the last attempt.
    RefusedRedo {
        undone: ResultOrder,
        tried: ResultOrder,
    },
    /// The owner can restore this step in place. Neither key can run it meanwhile.
    Suspended,
}

/// The window compares orders across stores, then calls the owner with the original id.
pub struct Choice {
    pub id: ResultOrder,
    /// Two acts can have one place before a letter. Then the later id is newer.
    pub order: ResultOrder,
    pub label: String,
    pub owner: String,
}

/// The key order and names of one action. Both ordinary results and fight changes
/// keep their payload here, including when the DM takes one back by name.
#[derive(Clone, Debug)]
pub struct Step<T> {
    pub id: ResultOrder,
    pub words: String,
    pub undo: Option<String>,
    pub refused: Option<String>,
    place: ResultOrder,
    state: State,
    pub change: T,
}

impl<T> std::ops::Deref for Step<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.change
    }
}

impl<T> std::ops::DerefMut for Step<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.change
    }
}

impl<T> Step<T> {
    pub fn new(id: ResultOrder, words: String, undo: Option<String>, change: T) -> Self {
        if undo.is_some() {
            id.has_undo(false);
        }
        Self {
            id,
            place: id.place(),
            words,
            undo,
            change,
            refused: None,
            state: State::Applied,
        }
    }

    pub fn applied(&self) -> bool {
        matches!(self.state, State::Applied | State::Again(_))
    }

    fn order(&self) -> ResultOrder {
        match self.state {
            State::Applied | State::Suspended => self.place,
            State::Again(when) | State::Undone(when) => when,
            State::RefusedRedo { tried, .. } => tried,
        }
    }

    fn undone(&self) -> Option<ResultOrder> {
        match self.state {
            State::Undone(when) | State::RefusedRedo { undone: when, .. } => Some(when),
            _ => None,
        }
    }

    pub fn live(&self) -> bool {
        self.undone()
            .map_or_else(|| self.applied(), |when| when > ResultOrder::latest())
    }

    pub fn next<'a>(steps: impl Iterator<Item = &'a Self>, redo: bool) -> Option<&'a Self> {
        steps
            .filter(|s| !matches!(s.state, State::RefusedRedo { .. }))
            .filter(|s| s.undo.is_some() && s.applied() != redo && s.live())
            .max_by_key(|s| (s.order(), s.id))
    }

    pub fn choice(&self, owner: &str) -> Choice {
        Choice {
            id: self.id,
            order: self.order(),
            label: self.words.clone(),
            owner: owner.into(),
        }
    }

    pub fn moved(&mut self) {
        self.move_at(ResultOrder::issue());
    }

    fn try_again(&mut self) {
        if !self.applied() {
            return;
        }
        self.refused = None;
        self.state = State::Again(ResultOrder::issue());
    }

    fn move_at(&mut self, when: ResultOrder) {
        self.refused = None;
        self.state = if self.applied() {
            State::Undone(when)
        } else {
            State::Applied
        };
    }
}

pub type Act<W> = Step<ResultLine<W>>;

impl<W: ?Sized> Step<ResultLine<W>> {
    // An older button can still do an Undo after an unrecorded edit.
    // The new Redo starts at that Undo, even if it later needs a retry.
    fn on_keys(&self) -> bool {
        self.undone().unwrap_or(self.id) > self.ended
    }

    /// A refusal changes the retry order, never the time that Undo removed the words.
    fn refuse_redo(&mut self) -> Option<&RedoWords> {
        let undone = self.undone()?;
        if !self.live() {
            return None;
        }
        let (words, _) = self.change.kind.redo_words()?;
        self.state = State::RefusedRedo {
            undone,
            tried: ResultOrder::issue(),
        };
        Some(words)
    }

    fn recovery(&self) -> Option<(&RedoWords, RedoPreview)> {
        if !matches!(self.state, State::RefusedRedo { .. }) || !self.live() {
            return None;
        }
        self.kind.redo_words()
    }

    /// A copy without a retry belongs to the campaign even after its editor closes.
    fn copy_only(&self) -> bool {
        self.recovery().is_some_and(|(words, _)| !words.can_retry())
    }

    fn retry_redo(&self) -> bool {
        self.recovery().is_some_and(|(words, _)| words.can_retry())
            && self.waiting.is_none()
            && self.run.is_some()
    }
}

/// An action that needs both names even when the full label does not fit.
pub struct NamePair {
    pub verb: &'static str,
    pub first: String,
    pub between: &'static str,
    pub second: String,
}

impl NamePair {
    pub fn label(&self) -> String {
        format!(
            "{} {} {} {}",
            self.verb, self.first, self.between, self.second
        )
    }
}

pub struct ResultLine<W: ?Sized> {
    pub object: String,
    /// The page that shows it, by its object. A new refusal has none until the page opens.
    owner: Option<String>,
    pub dismissed: bool,
    /// A warning or a question stays at its object while it needs the DM's attention.
    pub attention: Option<super::Tone>,
    replaced: bool,
    /// The keyboard cutoff travels with this result when its owner moves.
    ended: ResultOrder,
    pub offers: Offers<W>,
    pub pair: Option<Rc<NamePair>>,
    /// Named values needed for a repair. They belong to this attempt alone.
    pub refusal_copies: Vec<(String, String)>,
    /// The separate refusal of a Redo still belongs to the step that failed.
    pub refused_redo_of: Option<ResultOrder>,
    /// The one button that takes something away.
    pub removal: Option<(String, OfferFn<W>)>,
    /// The result that has the next steps now, and the steps that come back with its Undo.
    handed: Option<(ResultOrder, Offers<W>)>,
    kind: Kind,
    /// Reserve the time of an asynchronous move. Only a successful reply moves the step.
    waiting: Option<ResultOrder>,
    run: Option<UndoFn<W>>,
}

impl<W: ?Sized> ResultLine<W> {
    /// Nothing changed the object after this act, so its Undo can work.
    pub fn stands(&self) -> bool {
        !self.replaced
    }

    fn settle(&mut self) {
        if self.attention == Some(NEXT_STEPS) {
            (self.attention, self.dismissed) = (None, true);
        }
    }

    fn withdraw(&mut self, label: &str) {
        let handed = self.handed.iter_mut().map(|(_, offers)| offers);
        for offers in handed.chain([&mut self.offers]) {
            offers.retain(|(other, _)| other != label);
        }
        if self.offers.is_empty() {
            self.settle();
        }
    }
}

/// Keep the result and its step together. Call swap once after a change. Capture the object
/// and its old and expected values. Check before writing, then exchange those values on
/// success. Register a new store in the window's table so both keys can reach it.
pub struct Acts<W: ?Sized> {
    here: Vec<Act<W>>,
    campaign: Option<Uuid>,
    open: String,
    /// Also applies to a late reply for an earlier action.
    ended: ResultOrder,
}

impl<W: ?Sized> Default for Acts<W> {
    fn default() -> Self {
        Self {
            here: Vec::new(),
            campaign: None,
            open: String::new(),
            ended: ResultOrder::default(),
        }
    }
}

impl<W: ?Sized> Acts<W> {
    pub fn campaign(&mut self, id: Option<Uuid>) {
        if id != self.campaign {
            self.clear();
            self.campaign = id;
        }
    }

    /// The page shows `owner` now; called each frame. A new refusal belongs to it, and the
    /// refusal of what was open before ends.
    pub fn open(&mut self, owner: impl ToString) {
        let last = std::mem::replace(&mut self.open, owner.to_string());
        let open = &self.open;
        self.here.retain_mut(|act| {
            let act = &mut act.change;
            let owner = act.owner.get_or_insert_with(|| open.clone());
            act.object != REFUSED || owner == open || *owner != last
        });
    }

    /// The results and the refusal of the objects that a page shows, newest first.
    pub fn shown(&self, on_page: impl Fn(&str) -> bool) -> impl Iterator<Item = &Act<W>> {
        self.newest_first()
            .filter(move |act| act.owner.as_deref().is_none_or(&on_page))
    }

    /// A result with no Undo.
    pub fn say(&mut self, object: impl ToString, words: impl Into<String>) {
        self.push(
            ResultOrder::issue(),
            object.to_string(),
            words.into(),
            Kind::UntilChanged,
            None,
        );
    }

    pub fn warn(&mut self, object: impl ToString, why: impl Into<String>) {
        self.say(object, why);
        self.warn_last();
    }

    /// Keep the reason a batch stopped beside the Undo for the part that succeeded.
    pub fn warn_last(&mut self) {
        if let Some(newest) = self.here.last_mut() {
            newest.attention = Some(super::Tone::Warning);
        }
    }

    pub fn ask(&mut self, object: impl ToString, words: impl Into<String>) {
        self.say(object, words);
        self.here.last_mut().unwrap().attention = Some(super::Tone::Info);
    }

    /// The newest result offers the next steps. It stays on its page, as a question does, until the
    /// last step is taken, the DM closes it or it is settled.
    pub fn ask_next(&mut self) {
        if let Some(newest) = self.here.last_mut().filter(|act| !act.offers.is_empty()) {
            newest.attention = Some(NEXT_STEPS);
        }
    }

    /// The newest result has the next steps of `object` now. Its Undo gives them back.
    pub fn hand_on(&mut self, object: &str) {
        let Some(newest) = self.here.last().map(|act| act.id) else {
            return;
        };
        let asks = |act: &&mut Act<W>| act.object == object && act.attention == Some(NEXT_STEPS);
        for act in self.here.iter_mut().filter(asks) {
            act.handed = Some((newest, std::mem::take(&mut act.offers)));
            act.settle();
        }
    }

    /// No result waits for its next step any more. Each Undo stands with the older results.
    pub fn settle_all(&mut self) {
        self.here.iter_mut().for_each(|act| act.settle());
    }

    /// `id` was undone or done again, and the next steps go with it.
    fn steps_follow(&mut self, id: ResultOrder) {
        let applied = self.applied(id) == Some(true);
        for act in &mut self.here {
            let line = &mut act.change;
            let Some((_, offers)) = line.handed.as_mut().filter(|(to, _)| *to == id) else {
                continue;
            };
            std::mem::swap(offers, &mut line.offers);
            if applied {
                act.settle();
            } else if !act.offers.is_empty() {
                (act.attention, act.dismissed) = (Some(NEXT_STEPS), false);
            }
        }
    }

    /// A one-way Undo that expires when the owner reports a change.
    pub fn done(
        &mut self,
        object: impl ToString,
        words: impl Into<String>,
        label: impl Into<String>,
        undo: impl FnMut(&mut W) -> Result<(), String> + 'static,
    ) {
        self.done_at(ResultOrder::step(HasUndo::Now), object, words, label, undo);
    }

    /// The result of a draft that the DM discarded.
    pub fn discarded(
        &mut self,
        object: impl ToString,
        name: impl AsRef<str>,
        undo: impl FnMut(&mut W) -> Result<(), String> + 'static,
    ) {
        let name = name.as_ref();
        let label = format!("Undo discard of {name}");
        self.done(object, super::discarded_draft(name), label, undo);
    }

    pub fn done_at(
        &mut self,
        id: ResultOrder,
        object: impl ToString,
        words: impl Into<String>,
        label: impl Into<String>,
        undo: impl FnMut(&mut W) -> Result<(), String> + 'static,
    ) {
        self.push(
            id,
            object.to_string(),
            words.into(),
            Kind::UntilChanged,
            Some((label.into(), Box::new(undo))),
        );
    }

    /// A one-way Undo that checks its own payload even after a later act.
    pub fn checked(
        &mut self,
        object: impl ToString,
        words: impl Into<String>,
        label: impl Into<String>,
        undo: impl FnMut(&mut W) -> Result<(), String> + 'static,
    ) {
        self.done(object, words, label, undo);
        self.here.last_mut().unwrap().kind = Kind::Checked;
    }

    pub fn swap(
        &mut self,
        object: impl ToString,
        words: impl Into<String>,
        label: impl Into<String>,
        redo: Redo,
        swap: impl FnMut(&mut W) -> Result<(), String> + 'static,
    ) {
        self.swap_at(
            ResultOrder::step(HasUndo::Now),
            object,
            words,
            label,
            redo,
            swap,
        );
    }

    pub fn swap_at(
        &mut self,
        id: ResultOrder,
        object: impl ToString,
        words: impl Into<String>,
        label: impl Into<String>,
        redo: Redo,
        swap: impl FnMut(&mut W) -> Result<(), String> + 'static,
    ) {
        self.push(
            id,
            object.to_string(),
            words.into(),
            Kind::Swap(redo),
            Some((label.into(), Box::new(swap))),
        );
    }

    /// An Undo can take later words with it. Keep what actually came out.
    pub fn keep_redo_at(&mut self, id: ResultOrder, words: RedoWords) {
        if let Some(act) = self.here.iter_mut().rev().find(|a| a.id == id)
            && let Kind::Swap(redo) = &mut act.kind
        {
            *redo = Redo::Text(words);
        }
    }

    fn push(
        &mut self,
        id: ResultOrder,
        object: String,
        words: String,
        kind: Kind,
        step: Option<(String, UndoFn<W>)>,
    ) {
        self.changed(&object);
        self.changed(REFUSED);
        if step.is_some()
            && let Some((at, _)) = self
                .here
                .iter()
                .enumerate()
                .rev()
                .filter(|(_, a)| a.run.is_some() && a.refused.is_none())
                .nth(99)
        {
            self.here.remove(at);
        }
        let (undo, run) = step.unzip();
        let line = ResultLine {
            owner: (object != REFUSED).then(|| object.clone()),
            object,
            dismissed: false,
            attention: None,
            replaced: false,
            ended: self.ended,
            offers: Vec::new(),
            pair: None,
            refusal_copies: Vec::new(),
            refused_redo_of: None,
            removal: None,
            handed: None,
            kind,
            waiting: None,
            run,
        };
        self.here.push(Step::new(id, words, undo, line));
    }

    /// Takes done acts away, because the next one says them too. False when one of them is not
    /// there to take: then all stay.
    pub fn retract(&mut self, ids: &[ResultOrder]) -> bool {
        let done = |act: &&Act<W>| act.applied() && act.refused.is_none() && ids.contains(&act.id);
        let all = self.here.iter().filter(done).count() == ids.len();
        if all {
            self.here.retain(|act| !ids.contains(&act.id));
        }
        all
    }

    /// An act that did nothing, and why. It ends at the next act or Undo, or when the page opens
    /// another object, and leaves every result and its Undo as they are.
    pub fn refuse(&mut self, why: impl Into<String>) {
        self.say(REFUSED, why);
    }

    /// The newest result or refusal shows on the page of `owner`, not of its own object.
    pub fn owned_by(&mut self, owner: impl ToString) {
        if let Some(newest) = self.here.last_mut() {
            newest.owner = Some(owner.to_string());
        }
    }

    /// The last step that still needs this owner, including hidden results and pending Redo.
    pub fn last_step_for(&self, owner: Option<&str>) -> Option<ResultOrder> {
        self.here
            .iter()
            .rev()
            .find(|act| {
                owner.is_none_or(|key| act.owner.as_deref() == Some(key))
                    && act.undo.is_some()
                    && act.live()
                    && (act.applied() || act.on_keys())
            })
            .map(|act| act.id)
    }

    /// Move an owner's results with it, including the original order and the Undo payloads.
    pub fn move_owner(&mut self, owner: impl ToString, to: &mut Self) {
        let owner = owner.to_string();
        let mine = self.here.extract_if(.., |act| {
            act.owner.as_ref() == Some(&owner) && !act.copy_only()
        });
        to.here.extend(mine);
        to.here.sort_by_key(|act| act.id);
    }

    /// Keep completed copies in reach when the owner closes or parks an editor.
    /// Only the campaign store needs them. Its keyboard history stays as it was.
    pub fn move_copies(&mut self, to: &mut Self) {
        let before = to.here.len();
        to.here
            .extend(self.here.extract_if(.., |act| act.copy_only()));
        if to.here.len() != before {
            to.here.sort_by_key(|act| act.id);
        }
    }

    /// One more button on the newest result.
    pub fn offer(&mut self, label: impl Into<String>, run: impl Fn(&mut W) + 'static) {
        if let Some(newest) = self.here.last() {
            self.offer_on(newest.object.clone(), label, run);
        }
    }

    /// The two names on a result's action keep their own space.
    pub fn offer_pair(&mut self, pair: NamePair, run: impl Fn(&mut W) + 'static) {
        self.offer(pair.label(), run);
        if let Some(newest) = self.here.last_mut() {
            newest.pair = Some(Rc::new(pair));
        }
    }

    /// A button on the newest result that takes something away. It stands last.
    pub fn offer_removal(&mut self, label: impl Into<String>, run: impl Fn(&mut W) + 'static) {
        if let Some(newest) = self.here.last_mut() {
            newest.removal = Some((label.into(), Rc::new(run)));
        }
    }

    /// More words for the newest line, if that is the result of `object`.
    pub fn add_words(&mut self, object: &str, words: &str) -> bool {
        let newest = self.newest_first().next();
        let newest = newest.filter(|act| act.object == object && !act.dismissed);
        let Some(id) = newest.map(|act| act.id) else {
            return false;
        };
        let mut acts = self.here.iter_mut();
        if let Some(act) = acts.find(|act| act.id == id && !act.words.ends_with(words)) {
            act.words = format!("{} {words}", act.words);
        }
        true
    }

    /// The object of this act has another name now. The label of its Undo ends with the name.
    pub fn rename(&mut self, id: ResultOrder, old: &str, new: &str) {
        if let Some(act) = self.here.iter_mut().find(|act| act.id == id) {
            let quoted = |name: &str| format!("“{name}”");
            act.words = act.words.replacen(&quoted(old), &quoted(new), 1);
            act.undo = act.undo.take().map(|undo| match undo.strip_suffix(old) {
                Some(verb) => format!("{verb}{new}"),
                None => undo,
            });
        }
    }

    /// Take the button off each result of `object`.
    pub fn withdraw(&mut self, object: &str, label: &str) {
        for act in self.here.iter_mut().filter(|act| act.object == object) {
            act.withdraw(label);
        }
    }

    /// Take the button off each result that has it.
    pub fn withdraw_all(&mut self, label: &str) {
        for act in &mut self.here {
            act.withdraw(label);
        }
    }

    /// One more button on the result of `object`. The same label again replaces it.
    pub fn offer_on(
        &mut self,
        object: impl ToString,
        label: impl Into<String>,
        run: impl Fn(&mut W) + 'static,
    ) {
        let (object, label) = (object.to_string(), label.into());
        if let Some(act) = self.here.iter_mut().rev().find(|act| act.object == object) {
            act.offers.retain(|(other, _)| *other != label);
            act.offers.push((label, Rc::new(run)));
        }
    }

    /// Redo may bring back a result replaced by a later step on the same object.
    /// Set its words and buttons by ticket, even when a newer step still waits for Redo.
    pub fn show_result(&mut self, id: ResultOrder) -> Option<&mut Act<W>> {
        let act = self.here.iter_mut().find(|a| a.id == id)?;
        act.replaced = false;
        act.dismissed = false;
        Some(act)
    }

    /// The object changed by other means: its result ends.
    pub fn changed(&mut self, object: impl ToString) {
        let object = object.to_string();
        self.here.retain_mut(|act| {
            if act.object != object {
                return true;
            }
            act.replaced = true;
            !matches!(act.kind, Kind::UntilChanged)
        });
    }

    /// Remove the result and any old retry advice when its owner leaves.
    /// The step keeps the words for Copy even after the owner is gone.
    pub fn object_gone(&mut self, object: &str) {
        self.changed(object);
        self.here
            .retain(|act| !Self::is_refusal(act) || act.owner.as_deref() != Some(object));
    }

    /// The object has other words now, so no act on it can be undone or made again.
    pub fn end(&mut self, object: impl ToString) {
        let object = object.to_string();
        self.here
            .retain(|act| act.object != object || act.copy_only());
    }

    pub fn is_refusal(act: &Act<W>) -> bool {
        act.object == REFUSED
    }

    pub fn refusal(&self) -> Option<&str> {
        self.of(REFUSED).map(|act| act.words.as_str())
    }

    pub fn take_refusal(&mut self) -> Option<String> {
        let why = self.refusal().map(str::to_owned);
        self.changed(REFUSED);
        why
    }

    /// The DM closes a line. One with an Undo goes under the older results.
    pub fn dismiss(&mut self, id: ResultOrder) {
        self.here.retain_mut(|act| {
            if act.id == id {
                act.settle();
                act.dismissed = true;
            }
            act.id != id || (act.undo.is_some() && act.refused.is_none())
        });
    }

    /// Saving ends the edits and refusals, but leaves notices for the DM to dismiss.
    pub fn saved(&mut self) {
        self.here
            .retain(|act| act.copy_only() || act.undo.is_none() && !Self::is_refusal(act));
    }

    /// Every object changed by other means. A step that checks its own values stays for the keys,
    /// and gives its reason there.
    pub fn all_changed(&mut self) {
        self.here.retain_mut(|act| {
            act.replaced = true;
            !matches!(act.kind, Kind::UntilChanged) && act.refused.is_none()
        });
    }

    /// The owner can do an Undo now that it refused before. Ctrl+Z takes it first.
    pub fn try_again(&mut self, id: ResultOrder) {
        if let Some(act) = self.here.iter_mut().find(|act| act.id == id) {
            act.try_again();
        }
    }

    /// One change can resolve several Undo refusals. Check the affected reasons in order so
    /// the keys take the newest step first. Keep the reason if the step must still wait.
    pub fn recheck_refusals<'a>(
        &mut self,
        reasons: &[&str],
        check: impl Fn(&str) -> Option<&'a str>,
    ) {
        for act in &mut self.here {
            if !act.applied() || act.waiting.is_some() {
                continue;
            }
            let Some(old) = act.refused.as_deref().filter(|why| reasons.contains(why)) else {
                continue;
            };
            match check(&act.object) {
                None => act.try_again(),
                Some(now) if now != old => act.refused = Some(now.to_owned()),
                Some(_) => {}
            }
        }
    }

    /// The reason of a refused Undo is there again, and no press of the DM met it.
    pub fn refuse_again(&mut self, id: ResultOrder, why: impl Into<String>) {
        if let Some(act) = self.here.iter_mut().find(|act| act.id == id) {
            act.refused = Some(why.into());
        }
    }

    /// A step whose entry disappeared can no longer be undone. An Undo in progress
    /// reports its reason as a refusal, with no button to try the same step again.
    pub fn forget(&mut self, id: ResultOrder) {
        self.here.retain(|act| act.id != id);
    }

    /// The file changed. End all its old steps together, keeping every live
    /// copy even when the step that discovered the change was an Undo.
    pub fn forget_before(&mut self, when: ResultOrder) {
        self.here
            .retain_mut(|act| act.id > when || act.refuse_redo().is_some());
    }

    /// Every object of the open campaign changed by other means.
    pub fn clear(&mut self) {
        self.here.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.newest_first().next().is_none()
    }

    pub fn newest_first(&self) -> impl Iterator<Item = &Act<W>> {
        self.here
            .iter()
            .rev()
            .filter(|a| a.applied() && a.waiting.is_none() && (a.refused.is_some() || !a.replaced))
    }

    /// Refresh the live parts of a result without reopening it or changing an Undo refusal.
    pub fn current_mut(&mut self) -> impl Iterator<Item = &mut Act<W>> {
        self.here.iter_mut().filter(|act| {
            act.applied() && act.stands() && act.refused.is_none() && act.waiting.is_none()
        })
    }

    /// Include steps whose buttons can return after Redo or a refused Undo.
    pub fn undo_labels(&mut self) -> impl Iterator<Item = (ResultOrder, &mut String)> {
        self.here
            .iter_mut()
            .filter_map(|act| Some((act.id, act.undo.as_mut()?)))
    }

    /// False after an Undo of this act, until Redo. None when the history no longer has it.
    pub fn applied(&self, id: ResultOrder) -> Option<bool> {
        self.here.iter().find(|a| a.id == id).map(Step::applied)
    }

    /// Whether this step can still bring its object back, even before the
    /// next keyboard command removes expired Redos.
    pub fn pending_redo(&self, id: ResultOrder) -> bool {
        self.pending_redos().any(|act| act.id == id)
    }

    /// Named Undo can leave any action for this owner waiting for Redo.
    pub fn owner_has_redo(&self, owner: &str) -> bool {
        self.pending_redos()
            .any(|act| act.owner.as_deref() == Some(owner))
    }

    fn pending_redos(&self) -> impl Iterator<Item = &Act<W>> {
        self.here
            .iter()
            .filter(|act| act.on_keys() && !act.applied() && act.live())
    }

    /// A dismissed or replaced result can still be the latest change to an object.
    pub fn changed_since(&self, object: &str, id: ResultOrder) -> bool {
        self.here
            .iter()
            .any(|act| act.id > id && act.object == object && act.applied())
    }

    /// Keep the original place in history while a draft or file lacks the
    /// words needed for Undo. This is not a Redo for the window.
    pub fn set_suspended(&mut self, id: ResultOrder, suspended: bool) {
        let Some(act) = self.here.iter_mut().find(|a| a.id == id) else {
            return;
        };
        act.state = match (suspended, act.state) {
            (true, State::Applied | State::Again(_)) => State::Suspended,
            (false, State::Suspended) => State::Applied,
            _ => return,
        };
        act.refused = None;
        self.steps_follow(id);
    }

    pub fn of(&self, object: impl ToString) -> Option<&Act<W>> {
        let object = object.to_string();
        self.newest_first()
            .find(|act| act.object == object && !act.dismissed)
    }

    /// An unrecorded edit ends keyboard travel past it. The owner still checks its buttons.
    pub fn end_steps(&mut self) {
        self.ended = ResultOrder::step(HasUndo::No("the older steps end here"));
        for act in &mut self.here {
            act.ended = self.ended;
        }
    }

    /// Reserve the order now. Tell the writer whether this is an Undo.
    pub fn wait(&mut self, id: ResultOrder) -> bool {
        let act = self
            .here
            .iter_mut()
            .find(|a| a.id == id)
            .expect("the step in progress");
        act.waiting = Some(ResultOrder::issue());
        act.applied()
    }

    /// A refused Redo never shows the old result or its Undo. Where the step
    /// owns words, keep it apart from the message that the DM can dismiss.
    pub fn blocked(&mut self, id: ResultOrder, why: impl Into<String>) {
        self.block(id, &mut why.into());
    }

    /// An Undo keeps its result. A Redo gives the refusal a separate result ID.
    fn block(&mut self, id: ResultOrder, why: &mut String) -> ResultOrder {
        let Some(at) = self.here.iter().position(|a| a.id == id) else {
            return id;
        };
        let act = &mut self.here[at];
        tried(id, !act.applied(), true);
        act.waiting = None;
        if act.applied() {
            act.refused = Some(why.clone());
            act.dismissed = false;
            id
        } else {
            let owner = act.owner.clone();
            let copies = std::mem::take(&mut act.refusal_copies);
            if let Some(words) = act.refuse_redo() {
                words.advise(why);
            } else {
                self.here.remove(at);
            }
            self.refuse(why.as_str());
            let refusal = self.here.last_mut().unwrap();
            refusal.refusal_copies = copies;
            refusal.refused_redo_of = Some(id);
            if let Some(owner) = owner {
                self.owned_by(owner);
            }
            self.here.last().unwrap().id
        }
    }

    pub fn answered(&mut self, id: ResultOrder, why: Option<String>) -> bool {
        let Some(act) = self.here.iter_mut().find(|a| a.id == id) else {
            return false;
        };
        let Some(when) = act.waiting.take() else {
            return false;
        };
        if let Some(why) = why {
            self.blocked(id, why);
            return true;
        }
        tried(id, !act.applied(), false);
        if matches!(act.kind, Kind::Swap(_)) {
            act.move_at(when);
            self.steps_follow(id);
        } else {
            self.here.retain(|a| a.id != id);
        }
        true
    }

    /// The newest step that refused its Undo and still has the button. With nothing else left, the
    /// key tries it again as the button does. An edit after the step ends this, as it ends `next`.
    pub fn refused(&self) -> Option<Choice> {
        let mut acts = self.newest_first().filter(|act| act.on_keys());
        let act =
            acts.find(|act| act.refused.is_some() && act.undo.is_some() && act.run.is_some())?;
        Some(act.choice(act.owner.as_deref().unwrap_or(&act.object)))
    }

    /// Only after all ordinary Redos. The oldest refusal goes first so one
    /// unusable file cannot keep another step out of reach.
    pub fn refused_redo(&self) -> Option<Choice> {
        let act = self
            .here
            .iter()
            .filter(|act| act.on_keys() && act.retry_redo())
            .min_by_key(|act| act.order())?;
        Some(act.choice(act.owner.as_deref().unwrap_or(&act.object)))
    }

    pub fn copies(&self) -> impl Iterator<Item = (ResultOrder, &str, &Arc<str>, RedoPreview)> {
        self.here.iter().filter_map(|act| {
            let (words, preview) = act.recovery()?;
            Some((act.id, act.words.as_str(), words.text(), preview))
        })
    }

    pub fn next(&mut self, redo: bool) -> Option<Choice> {
        self.here
            .retain(|a| a.waiting.is_some() || a.live() || matches!(a.state, State::Suspended));
        let steps = self
            .here
            .iter()
            .filter(|a| a.on_keys() && a.refused.is_none() && a.waiting.is_none());
        let act = Step::next(steps, redo)?;
        Some(act.choice(act.owner.as_deref().unwrap_or(&act.object)))
    }
}

/// The original result may no longer be true.
pub fn refused_undo(why: &str, previous: &str) -> String {
    format!("{why} Earlier result (Undo failed) · {previous}")
}

/// Both keys and named buttons move the same step.
pub fn undo<W: ?Sized>(
    world: &mut W,
    acts: impl Fn(&mut W) -> &mut Acts<W>,
    id: ResultOrder,
) -> Option<String> {
    undo_result(world, acts, id).map(|(_, why)| why)
}

/// Give the keyboard the ID of the refusal so a pane can show it instead.
pub fn undo_result<W: ?Sized>(
    world: &mut W,
    acts: impl Fn(&mut W) -> &mut Acts<W>,
    id: ResultOrder,
) -> Option<(ResultOrder, String)> {
    let act = acts(world).here.iter_mut().find(|a| a.id == id);
    let ready = act.filter(|a| match a.state {
        State::Suspended => false,
        State::RefusedRedo { .. } => a.retry_redo(),
        _ => a.waiting.is_none(),
    });
    let parts = ready.and_then(|a| {
        let run = a.run.take()?;
        a.refusal_copies.clear();
        Some((run, a.owner.clone(), !a.applied()))
    });
    let Some((mut run, owner, redo)) = parts else {
        return Some((id, "That change is no longer available.".into()));
    };
    acts(world).changed(REFUSED);
    let why = history::undo(|| run(world)).err();
    let acts = acts(world);
    let Some(at) = acts.here.iter().position(|a| a.id == id) else {
        tried(id, redo, why.is_some());
        if let Some(why) = &why {
            acts.refuse(why);
            let refusal = acts.here.last_mut()?;
            refusal.id = id;
            refusal.owner = owner;
        }
        return why.map(|why| (id, why));
    };
    let act = &mut acts.here[at];
    act.run = Some(run);
    if let Some(mut why) = why {
        return Some((acts.block(id, &mut why), why));
    }
    if act.waiting.is_none() {
        tried(id, redo, false);
        if matches!(act.kind, Kind::Swap(_)) {
            act.moved();
            acts.steps_follow(id);
        } else {
            acts.here.remove(at);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct World {
        names: Vec<&'static str>,
        acts: Acts<World>,
    }

    fn remove(world: &mut World, name: &'static str) {
        world.names.retain(|other| *other != name);
        world.acts.done(
            name,
            format!("Removed “{name}”."),
            format!("Undo remove {name}"),
            move |world| {
                if world.names.contains(&name) {
                    return Err(format!("{name} is back already."));
                }
                world.names.push(name);
                Ok(())
            },
        );
    }

    #[test]
    fn a_new_name_goes_to_the_end_of_the_undo_label() {
        let mut world = World::default();
        remove(&mut world, "U");
        let id = world.acts.newest_first().next().unwrap().id;
        for (old, new) in [("U", "Um"), ("Um", "Umber")] {
            world.acts.rename(id, old, new);
        }
        let act = world.acts.newest_first().next().unwrap();
        let words = (&*act.words, act.undo.as_deref());
        assert_eq!(words, ("Removed “Umber”.", Some("Undo remove Umber")));
    }

    #[test]
    fn three_stores_follow_done_and_undone() {
        #[derive(Default)]
        struct Desk {
            stores: [Acts<Desk>; 2],
            fight: Vec<Step<()>>,
        }
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Action {
            Swap,
            Once,
            Refuse,
            RefuseRedo,
            Locked,
            Late,
            Fight,
        }
        use Action::*;
        #[derive(Clone, Copy, PartialEq, Eq)]
        struct Entry {
            at: usize,
            store: usize,
            id: ResultOrder,
            action: Action,
        }

        // The reference keeps applied steps in creation order and undone steps in
        // press order. A reserved move is invisible until its answer comes.
        for seed in 1..=400u64 {
            let mut random = seed;
            let mut draw = |n: usize| {
                random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
                (random >> 32) as usize % n
            };
            let mut desk = Desk::default();
            let (mut done, mut undone, mut pending) = (
                Vec::<Entry>::new(),
                Vec::<Entry>::new(),
                Vec::<Entry>::new(),
            );
            for at in 0..60 {
                let press = draw(17);
                let store = draw(2);
                match press {
                    0..=6 => {
                        let action = [Swap, Once, Refuse, Late, Fight, RefuseRedo, Locked][press];
                        let id = ResultOrder::step(HasUndo::Now);
                        let words = at.to_string();
                        let acts = &mut desk.stores[store];
                        if action == Fight {
                            desk.fight.retain(Step::applied);
                            desk.fight
                                .push(Step::new(id, words, Some("Undo".into()), ()));
                        } else if action == Once {
                            acts.done_at(id, at, words, "Undo", |_| Ok(()));
                        } else {
                            let mut back = false;
                            acts.swap_at(id, at, words, "Undo", Redo::NoWords, move |d| {
                                if action == Refuse || action == RefuseRedo && back {
                                    return Err("Changed.".into());
                                }
                                back = true;
                                if action == Late {
                                    d.stores[store].wait(id);
                                }
                                Ok(())
                            });
                        }
                        done.push(Entry {
                            at,
                            store,
                            id,
                            action,
                        });
                        undone.clear();
                    }
                    7 => {
                        // A dice roll has no Undo.
                        ResultOrder::step(HasUndo::No("a roll"));
                        undone.clear();
                    }
                    8..=13 => {
                        let redo = matches!(press, 10 | 11);
                        let list = if redo { &mut undone } else { &mut done };
                        let mut available = list.iter().copied().filter(|e| !pending.contains(e));
                        let target = if press >= 12 {
                            let last = list.iter().rfind(|e| e.action == Fight);
                            let buttons =
                                available.filter(|e| e.action != Fight || Some(e) == last);
                            let buttons: Vec<_> = buttons.collect();
                            buttons.get(draw(buttons.len().max(1))).copied()
                        } else {
                            available.next_back()
                        };
                        if let Some(e) = target {
                            list.retain(|v| *v != e);
                            if e.action == Fight {
                                let step = desk.fight.iter_mut().find(|s| s.id == e.id).unwrap();
                                step.moved();
                            } else if e.action == Locked {
                                let acts = &mut desk.stores[e.store];
                                acts.blocked(e.id, "Locked.");
                                let act = acts.of(e.at).unwrap();
                                assert!(act.undo.is_some() && act.refused.is_some());
                            } else {
                                let why = undo(&mut desk, |d| &mut d.stores[e.store], e.id);
                                assert_eq!(
                                    why.is_some(),
                                    e.action == Refuse || e.action == RefuseRedo && redo
                                );
                            }
                            if e.action == Late {
                                pending.push(e);
                            }
                            if redo && e.action == RefuseRedo {
                                let acts = &desk.stores[e.store];
                                assert_eq!(acts.refusal(), Some("Changed."));
                                assert!(acts.of(e.at).is_none());
                            } else if redo {
                                done.insert(done.partition_point(|v| v.at < e.at), e);
                            } else if !matches!(e.action, Once | Refuse | Locked) {
                                undone.push(e);
                            }
                        }
                    }
                    14 | 15 if !pending.is_empty() => {
                        let e = pending.remove(draw(pending.len()));
                        let failed = press == 15;
                        assert!(
                            desk.stores[e.store].answered(e.id, failed.then(|| "Failed.".into()))
                        );
                        if failed {
                            let acts = &desk.stores[e.store];
                            if let Some(act) = acts.of(e.at) {
                                assert!(act.applied() && act.refused.is_some());
                            } else {
                                assert_eq!(acts.refusal(), Some("Failed."));
                            }
                            done.retain(|v| *v != e);
                            undone.retain(|v| *v != e);
                        }
                    }
                    16 => {
                        desk.stores[store].clear();
                        for list in [&mut done, &mut undone, &mut pending] {
                            list.retain(|v| v.action == Fight || v.store != store);
                        }
                    }
                    _ => {}
                }
                for (redo, list) in [(false, &done), (true, &undone)] {
                    let keys = desk.stores.iter_mut().filter_map(|s| s.next(redo));
                    let fight = Step::next(desk.fight.iter(), redo).map(|s| s.choice(""));
                    let got = keys.chain(fight).max_by_key(|s| s.order).map(|s| s.label);
                    let expected = list
                        .iter()
                        .rfind(|e| !pending.contains(e))
                        .map(|e| e.at.to_string());
                    assert_eq!(got, expected, "walk {seed}, press {at}, redo {redo}");
                }
            }
        }
    }

    #[test]
    fn a_named_undo_after_an_edit_starts_a_new_redo() {
        let mut world = World::default();
        world.names.push("Ash");
        world.acts.swap(
            "Ash",
            "Added Ash.",
            "Undo add",
            Redo::retry("Ash"),
            |world| {
                if world.names.contains(&"Ash") {
                    world.names.retain(|name| *name != "Ash");
                    Ok(())
                } else {
                    Err("Cannot add Ash.".into())
                }
            },
        );
        let ash = world.acts.of("Ash").unwrap().id;
        let mut other = Acts::<World>::default();
        other.done("Birch", "Added Birch.", "Undo add", |_| Ok(()));
        let birch = other.of("Birch").unwrap().id;
        world.names.push("Bell");
        world.acts.end_steps();
        // Moving an expired step must neither block its neighbour nor revive it.
        world.acts.move_owner("Ash", &mut other);
        assert_eq!(other.next(false).map(|step| step.id), Some(birch));
        other.move_owner("Birch", &mut world.acts);
        assert!(other.next(false).is_none());
        assert_eq!(world.acts.next(false).map(|step| step.id), Some(birch));
        world.acts.move_owner("Birch", &mut other);
        other.move_owner("Ash", &mut world.acts);
        assert!(world.acts.next(false).is_none());
        assert_eq!(undo(&mut world, |world| &mut world.acts, ash), None);
        assert_eq!(world.names, ["Bell"]);
        assert_eq!(world.acts.next(true).map(|step| step.id), Some(ash));
        assert!(world.acts.pending_redo(ash));
        assert_eq!(world.acts.last_step_for(None), Some(ash));
        let why = undo(&mut world, |world| &mut world.acts, ash).unwrap();
        assert!(why.contains("Cannot add Ash."));
        assert_eq!(world.acts.refused_redo().map(|step| step.id), Some(ash));
        assert!(world.acts.pending_redo(ash));
        assert_eq!(world.acts.last_step_for(None), Some(ash));
        assert_eq!(world.names, ["Bell"]);
        world.acts.end_steps();
        assert!(world.acts.refused_redo().is_none());
        assert!(!world.acts.pending_redo(ash));
        assert_eq!(world.acts.last_step_for(None), None);
    }

    #[test]
    fn one_way_results_and_refusals_belong_to_their_owner() {
        let mut world = World {
            names: vec!["Ash", "Bell"],
            ..Default::default()
        };
        remove(&mut world, "Ash");
        remove(&mut world, "Bell");
        let ash = world.acts.of("Ash").unwrap().id;
        assert!(world.acts.newest_first().next().unwrap().object == "Bell");
        world.names.push("Ash");
        undo(&mut world, |world| &mut world.acts, ash);
        assert_eq!(
            world.acts.of("Ash").unwrap().refused.as_deref(),
            Some("Ash is back already.")
        );
        // The key can try it again until an edit. The button stays.
        assert_eq!(world.acts.refused().map(|act| act.id), Some(ash));
        world.acts.end_steps();
        assert!(world.acts.refused().is_none());
        assert!(world.acts.of("Ash").unwrap().undo.is_some());
        world.names.clear();
        world.acts.refuse("Bell needs a name.");
        assert!(Acts::is_refusal(world.acts.newest_first().next().unwrap()));
        assert!(world.acts.of("Bell").unwrap().undo.is_some());
        for _ in 0..2 {
            world.acts.offer_on("Bell", "Look", |_| {});
        }
        let offers = &world.acts.of("Bell").unwrap().offers;
        assert_eq!(offers.len(), 1, "the same button once");
        world.acts.refuse("Bell needs a name.");
        undo(&mut world, |world| &mut world.acts, ash);
        assert_eq!(world.acts.refusal(), None);
        assert_eq!(world.names, ["Ash"]);
        assert!(world.acts.of("Ash").is_none() && world.acts.of("Bell").is_some());
        world.acts.say("Bell", "Bell rang.");
        assert_eq!(world.acts.newest_first().count(), 1);
        world.acts.changed("Bell");
        assert!(world.acts.is_empty());

        let first = Some(Uuid::from_u128(1));
        world.acts.campaign(first);
        remove(&mut world, "Ash");
        world.acts.campaign(None);
        world.acts.campaign(first);
        assert!(world.acts.is_empty());

        // The result ended in the attempt: the page of the object says why.
        world.acts.done("Bell", "Bell rang.", "Undo", |world| {
            world.acts.clear();
            Err("Bell changed.".into())
        });
        let bell = world.acts.of("Bell").unwrap().id;
        undo(&mut world, |world| &mut world.acts, bell);
        let on = |world: &World, page: &str| world.acts.shown(|owner| owner == page).count();
        assert_eq!(world.acts.refusal(), Some("Bell changed."));
        assert_eq!((on(&world, "Bell"), on(&world, "Ash")), (1, 0));
        // A refusal belongs to what is open, and ends when the page opens another object.
        world.acts.open("Ash");
        world.acts.refuse("Ash needs a name.");
        world.acts.open("Ash");
        assert_eq!((on(&world, "Bell"), on(&world, "Ash")), (0, 1));
        world.acts.open("Bell");
        assert_eq!(world.acts.refusal(), None);
    }
}
