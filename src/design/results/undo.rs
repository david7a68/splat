//! One Undo path for every kept act (AGENTS.md, Undo).
//!
//! An [`Act`] is the DM's last act on one object. Its store, [`Undos`], keeps one act for each
//! object, until the next act on that object ([`Undos::record`], [`Undos::end`]), a change of
//! it, or the end of the session. The act has one check, [`Act::stands`]: is the object still
//! as the act left it? The same check ends the act at a change ([`changed`]) and answers a
//! [`press`]. A refused press keeps its answer on the act's line, also through the change that
//! caused it, until the next act on the object ([`Undos::end`], [`answered`]). A change of
//! another object leaves an act alone, also in the same file.
//!
//! Three acts are ready: [`ItemAct`], one item of a list (a piece table, or a plain list: a
//! piece table with no words between its items); [`FileUndo`], whole files; [`Swap`], a value in
//! memory. The same scoped ticket lookup and completion rule apply to actions that the
//! page can undo directly through a guarded writer.
use super::{
    ByTicket, Cause, Ends, FailedAct, File, Kept, Owner, Press, Recovery, Refusal, Refused,
    Results, Step, Ticket, act_order,
};
use crate::design::outcome::Sentence;
use splat_campaign::file_batch::{self, FileAct, FileState};
use splat_campaign::pieces::Item;
use std::{marker::PhantomData, sync::Arc};

/// The DM's last act on one object, with its one check and its one inverse.
pub trait Act {
    /// The object it acted on: a store keeps one act for each.
    type Object: Owner;
    /// What its check reads and its Undo changes. It holds the act's store ([`Store`]).
    type World: ?Sized;
    fn object(&self) -> Self::Object;
    /// Is the object as the act left it? `Err` at a change ends the act, unless it holds a
    /// refused press's answer; at a press, `Err` is that answer.
    fn stands(&self, world: &Self::World) -> Result<(), Refusal>;
    /// Why its Undo waits now (an open draft): a press does nothing.
    fn waits(&self, _world: &Self::World) -> Option<Sentence> {
        None
    }
    /// Put the object's exact words back. It runs only after `stands` passed on this world;
    /// `Err` when the world still refused (a write the system refused).
    fn put_back(&self, world: &mut Self::World) -> Result<(), Refusal>;
}

impl<T: Act> Kept for T {
    type Owner = T::Object;
    const ENDS: Ends = Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> T::Object {
        self.object()
    }
}

/// The acts of one kind, one for each object, in a [`Results`] store (order, scope, revision,
/// a refused press's answer). It reads as that store; it changes only by an act, an end, a
/// change and a press.
pub struct Undos<T: Act>(Results<T::Object, T>);

impl<T: Act> Default for Undos<T> {
    fn default() -> Self {
        Self(Results::default())
    }
}

