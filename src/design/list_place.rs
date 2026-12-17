//! A list's place (`design-system.md`, Lists keep their place): the row at the top of its view,
//! kept for each list, campaign and view, so a list the DM comes back to shows what it showed.
//! A page gives its rows' ids; it keeps no scroll of its own.
//!
//! [`Places`] holds, for each [`PlaceKey`], the row at the top by its id (never its number) and
//! how far into it the view starts. The window owns one (`gui::kit::ListPlaces`). Each draw of a
//! list calls [`Places::keep`] once, before the page moves the list itself (a reveal):
//!
//! - The list is shown again under another key (another campaign, another view of the same list,
//!   or the first draw): it goes to its key's kept row, or to its top when it has none.
//! - The rows changed under the kept row (a note added above it, a sync, a new search order): the
//!   kept row comes back to the top if it is still there. A list at its very top stays there, so
//!   rows that came above it show.
//! - Else nothing moves; the place shown is kept again.
//!
//! A frame where nothing changed costs a map look-up and one row id; only a changed list looks
//! for its kept row, once. A page's trail (the Library's Back) keeps a [`ListPlace`] that
//! [`Places::place`] makes, and gives it back to [`Places::restore`]: one mechanism for both.
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use uuid::Uuid;

/// How many kept places the window holds; the least recently used leaves first. A search gives
/// each set of words a view of its own, so the count is bounded here, not by the lists.
const KEPT: usize = 256;

/// A row's identity in its list: from the id the page keeps for it, never its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RowKey(u64);

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many row keys this thread made: a test counts a quiet frame's work through a page's
    /// whole draw.
    static KEYS_MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many row keys this thread made so far.
#[cfg(any(test, feature = "test-support"))]
pub fn keys_made() -> usize {
    KEYS_MADE.with(std::cell::Cell::get)
}

impl RowKey {
    /// The key of the row whose id is `id`.
    pub fn of(id: &impl Hash) -> Self {
        #[cfg(any(test, feature = "test-support"))]
        KEYS_MADE.with(|made| made.set(made.get() + 1));
        Self(hash(id))
    }
}

/// Which list: its name, the campaign it shows and its view.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PlaceKey {
    list: &'static str,
    campaign: Option<Uuid>,
    view: u64,
}

impl PlaceKey {
    /// The list `list` of `campaign`, in its one view.
    pub fn new(list: &'static str, campaign: Option<Uuid>) -> Self {
        Self {
            list,
            campaign,
            view: 0,
        }
    }

    /// The same list in the view `view`: each view keeps its own place. `view` is the one value
    /// the page makes the list from (all its filters and words), never a part of it, so a new
    /// filter is in the key as soon as it is in the list.
    pub fn view(self, view: &impl Hash) -> Self {
        Self {
            view: hash(view),
            ..self
        }
    }

    /// The list's name.
    pub fn list(&self) -> &'static str {
        self.list
    }
}

/// The row at the top of a list's view, and how far into it the view starts.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Anchor {
    row: RowKey,
    /// Where the row was when kept: a list that did not change finds it there in one step.
    index: usize,
    within: f32,
}

/// One list's place, kept by a page's trail (the Library's Back): made by [`Places::place`],
/// given back to [`Places::restore`].
#[derive(Clone, Debug, PartialEq)]
pub struct ListPlace {
    key: PlaceKey,
    anchor: Anchor,
}

/// The kept list places of one window.
#[derive(Default)]
pub struct Places {
    /// Each place, with when it was last used (`clock`).
    kept: HashMap<PlaceKey, (Anchor, u64)>,
    clock: u64,
    /// The key each list was last drawn under: another key is a return.
    shown: HashMap<&'static str, PlaceKey>,
}

impl Places {
    /// Once per draw of the list `key`, before the page moves it itself: the place to show
    /// (the row's number, and the pixels into it) when the list is shown again or its rows
    /// changed under its kept place; else None, and the place shown (`top`: the row at the top
    /// of the last layout and the pixels into it) is kept. `count` rows; `row` is the id of a
    /// row by its number, in one step. The caller shows what it gets.
    pub fn keep(
        &mut self,
        key: &PlaceKey,
        top: impl FnOnce() -> Option<(usize, f32)>,
        count: usize,
        row: impl Fn(usize) -> Option<RowKey>,
    ) -> Option<(usize, f32)> {
        if count == 0 {
            // An empty list (another campaign's, or one whose rows are not read yet) has no
            // place, and the scroll it drew in may have moved: the next draw with rows is a
            // return.
            self.shown.remove(key.list);
            return None;
        }
        let returned = self.shown.get(key.list) != Some(key);
        if returned {
            self.shown.insert(key.list, key.clone());
        }
        let kept = self.kept.get(key).map(|(anchor, _)| *anchor);
        let at_kept = kept.and_then(|anchor| row(anchor.index));
        let shown = match kept {
            Some(anchor) if returned || at_kept != Some(anchor.row) => {
                if anchor.index == 0 && anchor.within <= 0.0 {
                    // A list at its very top stays there: rows that came above show.
                    Some((0, 0.0))
                } else if at_kept == Some(anchor.row) {
                    Some((anchor.index, anchor.within))
                } else {
                    // The rows changed: look for the kept row once. Its place is kept again
                    // below, so the next frame finds it in one step.
                    match (0..count).find(|&at| row(at) == Some(anchor.row)) {
                        Some(index) => Some((index, anchor.within)),
                        None if returned => Some((0, 0.0)),
                        // The kept row is gone: the list stays where it is.
                        None => None,
                    }
                }
            }
            None if returned => Some((0, 0.0)),
            _ => None,
        };
        if let Some((index, within)) = shown {
            // The row now at the top is kept, not the row that was: at the top, that is a row
            // that came above.
            if let Some(id) = row(index) {
                self.remember(
                    key,
                    Anchor {
                        row: id,
                        index,
                        within,
                    },
                );
            }
            return shown;
        }
        if let Some((index, within)) = top() {
            let index = index.min(count - 1);
            if let Some(id) = row(index) {
                self.remember(
                    key,
                    Anchor {
                        row: id,
                        index,
                        within,
                    },
                );
            }
        }
        None
    }

