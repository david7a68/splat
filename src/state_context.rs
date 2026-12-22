//! What the app's state methods need from the frame, and nothing that draws: typed slots for a
//! request or a kept value, the pass count with the frame clock, and the repaint requests.
use std::{
    any::{Any, TypeId},
    cell::{Cell, RefCell},
    collections::HashMap,
    hash::{Hash, Hasher},
    marker::PhantomData,
    rc::Rc,
    sync::{Arc, Mutex, MutexGuard, mpsc},
    time::{Duration, Instant},
};

/// A key for a slot: a name, made distinct by any hashable value (`Key::with`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key(&'static str, u64);

impl Key {
    pub const fn new(name: &'static str) -> Self {
        Self(name, 0)
    }

    #[must_use]
    pub fn with(self, part: impl Hash) -> Self {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (self.1, part).hash(&mut hasher);
        Self(self.0, hasher.finish())
    }
}

/// A typed place in the context for one value of `T`.
pub struct Slot<T>(Key, PhantomData<fn() -> T>);

impl<T> Clone for Slot<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Slot<T> {}

impl<T> Slot<T> {
    pub const fn new(name: &'static str) -> Self {
        Self(Key::new(name), PhantomData)
    }

    /// This slot's own place for `part` (one view's value).
    #[must_use]
    pub fn with(self, part: impl Hash) -> Self {
        Self(self.0.with(part), PhantomData)
    }
}

/// Asks for a frame. A clone goes to a background thread, which asks when it has news.
#[derive(Clone, Default)]
pub struct Waker(Arc<Mutex<Due>>);

#[derive(Default)]
struct Due {
    at: Option<Instant>,
    /// Who asked, so a test can bring one part's frame forward (`Waker::come_due_of`).
    #[cfg(any(test, feature = "test-support"))]
    asked: Vec<&'static std::panic::Location<'static>>,
}

impl Waker {
    #[cfg_attr(any(test, feature = "test-support"), track_caller)]
    pub fn request_repaint(&self) {
        self.request_repaint_after(Duration::ZERO);
    }

    /// Ask for a frame after `delay` (an hour at most). The soonest request wins.
    #[cfg_attr(any(test, feature = "test-support"), track_caller)]
    pub fn request_repaint_after(&self, delay: Duration) {
        let at = Instant::now() + delay.min(Duration::from_secs(3600));
        let mut due = self.lock();
        due.at = Some(due.at.map_or(at, |old| old.min(at)));
        #[cfg(any(test, feature = "test-support"))]
        if !due.asked.contains(&std::panic::Location::caller()) {
            due.asked.push(std::panic::Location::caller());
        }
    }

    fn lock(&self) -> MutexGuard<'_, Due> {
        self.0.lock().unwrap_or_else(|poison| poison.into_inner())
    }

    /// Whether a frame is due now; a due frame is taken.
    pub fn take_due(&self) -> bool {
        let mut due = self.lock();
        let now = due.at.is_some_and(|at| at <= Instant::now());
        if now {
            *due = Due::default();
        }
        now
    }

    /// The frame that the code in source file `file` asked for is due now; false when that code
    /// asked for none.
    #[cfg(any(test, feature = "test-support"))]
    pub fn come_due_of(&self, file: &str) -> bool {
        let mut due = self.lock();
        let asked = due.asked.iter().any(|at| at.file() == file);
        if asked {
            due.at = Some(Instant::now());
        }
        asked
    }

    pub fn pending(&self) -> bool {
        self.lock().at.is_some()
    }
}

/// A cheap handle for the UI's thread: a clone shares it. Another thread takes the `Waker`.
#[derive(Clone)]
pub struct StateContext(Rc<Inner>);

struct Inner {
    slots: RefCell<HashMap<(TypeId, Key), Box<dyn Any>>>,
    waker: Waker,
    pass: Cell<u64>,
    started: Instant,
}

impl Default for StateContext {
    fn default() -> Self {
        Self(Rc::new(Inner {
            slots: RefCell::default(),
            waker: Waker::default(),
            pass: Cell::new(0),
            started: Instant::now(),
        }))
    }
}

