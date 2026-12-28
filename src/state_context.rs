//! What the app's state methods need from the frame, and nothing that draws: typed slots for a
//! request or a kept value, the frame clock, and the repaint requests.
use std::{
    any::Any,
    cell::RefCell,
    collections::HashMap,
    hash::{Hash, Hasher},
    marker::PhantomData,
    rc::Rc,
    sync::{Arc, Mutex, MutexGuard, mpsc},
    time::{Duration, Instant},
};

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

const SEARCH_ANSWERS: Slot<async_channel::Sender<()>> = Slot::new("search-answers");

#[cfg(any(test, feature = "test-support"))]
const NEXT_ANSWER: Slot<(mpsc::Receiver<()>, mpsc::Sender<bool>)> = Slot::new("next-answer");

#[derive(Clone)]
pub struct StateContext(Rc<Inner>);

struct Inner {
    slots: RefCell<HashMap<Key, Box<dyn Any>>>,
    waker: Waker,
    started: Instant,
}

impl Default for StateContext {
    fn default() -> Self {
        Self(Rc::new(Inner {
            slots: RefCell::default(),
            waker: Waker::default(),
            started: Instant::now(),
        }))
    }
}

impl StateContext {
    pub fn new() -> Self {
        Self::default()
    }

    /// Move the frame clock to now: an input can come long after the last frame.
    pub fn tick_clock(&self) {
        crate::frame_clock::tick(self.0.started.elapsed().as_secs_f64());
    }

    pub fn waker(&self) -> Waker {
        self.0.waker.clone()
    }

    /// Hold the next worker before it sends. Releasing it waits for its repaint request
    /// and reports whether the receiver was still there.
    #[cfg(any(test, feature = "test-support"))]
    pub fn hold_next_answer(&self) -> impl FnOnce() -> bool + use<> {
        let (release, wait) = mpsc::channel();
        let (sent, answer) = mpsc::channel();
        self.set(NEXT_ANSWER, (wait, sent));
        move || {
            release.send(()).expect("the worker is waiting");
            answer
                .recv_timeout(Duration::from_secs(10))
                .expect("a worker finished")
        }
    }

    /// The window listens once. A single frame can collect several answers.
    pub fn watch_searches(&self) -> async_channel::Receiver<()> {
        let (send, receive) = async_channel::bounded(1);
        self.set(SEARCH_ANSWERS, send);
        receive
    }

    /// Wake the window as soon as the search can show results for what the DM typed.
    pub fn background_search<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> mpsc::Receiver<T> {
        self.worker(work, self.get(SEARCH_ANSWERS))
    }

    pub fn background<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> mpsc::Receiver<T> {
        self.worker(work, None)
    }

    fn worker<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
        search: Option<async_channel::Sender<()>>,
    ) -> mpsc::Receiver<T> {
        let (send, receive) = mpsc::channel();
        let waker = self.waker();
        #[cfg(any(test, feature = "test-support"))]
        let held = self.take(NEXT_ANSWER);
        std::thread::spawn(move || {
            let value = work();
            #[cfg(any(test, feature = "test-support"))]
            if let Some((wait, _)) = &held {
                let _ = wait.recv();
            }
            let delivered = send.send(value).is_ok();
            match search {
                Some(ready) if delivered => {
                    let _ = ready.try_send(());
                }
                Some(_) => {} // The query changed before the answer arrived.
                None => waker.request_repaint(),
            }
            #[cfg(any(test, feature = "test-support"))]
            if let Some((_, sent)) = held {
                let _ = sent.send(delivered);
            }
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
        slots.get(&slot.0)?.downcast_ref().cloned()
    }

    pub fn set<T: 'static>(&self, slot: Slot<T>, value: T) {
        self.0.slots.borrow_mut().insert(slot.0, Box::new(value));
    }

    pub fn take<T: 'static>(&self, slot: Slot<T>) -> Option<T> {
        let value = self.0.slots.borrow_mut().remove(&slot.0)?;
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
        ctx.set(FLAG, true);
        assert_eq!((ctx.get(WORDS), ctx.get(FLAG.with(1))), (None, None));
        assert_eq!((ctx.get(FLAG), ctx.take(FLAG)), (Some(true), Some(true)));
        assert_eq!(ctx.clone().get(FLAG), None);
    }

    #[test]
    fn searches_wake_once_and_leave_the_next_timer_alone() {
        let ctx = StateContext::new();
        let ready = ctx.watch_searches();
        let waker = ctx.waker();
        ctx.request_repaint_after(Duration::from_secs(60));

        let first = ctx.hold_next_answer();
        let library = ctx.background_search(|| 1);
        let second = ctx.hold_next_answer();
        let lookup = ctx.background_search(|| 2);
        assert!(first() && second());
        assert_eq!(ready.try_recv(), Ok(()));
        assert!(ready.is_empty());
        assert_eq!(library.try_recv(), Ok(1));
        assert_eq!(lookup.try_recv(), Ok(2));
        assert!(waker.pending() && !waker.take_due());

        let cancel = ctx.hold_next_answer();
        drop(ctx.background_search(|| ()));
        assert!(!cancel());
        assert!(ready.is_empty());
        assert!(waker.pending() && !waker.take_due());

        let ordinary = ctx.hold_next_answer();
        drop(ctx.background(|| ()));
        assert!(!ordinary());
        assert!(waker.take_due() && !waker.pending());
        assert!(ready.is_empty());
    }

    #[test]
    fn the_soonest_repaint_request_wins_and_is_taken_once() {
        let ctx = StateContext::new();
        let waker = ctx.waker();
        ctx.request_repaint_after(Duration::from_secs(60));
        assert!(waker.pending() && !waker.take_due());
        let thread = std::thread::spawn(move || waker.request_repaint());
        thread.join().unwrap();
        let waker = ctx.waker();
        assert!(waker.take_due());
        assert!(!waker.take_due() && !waker.pending());
    }
}
