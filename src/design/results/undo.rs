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
//! memory. The old entry points of [`Results`] (`undo_by`, `undo_in`, `undo_or_refuse`, the
//! sweeps) go when their last caller moves here; the design lint counts their calls.
use super::{
    Cause, Ends, FailedAct, File, Kept, Owner, Recovery, Refusal, Refused, Results, Step, Ticket,
    act_order,
};
use crate::design::outcome::Sentence;
use splat_campaign::file_batch::{self, FileAct, FileBytes, FileState};
use splat_campaign::pieces::Item;
use std::{marker::PhantomData, sync::Arc};

/// The DM's last act on one object, with its one check and its one inverse.
pub trait Act {
    /// The object it acted on: a store keeps one act for each.
    type Object: Owner;
    /// What its check reads and its Undo changes. It holds the act's store ([`Store`]).
    type World: ?Sized;
    /// What a worked Undo gives the page besides the act (a sync warning).
    type Done;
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
    fn put_back(&self, world: &mut Self::World) -> Result<Self::Done, Refusal>;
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

    /// Each act `ends` names ends, with any refused answer (a draft saved, or gone).
    pub fn end_where(&mut self, mut ends: impl FnMut(&T) -> bool) {
        self.0.end_unreachable(|act| !ends(act));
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
/// it holds a refused press's answer. The store changes only when one ended, so a world that
/// cannot tell when it changed (a draft's rows) may call it each frame: its acts are few.
pub fn changed<T: Act>(world: &mut T::World, store: Store<T>) {
    aside(world, store, |world, results| {
        results.end_unless(|act| act.stands(world).is_ok());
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
    /// The object has its words back: the act, and what its Undo gave.
    Done(T, T::Done),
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
        let Some(at) = results
            .at_order(ticket.order)
            .filter(|&at| results.entries[at].owner.scope() == scope)
        else {
            return Undone::Gone;
        };
        let act = &results.entries[at].value;
        if act.waits(world).is_some() {
            return Undone::Refused;
        }
        let answer = read(world, act)
            .and_then(|()| act.stands(world))
            .and_then(|()| act.put_back(world));
        let undone = match answer {
            Ok(done) => Undone::Done(results.remove_at(at), done),
            Err(refusal) => {
                let order = act_order();
                results.entries[at].refused = Some(Refused { order, refusal });
                Undone::Refused
            }
        };
        results.source_changed(|act| act.stands(world).is_ok());
        undone
    })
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
    /// A removal of `after`, from its place ([`Beside`]).
    Remove(Beside),
    /// A move of `after` away from its place ([`Beside`]). It stands while the item stands.
    Move(Beside),
    /// A move from `from` to `to`. It stands while the list keeps the order it left.
    Place {
        from: usize,
        to: usize,
        order: Arc<[String]>,
    },
}

/// An item's place, by the items beside it: before the one it preceded, else after the one it
/// followed, else first.
#[derive(Clone, Debug)]
pub struct Beside {
    pub follows: Option<String>,
    pub precedes: Option<String>,
}

impl Beside {
    /// The place of the item at `at`.
    pub fn at<T: Item>(items: &[T], at: usize) -> Self {
        let id = |at: usize| items.get(at).map(|item| item.id().to_owned());
        Self {
            follows: at.checked_sub(1).and_then(id),
            precedes: id(at + 1),
        }
    }

    fn find<T: Item>(&self, list: &(impl Items<T> + ?Sized)) -> usize {
        let at = |id: &Option<String>| id.as_deref().and_then(|id| list.at(id));
        at(&self.precedes)
            .or_else(|| at(&self.follows).map(|at| at + 1))
            .unwrap_or(0)
    }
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
            (How::Move(beside), Some(at)) => {
                list.remove(at);
                list.insert(beside.find(list), self.after.clone());
            }
            (How::Remove(beside), _) => {
                if list.show(&self.after).is_none() {
                    list.insert(beside.find(list), self.after.clone());
                }
            }
            (How::Edit(_) | How::Add | How::Move(_), None) => {}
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
}

/// `Nothing was put back.`, for `cause`, with the words of the write that name `file`.
#[allow(
    clippy::disallowed_methods,
    reason = "the words of the file batch name the file and the fault of the system"
)]
pub fn refused(cause: Cause, file: File, words: String) -> Refusal {
    let refusal = nothing_put_back(cause, file);
    match Sentence::outside(words) {
        Some(words) => refusal.with_file_detail(words),
        None => refusal,
    }
}

/// Does each file of `act` hold what it wrote? A file that cannot be read now passes: the Undo
/// reads it again. The one check of an act on whole files, of any kind of bytes.
pub fn files_hold<B: FileBytes, A: FileBytes>(
    act: &FileAct<B, A>,
    file: File,
) -> Result<(), Refusal> {
    match act.file_state() {
        FileState::Changed(path, why) => Err(refused(cause(&why, file), file, why.words(path))),
        _ if act.superseded() => Err(nothing_put_back(Cause::Changed(file), file)),
        FileState::Holds | FileState::Unknown(..) => Ok(()),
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
    /// The words of a folder sync that failed after the files went back.
    type Done = Option<String>;
    fn object(&self) -> O {
        self.object.clone()
    }
    /// A file that cannot be read now keeps the act: its Undo reads it again.
    fn stands(&self, _: &W) -> Result<(), Refusal> {
        files_hold(&self.act, self.file)
    }
    /// A refused write gives its own cause and words: the files are not read again.
    fn put_back(&self, _: &mut W) -> Result<Option<String>, Refusal> {
        let mut why = Cause::NotChanged(self.file);
        let undone = self.act.undo_with(|_, refused| {
            why = cause(refused, self.file);
            file_batch::Action::Write
        });
        undone.map_err(|words| refused(why, self.file, words))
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
    type Done = ();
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
