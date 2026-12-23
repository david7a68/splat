//! What an act left behind: its words and its Undo, one per object, kept in memory.
use super::ResultOrder;
use std::collections::HashMap;
use std::rc::Rc;
use uuid::Uuid;

type UndoFn<W> = Rc<dyn Fn(&mut W) -> Result<(), String>>;
type OfferFn<W> = Rc<dyn Fn(&mut W)>;
/// The one line for an act that did nothing.
const REFUSED: &str = "\0refused";

/// The last act on one object.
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
    /// More buttons beside Undo, by label.
    pub offers: Vec<(String, OfferFn<W>)>,
    run: Option<UndoFn<W>>,
}

/// The results of acts on the objects of `W`. A new act on an object replaces its result.
pub struct Acts<W: ?Sized> {
    here: Vec<Act<W>>,
    campaign: Option<Uuid>,
    /// The results of the campaigns that were open before.
    others: HashMap<Option<Uuid>, Vec<Act<W>>>,
    open: String,
}

impl<W: ?Sized> Default for Acts<W> {
    fn default() -> Self {
        Self {
            here: Vec::new(),
            campaign: None,
            others: HashMap::new(),
            open: String::new(),
        }
    }
}

impl<W: ?Sized> Acts<W> {
    /// This campaign is open now. Its results come back, and those of the last one wait.
    pub fn campaign(&mut self, id: Option<Uuid>) {
        if id != self.campaign {
            self.take_refusal();
            let back = self.others.remove(&id).unwrap_or_default();
            let left = std::mem::replace(&mut self.here, back);
            self.others
                .insert(std::mem::replace(&mut self.campaign, id), left);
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
        self.push(object.to_string(), words.into(), None, None);
    }

    /// A result with an Undo. `undo` checks that the object still is as the act left it, and
    /// answers why when it cannot put it back.
    pub fn done(
        &mut self,
        object: impl ToString,
        words: impl Into<String>,
        label: impl Into<String>,
        undo: impl Fn(&mut W) -> Result<(), String> + 'static,
    ) {
        self.push(
            object.to_string(),
            words.into(),
            Some(label.into()),
            Some(Rc::new(undo)),
        );
    }

    fn push(
        &mut self,
        object: String,
        words: String,
        undo: Option<String>,
        run: Option<UndoFn<W>>,
    ) {
        self.changed(&object);
        self.changed(REFUSED);
        self.here.push(Act {
            id: ResultOrder::issue(),
            owner: (object != REFUSED).then(|| object.clone()),
            object,
            words,
            undo,
            refused: None,
            dismissed: false,
            offers: Vec::new(),
            run,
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

    /// Take the button off the result of `object`.
    pub fn withdraw(&mut self, object: &str, label: &str) {
        if let Some(act) = self.here.iter_mut().find(|act| act.object == object) {
            act.offers.retain(|(other, _)| other != label);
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
        if let Some(act) = self.here.iter_mut().find(|act| act.object == object) {
            act.offers.retain(|(other, _)| *other != label);
            act.offers.push((label, Rc::new(run)));
        }
    }

    /// The object changed by other means: its result ends.
    pub fn changed(&mut self, object: impl ToString) {
        let object = object.to_string();
        self.here.retain(|act| act.object != object);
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
            act.id != id || act.undo.is_some()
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
        self.here.is_empty()
    }

    pub fn newest_first(&self) -> impl Iterator<Item = &Act<W>> {
        self.here.iter().rev()
    }

    pub fn of(&self, object: impl ToString) -> Option<&Act<W>> {
        let object = object.to_string();
        self.here.iter().find(|act| act.object == object)
    }
}

/// Press the Undo of act `id`. The answer is why it did nothing: the result keeps it, or the
/// page shows it when the result ended in the attempt.
pub fn undo<W: ?Sized>(
    world: &mut W,
    acts: impl Fn(&mut W) -> &mut Acts<W>,
    id: ResultOrder,
) -> Option<String> {
    let act = acts(world).here.iter().find(|act| act.id == id)?;
    let (run, owner) = (act.run.clone()?, act.owner.clone());
    let why = run(world).err();
    let acts = acts(world);
    match (&why, acts.here.iter_mut().find(|act| act.id == id)) {
        (None, _) => acts.here.retain(|act| act.id != id),
        (Some(why), Some(act)) => act.refused = Some(why.clone()),
        (Some(why), None) => {
            acts.refuse(why);
            let refusal = acts.here.last_mut()?;
            (refusal.id, refusal.owner) = (id, owner);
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
    fn each_object_keeps_its_own_undo_until_it_changes_again() {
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

        // The results of a campaign wait while another is open.
        let [first, second] = [1, 2].map(|id| Some(Uuid::from_u128(id)));
        world.acts.campaign(first);
        remove(&mut world, "Ash");
        let ash = world.acts.of("Ash").unwrap().id;
        world.acts.refuse("Ash needs a name.");
        world.acts.campaign(second);
        assert!(world.acts.is_empty());
        world.acts.campaign(first);
        assert_eq!(world.acts.refusal(), None, "a refusal ends with the visit");
        // × ends plain words. It leaves an Undo with the older results.
        world.acts.say("Bell", "Bell rang.");
        for id in [world.acts.of("Bell").unwrap().id, ash] {
            world.acts.dismiss(id);
        }
        let left: Vec<_> = world.acts.newest_first().collect();
        assert!(left.len() == 1 && left[0].id == ash && left[0].dismissed);
        let why = undo(&mut world, |world| &mut world.acts, ash);
        assert_eq!((why, world.names.as_slice()), (None, &["Ash"][..]));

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
