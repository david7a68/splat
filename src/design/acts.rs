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

#[derive(Default)]
struct Ticket {
    id: ResultOrder,
    // The latest issued step when this ticket was taken back.
    back: Option<ResultOrder>,
}

pub struct Act<W: ?Sized> {
    /// Later acts have larger ids, across all stores: Ctrl+Z takes the largest.
    pub id: ResultOrder,
    pub object: String,
    /// The page that shows it, by its object. A new refusal has none until `Acts::open`.
    owner: Option<String>,
    pub words: String,
    /// The Undo's whole label, `Undo delete Ash Wolf`.
    pub undo: Option<String>,
    /// Why the last press of Undo did nothing.
    pub refused: Option<String>,
    /// The DM closed it. Its Undo stays under the older results.
    pub dismissed: bool,
    replaced: bool,
    /// More buttons beside Undo, by label.
    pub offers: Vec<(String, OfferFn<W>)>,
    kind: Kind,
    run: Option<UndoFn<W>>,
    back: Option<ResultOrder>,
    // Taking this act back by button is itself an act, sharing the same swap.
    button: Option<Ticket>,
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
        self.done_at(ResultOrder::issue(), object, words, label, undo);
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
            id.publish(),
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
        self.swap_at(ResultOrder::issue(), object, words, label, swap);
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
        self.here.push(Act {
            id,
            owner: (object != REFUSED).then(|| object.clone()),
            object,
            words,
            undo,
            refused: None,
            dismissed: false,
            replaced: false,
            offers: Vec::new(),
            kind,
            run,
            back: None,
            button: None,
        });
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

    /// Every object of the open campaign changed by other means.
    pub fn clear(&mut self) {
        self.here.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.newest_first().next().is_none()
    }

    pub fn newest_first(&self) -> impl Iterator<Item = &Act<W>> {
        self.here.iter().rev().filter(|a| {
            a.refused.is_some()
                || (!a.replaced
                    && a.back.is_none()
                    && a.button.as_ref().is_none_or(|b| b.back.is_some()))
        })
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

    /// A new step in any store ends the old Redo branch, even if it has since gone.
    pub fn next(&mut self, redo: bool) -> Option<(ResultOrder, &str, &str)> {
        let latest = ResultOrder::latest();
        self.here.retain_mut(|a| {
            a.button
                .take_if(|b| b.back.is_some_and(|last| last < latest));
            a.refused.is_some() || a.back.is_none_or(|last| last >= latest)
        });
        let steps = self
            .here
            .iter()
            .filter(|a| a.id > self.ended && a.refused.is_none())
            .filter_map(|a| {
                let words = a.undo.as_deref()?;
                let id = match &a.button {
                    Some(b) if b.back.is_none() => (!redo).then_some(b.id),
                    Some(b) if redo && a.back.is_none() => Some(b.id),
                    _ => (a.back.is_some() == redo).then_some(a.id),
                };
                id.map(|id| {
                    (
                        id,
                        if id == a.id { a.words.as_str() } else { words },
                        a.owner.as_deref().unwrap_or(&a.object),
                    )
                })
            });
        if redo {
            steps.min_by_key(|s| s.0)
        } else {
            steps.max_by_key(|s| s.0)
        }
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
    let act = acts(world)
        .here
        .iter_mut()
        .find(|a| a.id == id || a.button.as_ref().is_some_and(|b| b.id == id))?;
    let swap = act.kind == Kind::Swap;
    let (mut run, original, owner) = (act.run.take()?, act.id, act.owner.clone());
    let why = run(world).err();
    let acts = acts(world);
    if !swap && why.is_none() {
        ResultOrder::step();
        acts.here.retain(|a| a.id != original);
        return None;
    }
    let Some(at) = acts.here.iter().position(|a| a.id == original) else {
        if let Some(why) = &why {
            acts.refuse(why);
            let refusal = acts.here.last_mut()?;
            (refusal.id, refusal.owner) = (id, owner);
        }
        return why;
    };
    let act = &mut acts.here[at];
    act.run = Some(run);
    act.refused = why.clone();
    if why.is_some() {
        act.dismissed = false;
    } else if by_key {
        let back = match &mut act.button {
            Some(b) if b.id == id => &mut b.back,
            _ => &mut act.back,
        };
        *back = back.is_none().then(ResultOrder::latest);
    } else {
        let ticket = ResultOrder::step();
        // The button on a failed Redo or inverse retries the move back to applied.
        if act.back.take().is_some() || act.button.as_ref().is_some_and(|b| b.back.is_none()) {
            act.button = None;
        } else {
            act.button = Some(Ticket {
                id: ticket,
                back: None,
            });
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
    fn a_button_keeps_its_place_and_a_new_step_ends_redo() {
        let mut w = World::default();
        let mut record = |name: &'static str| {
            w.names.push(name);
            w.acts.swap(name, "", name, move |w| {
                if w.names.contains(&name) {
                    w.names.retain(|other| *other != name);
                } else {
                    w.names.push(name);
                }
                Ok(())
            });
        };
        record("A");
        record("B");
        let a = w.acts.of("A").unwrap().id;
        undo(&mut w, |w| &mut w.acts, a);
        let mut states = Vec::new();
        for redo in [false, false, false, true, true, true, false] {
            if let Some((id, ..)) = w.acts.next(redo) {
                travel(&mut w, |w| &mut w.acts, id, true);
            }
            states.push(w.names.concat());
            w.acts.say("notice", "Ready.");
        }
        let mut other = World::default();
        other.acts.done("C", "", "C", |_| Ok(()));
        drop(other);
        let dead = w.acts.next(true).is_none();
        let order = ["BA", "A", "", "A", "AB", "B", "BA"];
        assert!(states == order && dead, "ticket order and dead Redo");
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
