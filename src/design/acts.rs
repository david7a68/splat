//! What an act left behind: its words and its Undo, one per object, kept in memory.
use super::ResultOrder;
use std::rc::Rc;

type UndoFn<W> = Rc<dyn Fn(&mut W) -> Result<(), String>>;
type OfferFn<W> = Rc<dyn Fn(&mut W)>;

/// The last act on one object.
pub struct Act<W> {
    /// Later acts have larger ids, across all stores: Ctrl+Z takes the largest.
    pub id: ResultOrder,
    pub object: String,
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
pub struct Acts<W>(Vec<Act<W>>);

impl<W> Default for Acts<W> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<W> Acts<W> {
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
        self.0.push(Act {
            id: ResultOrder::issue(),
            object,
            words,
            undo,
            refused: None,
            offers: Vec::new(),
            run,
        });
    }

    /// An act that did nothing, and why.
    pub fn refuse(&mut self, object: impl ToString, why: impl Into<String>) {
        self.say(object, "");
        if let Some(act) = self.0.last_mut() {
            act.refused = Some(why.into());
        }
    }

    /// One more button on the newest result.
    pub fn offer(&mut self, label: impl Into<String>, run: impl Fn(&mut W) + 'static) {
        if let Some(act) = self.0.last_mut() {
            act.offers.push((label.into(), Rc::new(run)));
        }
    }

    /// The object changed by other means: its result ends.
    pub fn changed(&mut self, object: impl ToString) {
        let object = object.to_string();
        self.0.retain(|act| act.object != object);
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
pub fn undo<W>(world: &mut W, acts: impl Fn(&mut W) -> &mut Acts<W>, id: ResultOrder) {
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
        undo(&mut world, |world| &mut world.acts, ash);
        assert_eq!(world.names, ["Ash"]);
        assert!(world.acts.of("Ash").is_none() && world.acts.of("Bell").is_some());
        world.acts.changed("Bell");
        assert!(world.acts.is_empty());
    }
}
