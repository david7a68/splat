//! What an act left behind: its words and its Undo, ordered across the stores of one campaign visit.
use super::ResultOrder;
use std::rc::Rc;
use uuid::Uuid;

type UndoFn<W> = Box<dyn FnMut(&mut W) -> Result<(), String>>;
type OfferFn<W> = Rc<dyn Fn(&mut W)>;
/// The one line for an act that did nothing.
const REFUSED: &str = "\0refused";

#[derive(PartialEq)]
enum Kind {
    // These one-way callbacks rely on changed() to protect newer words.
    UntilChanged,
    Checked,
    Swap,
}

/// The key order of a swap, including a press of its button. Both tickets refer
/// to the same change. A new action in any store ends a pending Redo.
#[derive(Clone, Copy, Default)]
struct Position {
    back: Option<ResultOrder>,
    button: Option<(ResultOrder, Option<ResultOrder>)>,
}

impl Position {
    pub fn live(self) -> bool {
        self.back.is_none_or(|at| at == ResultOrder::latest())
    }

    fn applied(self) -> bool {
        self.back.is_none() && self.button.is_none_or(|(_, back)| back.is_some())
    }

    pub fn owns(self, id: ResultOrder) -> bool {
        self.button.is_some_and(|(ticket, _)| ticket == id)
    }

    pub fn key(self, id: ResultOrder, redo: bool) -> Option<ResultOrder> {
        match self.button {
            Some((ticket, None)) => (!redo).then_some(ticket),
            Some((ticket, Some(at)))
                if redo && self.back.is_none() && at == ResultOrder::latest() =>
            {
                Some(ticket)
            }
            _ => (self.back.is_some() == redo && self.live()).then_some(id),
        }
    }

    /// A key moves its ticket. A button that takes back an applied change is a new action.
    pub fn moved(&mut self, key: Option<ResultOrder>) {
        if let Some(key) = key {
            let back = match &mut self.button {
                Some((id, back)) if *id == key => back,
                _ => &mut self.back,
            };
            *back = back.is_none().then(ResultOrder::latest);
        } else {
            let ticket = ResultOrder::step();
            self.button = self.applied().then_some((ticket, None));
            self.back = None;
        }
    }
}

/// The key order and names of one action. Both ordinary results and fight changes
/// keep their payload here, including when the DM takes one back by name.
#[derive(Clone)]
pub struct Step<T> {
    pub id: ResultOrder,
    pub words: String,
    pub undo: Option<String>,
    pub refused: Option<String>,
    position: Position,
    waiting: Option<Position>,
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
        Self {
            id,
            words,
            undo,
            change,
            refused: None,
            position: Position::default(),
            waiting: None,
        }
    }

    pub fn applied(&self) -> bool {
        self.position.applied()
    }
    pub fn live(&self) -> bool {
        self.position.live()
    }
    /// A new branch drops key Redos, while an applied button press remains an action.
    pub fn on_branch(&self) -> bool {
        self.position.back.is_none()
    }
    pub fn owns(&self, id: ResultOrder) -> bool {
        self.id == id || self.position.owns(id)
    }

    pub fn next<'a>(
        steps: impl Iterator<Item = &'a Self>,
        redo: bool,
        after: Option<ResultOrder>,
    ) -> Option<(ResultOrder, &'a str, &'a Self)> {
        let choices = steps.filter_map(|step| {
            let button = step.undo.as_deref()?;
            let id = step.position.key(step.id, redo)?;
            if after.is_some_and(|passed| if redo { id <= passed } else { id >= passed }) {
                return None;
            }
            let name = if id == step.id { &step.words } else { button };
            Some((id, name, step))
        });
        ResultOrder::pick(choices, redo, |s| s.0)
    }

    pub fn moved(&mut self, key: Option<ResultOrder>) {
        self.refused = None;
        self.position.moved(key);
    }
}

pub type Act<W> = Step<ResultLine<W>>;

pub struct ResultLine<W: ?Sized> {
    pub object: String,
    /// The page that shows it, by its object. A new refusal has none until the page opens.
    owner: Option<String>,
    pub dismissed: bool,
    replaced: bool,
    pub offers: Vec<(String, OfferFn<W>)>,
    kind: Kind,
    run: Option<UndoFn<W>>,
}

/// Keep the result and its step together. Call swap once after a change. Capture the object
/// and its old and expected values. Check before writing, then exchange those values on
/// success. Register a new store in the window's table so both keys can reach it.
pub struct Acts<W: ?Sized> {
    here: Vec<Act<W>>,
    campaign: Option<Uuid>,
    open: String,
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