    /// A measured list shifted its scroll position with a splice. Move the
    /// cached row number by the same amount, so even a fold well above the
    /// viewport needs no search. If the row vanished, keep the new top.
    pub fn splice(&mut self, key: &PlaceKey, removed: std::ops::Range<usize>, inserted: usize) {
        if self.shown.get(key.list) != Some(key) {
            return;
        }
        if let Some((anchor, _)) = self.kept.get_mut(key) {
            if removed.contains(&anchor.index) {
                self.kept.remove(key);
            } else if removed.end <= anchor.index {
                anchor.index = anchor.index - removed.len() + inserted;
            }
        }
    }

    /// The page built the list `key` again (a virtual list's rows spliced anew, which moves it
    /// to its top): its next `keep` brings back its kept place as a return does.
    pub fn rebuilt(&mut self, key: &PlaceKey) {
        self.shown.remove(key.list);
    }

    /// The place kept for `key`, for a trail to keep.
    pub fn place(&self, key: &PlaceKey) -> Option<ListPlace> {
        self.kept.get(key).map(|(anchor, _)| ListPlace {
            key: key.clone(),
            anchor: *anchor,
        })
    }

    /// A trail goes back to `place`: its list shows it at its next `keep` under that key.
    pub fn restore(&mut self, place: ListPlace) {
        self.shown.remove(place.key.list);
        self.remember(&place.key, place.anchor);
    }

    fn remember(&mut self, key: &PlaceKey, anchor: Anchor) {
        self.clock += 1;
        let clock = self.clock;
        if let Some(kept) = self.kept.get_mut(key) {
            *kept = (anchor, clock);
            return;
        }
        if self.kept.len() >= KEPT {
            // The least recently used place leaves: a look over a bounded map, only when a new
            // place comes in.
            let oldest = self
                .kept
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(key, _)| key.clone());
            if let Some(oldest) = oldest {
                self.kept.remove(&oldest);
            }
        }
        self.kept.insert(key.clone(), (anchor, clock));
    }
}