impl StateContext {
    pub fn new() -> Self {
        Self::default()
    }

    /// Start a pass of the frame logic.
    pub fn begin_pass(&self) {
        self.tick_clock();
        self.0.pass.set(self.0.pass.get() + 1);
    }

    /// Move the frame clock to now: an input can come long after the last frame.
    pub fn tick_clock(&self) {
        crate::frame_clock::tick(self.0.started.elapsed().as_secs_f64());
    }

    pub fn pass(&self) -> u64 {
        self.0.pass.get()
    }

    pub fn waker(&self) -> Waker {
        self.0.waker.clone()
    }

    /// Run one job in the background and wake the window after sending its answer.
    pub fn background<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> mpsc::Receiver<T> {
        let (send, receive) = mpsc::channel();
        let waker = self.waker();
        std::thread::spawn(move || {
            let _ = send.send(work());
            waker.request_repaint();
        });
        receive
    }

    #[cfg_attr(any(test, feature = "test-support"), track_caller)]
    pub fn request_repaint(&self) {
        self.0.waker.request_repaint();
    }

    #[cfg_attr(any(test, feature = "test-support"), track_caller)]
    pub fn request_repaint_after(&self, delay: Duration) {
        self.0.waker.request_repaint_after(delay);
    }

    pub fn get<T: Clone + 'static>(&self, slot: Slot<T>) -> Option<T> {
        let slots = self.0.slots.borrow();
        slots
            .get(&(TypeId::of::<T>(), slot.0))?
            .downcast_ref()
            .cloned()
    }

    pub fn set<T: 'static>(&self, slot: Slot<T>, value: T) {
        let key = (TypeId::of::<T>(), slot.0);
        self.0.slots.borrow_mut().insert(key, Box::new(value));
    }

    pub fn take<T: 'static>(&self, slot: Slot<T>) -> Option<T> {
        let value = self
            .0
            .slots
            .borrow_mut()
            .remove(&(TypeId::of::<T>(), slot.0))?;
        value.downcast().ok().map(|value| *value)
    }

    pub fn put<T: 'static>(&self, slot: Slot<T>, value: Option<T>) {
        self.take(slot);
        if let Some(value) = value {
            self.set(slot, value);
        }
    }
}

/// Wait for a single answer in a test, then leave that answer or disconnect for the usual poll.
#[cfg(any(test, feature = "test-support"))]
pub fn wait_for_answer<T>(receiver: &mut mpsc::Receiver<T>) {
    let (send, ready) = mpsc::channel();
    if let Ok(answer) = receiver.recv() {
        let _ = send.send(answer);
    }
    *receiver = ready;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slot_keeps_its_value_by_its_type_and_its_key() {
        const FLAG: Slot<bool> = Slot::new("flag");
        const WORDS: Slot<String> = Slot::new("flag");
        let ctx = StateContext::new();
        assert_eq!(ctx.get(FLAG), None);
        ctx.set(FLAG, true);
        assert_eq!(ctx.get(WORDS), None, "another type has its own place");
        assert_eq!(
            ctx.get(FLAG.with(1)),
            None,
            "another part has its own place"
        );
        assert_eq!(ctx.get(FLAG), Some(true), "get leaves the value");
        assert_eq!(ctx.take(FLAG), Some(true));
        assert_eq!(ctx.get(FLAG), None, "take empties the slot");
        ctx.put(WORDS, Some("a".to_owned()));
        ctx.clone().put(WORDS, None);
        assert_eq!(ctx.get(WORDS), None, "a clone shares the slots");
    }

    #[test]
    fn the_soonest_repaint_request_wins_and_is_taken_once() {
        let ctx = StateContext::new();
        let waker = ctx.waker();
        assert!(!waker.pending());
        ctx.request_repaint_after(Duration::from_secs(60));
        assert!(
            waker.pending() && !waker.take_due(),
            "a later frame is not due yet"
        );
        std::thread::spawn(move || waker.request_repaint())
            .join()
            .unwrap();
        let waker = ctx.waker();
        assert!(waker.take_due(), "a thread's request is due now");
        assert!(
            !waker.take_due() && !waker.pending(),
            "a due frame is taken"
        );
    }
}