impl<T: Act> std::ops::Deref for Undos<T> {
    type Target = Results<T::Object, T>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<T: Act> Undos<T> {
    /// Keep the act done now, in place of its object's older act. Its ticket, for a holder of
    /// its Undo on another page.
    pub fn record(&mut self, act: T) -> Ticket {
        self.0.record_ticketed(act)
    }

    /// The object's next act of another kind (an edit, a save), or its own end: its act ends,
    /// with any refused answer.
    pub fn end(&mut self, object: &T::Object) {
        self.0.owner_changed(object);
    }
}

/// The store of an act's kind, in the world it reads.
pub type Store<T> = fn(&mut <T as Act>::World) -> &mut Undos<T>;

/// `work` on the store while it stands aside, so the world can be read and changed meanwhile.
fn aside<T: Act, R>(
    world: &mut T::World,
    store: Store<T>,
    work: impl FnOnce(&mut T::World, &mut Results<T::Object, T>) -> R,
) -> R {
    let mut undos = std::mem::take(store(world));
    let done = work(world, &mut undos.0);
    *store(world) = undos;
    done
}

/// The world changed (a read, an edit, a reload): each act that no longer stands ends, unless
/// it holds a refused press's answer. Call it at the change, never each frame.
pub fn changed<T: Act>(world: &mut T::World, store: Store<T>) {
    aside(world, store, |world, results| {
        results.source_changed(|act| act.stands(world).is_ok());
    });
}

/// The DM acted again where `of` says (another event in the same file): each refused answer
/// there ends, and its act then stays only while it stands.
pub fn answered<T: Act>(world: &mut T::World, store: Store<T>, of: impl FnMut(&T) -> bool) {
    aside(world, store, |world, results| {
        results.end_refusals(of, |act| act.stands(world).is_ok());
    });
}

/// What a press did.
pub enum Undone<T: Act> {
    /// The object has its words back.
    Done(T),
    /// Nothing changed: the act waits, or its line now holds the answer.
    Refused,
    /// The act it named ended, or is of another scope: nothing changed.
    Gone,
}

/// The one Undo press, of the act `ticket` names in `scope`. `read` follows the world first
/// (it reads a changed file again; `Err` with the act's answer when it cannot). The store
/// stands aside meanwhile, so the read cannot end the act before its answer is on it. Then the
/// act's check and its Undo. A refusal stays on the act's line with an order of its own. Then
/// every act that the read or the Undo changed ends, so `put_back` leaves the world whole
/// (its indexes made again) for their checks.
pub fn press<T: Act>(
    world: &mut T::World,
    store: Store<T>,
    ticket: &Ticket,
    scope: &<T::Object as Owner>::Scope,
    read: impl FnOnce(&mut T::World, &T) -> Result<(), Refusal>,
) -> Undone<T> {
    aside(world, store, |world, results| {
        let target = results.undo(ticket, scope);
        let Some(act) = target.value() else {
            return Undone::Gone;
        };
        if act.waits(world).is_some() {
            return Undone::Refused;
        }
        let undone = target.report(|act| {
            read(world, act)?;
            act.stands(world)?;
            act.put_back(world)
        });
        results.source_changed(|act| act.stands(world).is_ok());
        match undone {
            Ok((act, ())) => Undone::Done(act),
            Err(ByTicket::Failed(())) => Undone::Refused,
            Err(ByTicket::Gone) => Undone::Gone,
        }
    })
}

/// A press can only reach the entry that was visible in the current scope.
/// The exclusive borrow keeps its place valid until the action finishes.
pub struct Target<'a, O, T> {
    store: &'a mut Results<O, T>,
    at: Option<usize>,
}

impl<O: Owner, T: Kept<Owner = O>> Results<O, T> {
    pub fn undo(&mut self, ticket: &Ticket, scope: &O::Scope) -> Target<'_, O, T> {
        const {
            assert!(
                matches!(T::ENDS.press, Press::Undo),
                "this kind has no Undo"
            )
        };
        let at = self
            .at_order(ticket.order)
            .filter(|&at| self.entries[at].owner.scope() == scope);
        Target { store: self, at }
    }
}

impl<O: Owner, T: Kept<Owner = O>> Target<'_, O, T> {
    fn value(&self) -> Option<&T> {
        Some(&self.store.entries[self.at?].value)
    }

    /// Restoring this value needs no other operation that could fail.
    pub fn take(self) -> Option<T> {
        Some(self.store.remove_at(self.at?))
    }

    /// Keep the entry if the guarded action fails. The caller presents the error.
    pub fn apply<R, E>(self, run: impl FnOnce(&T) -> Result<R, E>) -> Result<(T, R), ByTicket<E>> {
        self.finish(run, |_, _, error| error)
    }

    /// The entry itself shows the reason for refusal, in the order of this attempt.
    pub fn report<R>(
        self,
        run: impl FnOnce(&T) -> Result<R, Refusal>,
    ) -> Result<(T, R), ByTicket<()>> {
        self.finish(run, |store, at, refusal| {
            store.entries[at].refused = Some(Refused {
                order: act_order(),
                refusal,
            });
            store.changed();
        })
    }

    fn finish<R, E, F>(
        self,
        run: impl FnOnce(&T) -> Result<R, E>,
        failed: impl FnOnce(&mut Results<O, T>, usize, E) -> F,
    ) -> Result<(T, R), ByTicket<F>> {
        let at = self.at.ok_or(ByTicket::Gone)?;
        match run(&self.store.entries[at].value) {
            Ok(value) => Ok((self.store.remove_at(at), value)),
            Err(error) => Err(ByTicket::Failed(failed(self.store, at, error))),
        }
    }
}