fn hash(value: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// A scroll of rows 10 px high.
    #[derive(Default)]
    struct Rows {
        top: Cell<f32>,
    }

    impl Rows {
        fn top(&self) -> Option<(usize, f32)> {
            let top = self.top.get();
            Some(((top / 10.0) as usize, top % 10.0))
        }
    }

    fn keep(places: &mut Places, key: &PlaceKey, scroll: &Rows, ids: &[u32]) {
        let shown = places.keep(
            key,
            || scroll.top(),
            ids.len(),
            |at| ids.get(at).map(RowKey::of),
        );
        if let Some((index, within)) = shown {
            scroll.top.set(index as f32 * 10.0 + within);
        }
    }

    #[test]
    fn a_list_keeps_its_top_row_by_id_for_each_campaign_and_view() {
        let mut places = Places::default();
        let scroll = Rows::default();
        let a = PlaceKey::new("list", None);
        let ids: Vec<u32> = (0..100).collect();
        keep(&mut places, &a, &scroll, &ids);
        scroll.top.set(203.0);
        keep(&mut places, &a, &scroll, &ids);
        // Two rows come in above row 20 while the list is away: row 20 stays at the top.
        let more: Vec<u32> = [500, 501].into_iter().chain(0..100).collect();
        keep(&mut places, &a, &scroll, &more);
        assert_eq!(scroll.top.get(), 223.0, "the top row is kept by its id");
        // Another campaign's list has a place of its own: its top.
        let b = PlaceKey::new("list", Some(Uuid::from_u128(1)));
        keep(&mut places, &b, &scroll, &ids);
        assert_eq!(scroll.top.get(), 0.0, "another campaign starts at its top");
        scroll.top.set(50.0);
        keep(&mut places, &b, &scroll, &ids);
        // Back to the first: its row 20, three pixels in.
        keep(&mut places, &a, &scroll, &more);
        assert_eq!(
            scroll.top.get(),
            223.0,
            "the first campaign's place comes back"
        );
        // Another view of it, then back.
        let view = a.clone().view(&"search");
        keep(&mut places, &view, &scroll, &ids);
        assert_eq!(scroll.top.get(), 0.0);
        keep(&mut places, &a, &scroll, &more);
        assert_eq!(scroll.top.get(), 223.0, "each view keeps its own place");
        // A list at its very top stays at its top when rows come above; then the DM scrolls
        // and the list stays where the DM put it.
        let top = PlaceKey::new("list", Some(Uuid::from_u128(2)));
        keep(&mut places, &top, &scroll, &ids);
        keep(&mut places, &top, &scroll, &more);
        assert_eq!(scroll.top.get(), 0.0, "rows that came above the top show");
        scroll.top.set(40.0);
        keep(&mut places, &top, &scroll, &more);
        keep(&mut places, &top, &scroll, &more);
        assert_eq!(
            scroll.top.get(),
            40.0,
            "a new first row holds no list at the top"
        );
        keep(&mut places, &a, &scroll, &more);
        assert_eq!(scroll.top.get(), 223.0);
        // The top row is deleted: the list stays where it is.
        let fewer: Vec<u32> = more.iter().copied().filter(|&id| id != 20).collect();
        keep(&mut places, &a, &scroll, &fewer);
        assert_eq!(scroll.top.get(), 223.0, "a deleted top row moves nothing");
        // A trail keeps a place and gives it back.
        let kept = places.place(&a).expect("a's place");
        scroll.top.set(500.0);
        keep(&mut places, &a, &scroll, &fewer);
        places.restore(kept);
        keep(&mut places, &a, &scroll, &fewer);
        assert_eq!(scroll.top.get(), 223.0, "a trail's place comes back");
    }

    #[test]
    fn a_frame_where_nothing_changed_looks_at_one_row() {
        let mut places = Places::default();
        let scroll = Rows::default();
        let key = PlaceKey::new("list", None);
        let ids: Vec<u32> = (0..1000).collect();
        keep(&mut places, &key, &scroll, &ids);
        scroll.top.set(5000.0);
        keep(&mut places, &key, &scroll, &ids);
        let asked = Cell::new(0);
        places.keep(
            &key,
            || scroll.top(),
            ids.len(),
            |at| {
                asked.set(asked.get() + 1);
                ids.get(at).map(RowKey::of)
            },
        );
        assert!(
            asked.get() <= 2,
            "a quiet frame asked for {} rows",
            asked.get()
        );
    }

    #[test]
    fn a_measured_branch_moves_the_anchor_without_searching() {
        let mut places = Places::default();
        let key = PlaceKey::new("tree", None);
        let scroll = Rows::default();
        let mut ids: Vec<_> = (0..20_000).collect();
        keep(&mut places, &key, &scroll, &ids);
        scroll.top.set(190_003.0);
        keep(&mut places, &key, &scroll, &ids);
        // GPUI moves the scroll anchor with each splice, including a removal
        // that hides the top row itself.
        for (removed, inserted, top) in [
            (1..101, 0, 189_003.),
            (1..1, 100, 190_003.),
            (19_000..19_002, 0, 190_000.),
        ] {
            places.splice(&key, removed.clone(), inserted);
            ids.splice(removed, 1..1 + inserted as u32);
            scroll.top.set(top);
            let before = keys_made();
            keep(&mut places, &key, &scroll, &ids);
            assert!(
                (1..=2).contains(&(keys_made() - before)),
                "only the anchor and the top row"
            );
            let anchor = places.place(&key).unwrap().anchor;
            assert_eq!(anchor.index, (top / 10.) as usize);
            assert_eq!(anchor.within, top % 10.);
            assert_eq!(anchor.row, RowKey::of(&ids[anchor.index]));
        }
    }

    #[test]
    fn the_least_recently_used_place_leaves_first() {
        let mut places = Places::default();
        let scroll = Rows::default();
        let ids: Vec<u32> = (0..100).collect();
        let first = PlaceKey::new("list", None);
        keep(&mut places, &first, &scroll, &ids);
        scroll.top.set(70.0);
        keep(&mut places, &first, &scroll, &ids);
        // Many searches, each a view; the first list is used again between them.
        for words in 0..KEPT * 2 {
            let view = PlaceKey::new("list", None).view(&words);
            keep(&mut places, &view, &scroll, &ids);
            if words % 100 == 0 {
                keep(&mut places, &first, &scroll, &ids);
            }
        }
        assert!(places.kept.len() <= KEPT, "{} places", places.kept.len());
        scroll.top.set(0.0);
        keep(&mut places, &first, &scroll, &ids);
        assert_eq!(scroll.top.get(), 70.0, "a place in use stays");
    }
}
