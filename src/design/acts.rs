//! What an act left behind: its words and its Undo, one per object, kept in memory.
use super::ResultOrder;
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
    /// The note whose page shows it, for a page with one note open.
    pub owner: Option<Uuid>,
    pub words: String,
    /// The Undo's whole label, `Undo delete Ash Wolf`.
    pub undo: Option<String>,
    /// Why the last press of Undo did nothing.
    pub refused: Option<String>,
    /// More buttons beside Undo, by label.
    pub offers: Vec<(String, OfferFn<W>)>,
    run: Option<UndoFn<W>>,
}

/// The results of acts on the objects of `W`. A new act on an object replaces its result.
pub struct Acts<W: ?Sized>(Vec<Act<W>>);

impl<W: ?Sized> Default for Acts<W> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<W: ?Sized> Acts<W> {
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
        self.0.push(Act {
            id: ResultOrder::issue(),
            object,
            owner: None,
            words,
            undo,
            refused: None,
            offers: Vec::new(),
            run,
        });
    }

    /// An act that did nothing, and why. It ends at the next act, and leaves every result and
    /// its Undo as they are.
    pub fn refuse(&mut self, why: impl Into<String>) {
        self.say(REFUSED, why);
    }

    /// The newest result is of the page of `owner`.
    pub fn owned_by(&mut self, owner: Uuid) {
        if let Some(newest) = self.0.last_mut() {
            newest.owner = Some(owner);
        }
    }

    /// One more button on the newest result.
    pub fn offer(&mut self, label: impl Into<String>, run: impl Fn(&mut W) + 'static) {
        if let Some(newest) = self.0.last() {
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
        if let Some(act) = self.0.iter_mut().find(|act| act.object == object) {
            act.offers.retain(|(other, _)| *other != label);
            act.offers.push((label, Rc::new(run)));
        }
    }

    /// The object changed by other means: its result ends.
    pub fn changed(&mut self, object: impl ToString) {
        let object = object.to_string();
        self.0.retain(|act| act.object != object);
    }

    pub fn is_refusal(act: &Act<W>) -> bool {
        act.object == REFUSED
    }

    pub fn dismiss(&mut self, id: ResultOrder) {
        self.0.retain(|act| act.id != id);
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn newest_first(&self) -> impl Iterator<Item = &Act<W>> {
        self.0.iter().rev()
    }

    pub fn of(&self, object: impl ToString) -> Option<&Act<W>> {
        let object = object.to_string();
        self.0.iter().find(|act| act.object == object)
    }
}

/// Press the Undo of act `id`. A refused Undo keeps the result and says why.
pub fn undo<W: ?Sized>(world: &mut W, acts: impl Fn(&mut W) -> &mut Acts<W>, id: ResultOrder) {
    let run = acts(world)
        .0
        .iter()
        .find(|act| act.id == id)
        .and_then(|act| act.run.clone());
    let Some(run) = run else { return };
    match run(world) {
        Ok(()) => acts(world).dismiss(id),
        Err(why) => {
            if let Some(act) = acts(world).0.iter_mut().find(|act| act.id == id) {
                act.refused = Some(why);
            }
        }
    }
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
    }
}