    /// A one-way Undo that expires when the owner reports a change.
    pub fn done(
        &mut self,
        object: impl ToString,
        words: impl Into<String>,
        label: impl Into<String>,
        undo: impl FnMut(&mut W) -> Result<(), String> + 'static,
    ) {
        self.done_at(ResultOrder::step(), object, words, label, undo);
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
        swap: impl FnMut(&mut W) -> Result<(), String> + 'static,
    ) {
        self.swap_at(ResultOrder::step(), object, words, label, swap);
    }

    pub fn swap_at(
        &mut self,
        id: ResultOrder,
        object: impl ToString,
        words: impl Into<String>,
        label: impl Into<String>,
        swap: impl FnMut(&mut W) -> Result<(), String> + 'static,
    ) {
        self.done_at(id, object, words, label, swap);
        self.here.last_mut().unwrap().kind = Kind::Swap;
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
            replaced: false,
            offers: Vec::new(),
            kind,
            run,
        };
        self.here.push(Step::new(id, words, undo, line));
    }

    /// An act that did nothing, and why. It ends at the next act or when the page opens another
    /// object, and leaves every result and its Undo as they are.
    pub fn refuse(&mut self, why: impl Into<String>) {
        self.say(REFUSED, why);
    }

    /// The newest result or refusal shows on the page of `owner`, not of its own object.
    pub fn owned_by(&mut self, owner: impl ToString) {
        if let Some(newest) = self.here.last_mut() {
            newest.owner = Some(owner.to_string());
        }
    }

    /// One more button on the newest result.
    pub fn offer(&mut self, label: impl Into<String>, run: impl Fn(&mut W) + 'static) {
        if let Some(newest) = self.here.last() {
            self.offer_on(newest.object.clone(), label, run);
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

    /// The object changed by other means: its result ends.
    pub fn changed(&mut self, object: impl ToString) {
        let object = object.to_string();
        self.here.retain_mut(|act| {
            if act.object != object {
                return true;
            }
            act.replaced = true;
            act.kind != Kind::UntilChanged
        });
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
            act.dismissed |= act.id == id;
            act.id != id || (act.undo.is_some() && act.refused.is_none())
        });
    }

    /// Saving ends the edits and refusals, but leaves notices for the DM to dismiss.
    pub fn saved(&mut self) {
        self.here
            .retain(|act| act.undo.is_none() && !Self::is_refusal(act));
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
            .filter(|a| a.waiting.is_none() && (a.refused.is_some() || !a.replaced && a.applied()))
    }

    pub fn of(&self, object: impl ToString) -> Option<&Act<W>> {
        let object = object.to_string();
        self.newest_first()
            .find(|act| act.object == object && !act.dismissed)
    }

    /// An unrecorded edit ends keyboard travel past it. The owner still checks its buttons.
    pub fn end_steps(&mut self) {
        self.ended = ResultOrder::step();
    }

    pub fn remove_offer(&mut self, object: &str, label: &str) {
        if let Some(act) = self.here.iter_mut().rev().find(|act| act.object == object) {
            act.offers.retain(|(name, _)| name != label);
        }
    }

    /// Reserve the move now. A failed write puts its button back in the same direction.
    pub fn wait(&mut self, id: ResultOrder) -> bool {
        let act = self
            .here
            .iter_mut()
            .find(|a| a.id == id)
            .expect("the step in progress");
        act.waiting = Some(act.position);
        act.applied()
    }

    pub fn answered(&mut self, id: ResultOrder, why: Option<String>) -> bool {
        let Some(act) = self.here.iter_mut().find(|a| a.id == id) else {
            return false;
        };
        let Some(was) = act.waiting.take() else {
            return false;
        };
        if let Some(why) = why {
            act.position = was;
            act.refused = Some(why);
            act.dismissed = false;
        } else if act.kind != Kind::Swap {
            self.here.retain(|a| a.id != id);
        }
        true
    }

    /// A new step in any store ends the old Redo branch, even if it has since gone.
    pub fn next(&mut self, redo: bool) -> Option<(ResultOrder, &str, &str)> {
        self.next_after(redo, None)
    }

    pub fn next_after(
        &mut self,
        redo: bool,
        after: Option<ResultOrder>,
    ) -> Option<(ResultOrder, &str, &str)> {
        self.here
            .retain(|a| a.refused.is_some() || a.waiting.is_some() || a.live());
        let steps = self
            .here
            .iter()
            .filter(|a| a.id > self.ended && a.refused.is_none() && a.waiting.is_none());
        let (id, name, act) = Step::next(steps, redo, after)?;
        Some((id, name, act.owner.as_deref().unwrap_or(&act.object)))
    }
}

/// Press a result button, including an older one.
pub fn undo<W: ?Sized>(
    world: &mut W,
    acts: impl Fn(&mut W) -> &mut Acts<W>,
    id: ResultOrder,
) -> Option<String> {
    travel(world, acts, id, false)
}

