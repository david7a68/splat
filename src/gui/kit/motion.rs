//! Motion shows where a change happened. Only the drawing moves: the state has changed before the
//! first frame of a motion, so a key or a click during it acts at once. A new change starts from
//! what is on screen. A part at rest asks for no frame.
use gpui::{App, ElementId, Global, Window};
use std::collections::HashMap;
use std::hash::Hash;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Length {
    /// An act that comes again and again: the next turn.
    Quick,
    /// What is in a side panel that opens.
    Panel,
    /// A thing that opens or grows.
    Move,
    /// What a hit took from a bar, or the die of a natural 20 or 1. It stays a moment, and then
    /// draws in or turns to its place.
    Loss,
    /// A tint that shows a change, and then goes.
    Tint,
}

impl Length {
    pub const fn time(self) -> Duration {
        Duration::from_millis(match self {
            Self::Quick => 90,
            Self::Panel => 130,
            Self::Move => 180,
            Self::Loss => 250,
            Self::Tint => 650,
        })
    }

    /// It starts at once and ends softly. Only `Loss` waits before it goes.
    fn left(self, share: f32) -> f32 {
        let left = 1.0 - share;
        match self {
            Self::Quick | Self::Panel | Self::Move | Self::Tint => left * left,
            Self::Loss => left * left * (3.0 - 2.0 * left),
        }
    }

    /// What is left of a motion, from 1 to 0. More than 0 asks for the next frame.
    fn left_since(self, start: Option<Instant>, window: &Window, cx: &App) -> f32 {
        let Some(start) = start.filter(|_| !cx.reduce_motion()) else {
            return 0.0;
        };
        let passed = cx.background_executor().now().duration_since(start);
        let share = passed.as_secs_f32() / self.time().as_secs_f32();
        if share >= 1.0 {
            return 0.0;
        }
        window.request_animation_frame();
        self.left(share)
    }
}

struct Followed<T> {
    who: T,
    drawn: f32,
    away: f32,
    start: Option<Instant>,
}

/// Where to draw a thing whose place is `place`. When `who` changes, it goes there from
/// `begin(old who, the place last drawn)`. A place that changes for the same `who` does not move:
/// the layout changed. The first frame of `id` is at rest.
#[allow(clippy::too_many_arguments)]
pub fn follow<T: Clone + PartialEq + 'static>(
    id: impl Into<ElementId>,
    who: &T,
    place: f32,
    length: Length,
    begin: impl FnOnce(&T, f32) -> f32,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    let now = cx.background_executor().now();
    let kept = window.use_keyed_state(id, cx, |_, _| Followed {
        who: who.clone(),
        drawn: place,
        away: 0.0,
        start: None,
    });
    let (away, start) = kept.update(cx, |kept, _| {
        if kept.who != *who {
            kept.away = begin(&kept.who, kept.drawn) - place;
            // With no way to go there is no motion, so no frame.
            kept.start = (kept.away != 0.0).then_some(now);
            kept.who = who.clone();
        }
        (kept.away, kept.start)
    });
    let drawn = place + away * length.left_since(start, window, cx);
    kept.update(cx, |kept, _| kept.drawn = drawn);
    drawn
}

/// The strength of a tint, from 1 to 0, after `what` changed. `sign` can turn it below 0.
pub fn tint<T: Clone + PartialEq + 'static>(
    id: impl Into<ElementId>,
    what: &T,
    sign: impl FnOnce(&T) -> f32,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    follow(id, what, 0.0, Length::Tint, |was, _| sign(was), window, cx)
}

/// How a row of a list shows: `open` is its share of its height, and `tint` goes from 1 to 0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entry {
    pub open: f32,
    pub tint: f32,
}

impl Entry {
    pub const REST: Self = Self {
        open: 1.0,
        tint: 0.0,
    };
}

struct Listed<O, K> {
    owner: O,
    rows: HashMap<K, Option<Instant>>,
}

/// Rows that were not in the last frame open. All rows of a new `owner` are at rest. Reads every
/// key at each frame, so use it for a list that stays small.
pub fn entries<O: PartialEq + 'static, K: Eq + Hash + 'static>(
    id: impl Into<ElementId>,
    owner: O,
    keys: impl Iterator<Item = K>,
    window: &mut Window,
    cx: &mut App,
) -> Vec<Entry> {
    let now = cx.background_executor().now();
    let kept = window.use_keyed_state(id, cx, |_, _| None::<Listed<O, K>>);
    let starts = kept.update(cx, |kept, _| {
        let mut old = kept.take().filter(|kept| kept.owner == owner);
        let mut rows = HashMap::new();
        let mut starts = Vec::new();
        for key in keys {
            let start = match &mut old {
                Some(old) => old.rows.remove(&key).unwrap_or(Some(now)),
                None => None,
            };
            starts.push(start);
            rows.insert(key, start);
        }
        *kept = Some(Listed { owner, rows });
        starts
    });
    let entry = |start| Entry {
        open: 1.0 - Length::Move.left_since(start, window, cx),
        tint: Length::Tint.left_since(start, window, cx),
    };
    starts.into_iter().map(entry).collect()
}

/// Who asked for less motion. One is enough.
#[derive(Clone, Copy, Default)]
struct Less {
    app: bool,
    system: bool,
    /// A test asked for motion. The others see each change whole in its first frame.
    #[cfg(feature = "test-support")]
    moves: bool,
}

impl Global for Less {}

fn change_less(cx: &mut App, change: impl FnOnce(&mut Less)) {
    #[cfg(feature = "test-support")]
    let testing = cx.is_test();
    let less = cx.default_global::<Less>();
    change(less);
    let off = less.app || less.system;
    #[cfg(feature = "test-support")]
    let off = off || (testing && !less.moves);
    cx.set_reduce_motion(off);
}

/// The DM's own choice, in Settings.
pub fn less(app: bool, cx: &mut App) {
    change_less(cx, |less| less.app = app);
}

#[cfg(feature = "test-support")]
pub fn allow_in_test(cx: &mut App) {
    change_less(cx, |less| less.moves = true);
}

/// Reads the desktop's choice once, as Splat starts.
#[cfg(target_os = "linux")]
pub fn ask_system(cx: &mut App) {
    if cx.is_test() {
        return change_less(cx, |_| {});
    }
    let asked = cx.background_executor().spawn(async {
        let settings = ashpd::desktop::settings::Settings::new().await.ok()?;
        let read = settings.read::<u32>("org.freedesktop.appearance", "reduced-motion");
        read.await.ok()
    });
    cx.spawn(async move |cx| {
        if asked.await == Some(1) {
            cx.update(|cx| change_less(cx, |less| less.system = true));
        }
    })
    .detach();
}

#[cfg(not(target_os = "linux"))]
pub fn ask_system(cx: &mut App) {
    change_less(cx, |_| {});
}