/// A list of items found by id, that an [`ItemAct`] reads and puts back: a piece table, or a
/// plain list (`Vec`), which is a piece table with no words between its items.
pub trait Items<T: Item> {
    fn items(&self) -> &[T];
    fn at(&self, id: &str) -> Option<usize> {
        self.items().iter().position(|item| item.id() == id)
    }
    fn set(&mut self, at: usize, item: T);
    fn insert(&mut self, at: usize, item: T);
    fn remove(&mut self, at: usize);
    fn place(&mut self, from: usize, to: usize);
    /// A removed item back where it was, when the list kept its place (a piece table hides
    /// it): that place.
    fn show(&mut self, _item: &T) -> Option<usize> {
        None
    }
}

impl<T: Item> Items<T> for Vec<T> {
    fn items(&self) -> &[T] {
        self
    }
    fn set(&mut self, at: usize, item: T) {
        self[at] = item;
    }
    fn insert(&mut self, at: usize, item: T) {
        Vec::insert(self, at, item);
    }
    fn remove(&mut self, at: usize) {
        Vec::remove(self, at);
    }
    fn place(&mut self, from: usize, to: usize) {
        let item = Vec::remove(self, from);
        Vec::insert(self, to, item);
    }
}

/// An act on one item of a list: the item as the act left it, and how its Undo puts it back.
/// An area's act holds one, with its words and its answer.
#[derive(Clone, Debug)]
pub struct ItemAct<T> {
    pub after: T,
    pub how: How<T>,
}

#[derive(Clone, Debug)]
pub enum How<T> {
    /// An edit: the item before it.
    Edit(T),
    Add,
    /// A removal of `after`: the item before it, its place when the list lost the one it had.
    Remove {
        follows: Option<String>,
    },
    /// A move from `from` to `to`. It stands while the list keeps the order it left.
    Place {
        from: usize,
        to: usize,
        order: Arc<[String]>,
    },
}

impl<T: Item + Clone + PartialEq> ItemAct<T> {
    /// Is the list as the act left it? Only this item counts, and for a move the order.
    pub fn stands(&self, list: &(impl Items<T> + ?Sized)) -> bool {
        match (&self.how, list.at(self.after.id())) {
            (How::Remove { .. }, at) => at.is_none(),
            (_, None) => false,
            (how, Some(at)) => {
                list.items().get(at) == Some(&self.after)
                    && match how {
                        How::Place { order, .. } => {
                            let ids = list.items().iter().map(Item::id);
                            ids.eq(order.iter().map(String::as_str))
                        }
                        _ => true,
                    }
            }
        }
    }

    /// The item's words from before the act. Call it only while the act stands.
    pub fn put_back(&self, list: &mut (impl Items<T> + ?Sized)) {
        match (&self.how, list.at(self.after.id())) {
            (How::Edit(before), Some(at)) => list.set(at, before.clone()),
            (How::Add, Some(at)) => list.remove(at),
            (How::Place { from, to, .. }, _) => list.place(*to, *from),
            (How::Remove { follows }, _) => {
                if list.show(&self.after).is_none() {
                    let follows = follows.as_deref().and_then(|id| list.at(id));
                    list.insert(follows.map_or(0, |at| at + 1), self.after.clone());
                }
            }
            (How::Edit(_) | How::Add, None) => {}
        }
    }
}

/// `Nothing was put back.`, for `cause`, with a check of `file` first.
fn nothing_put_back(cause: Cause, file: File) -> Refusal {
    Refusal::new(
        FailedAct::NothingPutBack,
        cause,
        Recovery::First(Step::Check(file)),
    )
}