/// A key moves an existing step. A named button can take a step out of order.
pub fn travel<W: ?Sized>(
    world: &mut W,
    acts: impl Fn(&mut W) -> &mut Acts<W>,
    id: ResultOrder,
    by_key: bool,
) -> Option<String> {
    let act = acts(world).here.iter_mut().find(|a| a.owns(id));
    let ready = act.filter(|a| a.waiting.is_none());
    let Some((mut run, original, owner)) =
        ready.and_then(|a| Some((a.run.take()?, a.id, a.owner.clone())))
    else {
        return Some("That change is no longer available.".into());
    };
    let why = run(world).err();
    let acts = acts(world);
    let Some(at) = acts.here.iter().position(|a| a.id == original) else {
        if let Some(why) = &why {
            acts.refuse(why);
            let refusal = acts.here.last_mut()?;
            refusal.id = id;
            refusal.owner = owner;
        }
        return why;
    };
    let act = &mut acts.here[at];
    act.run = Some(run);
    act.refused = why.clone();
    if why.is_some() {
        act.waiting = None;
        act.dismissed = false;
    } else if act.kind == Kind::Swap {
        act.moved(by_key.then_some(id));
    } else {
        ResultOrder::step();
        if act.waiting.is_none() {
            acts.here.remove(at);
        }
    }
    why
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
    fn two_stores_follow_one_list() {
        const LEN: usize = 5;
        #[derive(Default)]
        struct Desk {
            stores: [Acts<Desk>; 2],
            values: [bool; LEN],
        }
        // Each entry in the list flips one value. An older button appends another flip.
        // A refusal drops the entry without changing its value.
        for mut code in 0..7usize.pow(LEN as u32) {
            let moves = [(); LEN].map(|_| {
                let action = code % 7;
                code /= 7;
                action
            });
            let mut desk = Desk::default();
            let mut values = [false; LEN];
            let mut list = Vec::<(ResultOrder, usize, usize)>::new();
            let mut cursor = 0;
            for (slot, action) in moves.into_iter().enumerate() {
                match action {
                    0 | 1 | 5 => {
                        let store = usize::from(action == 1);
                        desk.values[slot] = true;
                        desk.stores[store].swap(slot, "", "Undo", move |desk| {
                            if action == 5 {
                                return Err("Changed.".into());
                            }
                            desk.values[slot] ^= true;
                            Ok(())
                        });
                        values[slot] = true;
                        list.truncate(cursor);
                        list.push((ResultOrder::latest(), store, slot));
                        cursor += 1;
                    }
                    2..=4 => {
                        let target = match action {
                            2 => list[..cursor].last(),
                            3 => list.get(cursor),
                            _ => list[..cursor.saturating_sub(1)]
                                .iter()
                                .find(|e| values[e.2]),
                        };
                        let Some(&(id, store, at)) = target else {
                            continue;
                        };
                        let why = travel(&mut desk, |d| &mut d.stores[store], id, action != 4);
                        assert_eq!(why.is_some(), moves[at] == 5, "{moves:?}");
                        if why.is_some() {
                            list.retain(|e| e.0 != id);
                            cursor -= 1;
                        } else {
                            values[at] ^= true;
                            if action == 4 {
                                list.truncate(cursor);
                                list.push((ResultOrder::latest(), store, at));
                            }
                            if action == 2 {
                                cursor -= 1;
                            } else {
                                cursor += 1;
                            }
                        }
                    }
                    _ => {
                        desk.stores[1].clear();
                        cursor = list[..cursor].iter().filter(|e| e.1 == 0).count();
                        list.retain(|e| e.1 == 0);
                    }
                }
                assert_eq!(desk.values, values, "{moves:?} at {slot}");
                for redo in [false, true] {
                    let keys = desk
                        .stores
                        .iter_mut()
                        .enumerate()
                        .filter_map(|(i, store)| store.next(redo).map(|s| (s.0, i)));
                    let got = ResultOrder::pick(keys, redo, |s| s.0);
                    let want = if redo {
                        list.get(cursor)
                    } else {
                        list[..cursor].last()
                    };
                    assert_eq!(
                        got,
                        want.map(|e| (e.0, e.1)),
                        "{moves:?} at {slot}, redo {redo}"
                    );
                }
            }
        }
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
        world.names.clear();
        world.acts.refuse("Bell needs a name.");
        assert!(Acts::is_refusal(world.acts.newest_first().next().unwrap()));
        assert!(world.acts.of("Bell").unwrap().undo.is_some());
        for _ in 0..2 {
            world.acts.offer_on("Bell", "Look", |_| {});
        }
        let offers = &world.acts.of("Bell").unwrap().offers;
        assert_eq!(offers.len(), 1, "the same button once");
        undo(&mut world, |world| &mut world.acts, ash);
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