/// An act on whole files, one or several (`FileAct`). It stands while each file holds what the
/// act wrote; a file that cannot be read now keeps it, and its Undo checks the file again.
/// `about` is what the area says of it; `W` is the world whose store holds it.
pub struct FileUndo<W: ?Sized, O, M = ()> {
    pub object: O,
    pub act: Arc<FileAct>,
    /// The kind of file its answer names.
    pub file: File,
    pub about: M,
    world: PhantomData<fn(&W)>,
}

impl<W: ?Sized, O, M> FileUndo<W, O, M> {
    pub fn new(object: O, act: FileAct, file: File, about: M) -> Self {
        Self {
            object,
            act: Arc::new(act),
            file,
            about,
            world: PhantomData,
        }
    }

    /// `Nothing was put back.`, for `cause`, with the words of the write that names the file.
    #[allow(
        clippy::disallowed_methods,
        reason = "the words of the file batch name the file and the fault of the system"
    )]
    fn refusal(&self, cause: Cause, words: String) -> Refusal {
        let refusal = nothing_put_back(cause, self.file);
        match Sentence::outside(words) {
            Some(words) => refusal.with_file_detail(words),
            None => refusal,
        }
    }
}

/// The typed cause of a write that `file_batch` refused.
fn cause(why: &file_batch::Refusal, file: File) -> Cause {
    match why {
        file_batch::Refusal::Changed => Cause::Changed(file),
        file_batch::Refusal::Exists => Cause::Occupied(file),
        why if why.missing() => Cause::Gone(file),
        file_batch::Refusal::Unreadable(_) => Cause::Unreadable(file),
        file_batch::Refusal::Io(_) => Cause::NotChanged(file),
    }
}

impl<W: ?Sized, O: Owner, M> Act for FileUndo<W, O, M> {
    type Object = O;
    type World = W;
    fn object(&self) -> O {
        self.object.clone()
    }
    /// A file that cannot be read now keeps the act: its Undo reads it again.
    fn stands(&self, _: &W) -> Result<(), Refusal> {
        match self.act.file_state() {
            FileState::Changed(path, why) => {
                Err(self.refusal(cause(&why, self.file), why.words(path)))
            }
            _ if self.act.superseded() => {
                Err(nothing_put_back(Cause::Changed(self.file), self.file))
            }
            FileState::Holds | FileState::Unknown(..) => Ok(()),
        }
    }
    /// A refused write gives its own cause and words: the files are not read again.
    fn put_back(&self, _: &mut W) -> Result<(), Refusal> {
        let mut why = Cause::NotChanged(self.file);
        let undone = self.act.undo_with(|_, refused| {
            why = cause(refused, self.file);
            file_batch::Action::Write
        });
        undone.map_err(|words| self.refusal(why, words))
    }
}

/// A world that holds a value for each object of a kind (a form's draft, an instruction's
/// words), which a [`Swap`] reads and puts back.
pub trait Holds<O, V> {
    fn value(&self, object: &O) -> &V;
    fn set(&mut self, object: &O, value: V);
}

/// An act that changed a value in memory (a discarded draft, a form, an instruction): its
/// Undo puts `before` back while the value is what the act left.
pub struct Swap<W: ?Sized, O, V> {
    pub object: O,
    pub before: V,
    pub after: V,
    /// The kind of file its answer names: where the value is saved.
    pub file: File,
    world: PhantomData<fn(&W)>,
}

impl<W: ?Sized, O, V> Swap<W, O, V> {
    pub fn new(object: O, before: V, after: V, file: File) -> Self {
        Self {
            object,
            before,
            after,
            file,
            world: PhantomData,
        }
    }
}

impl<W: Holds<O, V> + ?Sized, O: Owner, V: Clone + PartialEq> Act for Swap<W, O, V> {
    type Object = O;
    type World = W;
    fn object(&self) -> O {
        self.object.clone()
    }
    fn stands(&self, world: &W) -> Result<(), Refusal> {
        (*world.value(&self.object) == self.after)
            .then_some(())
            .ok_or_else(|| nothing_put_back(Cause::ChangedAfter(self.file), self.file))
    }
    fn put_back(&self, world: &mut W) -> Result<(), Refusal> {
        world.set(&self.object, self.before.clone());
        Ok(())
    }
}

#[cfg(test)]
mod tests;
