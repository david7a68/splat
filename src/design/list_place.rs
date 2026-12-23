//! A list’s place: the row at the top of its view, kept for each list, campaign and view, so a
//! list that the DM comes back to shows what it showed. A window has one [`Places`]
//! (`gui::kit::ListPlaces`); a page gives its rows’ ids and keeps no scroll.
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use uuid::Uuid;

/// Each search is a view with a place, so the places are bounded here.
const KEPT: usize = 256;

/// A row by the id that the page has for it, never its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RowKey(u64);

impl RowKey {
    pub fn of(id: &impl Hash) -> Self {
        Self(hash(id))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaceKey {
    list: &'static str,
    campaign: Option<Uuid>,
    view: u64,
}

impl PlaceKey {
    pub fn new(list: &'static str, campaign: Option<Uuid>) -> Self {
        let view = 0;
        Self {
            list,
            campaign,
            view,
        }
    }

    /// `view` is all that the page makes the list from: every filter and the words.
    pub fn view(self, view: &impl Hash) -> Self {
        let view = hash(view);
        Self { view, ..self }
    }

    pub fn list(&self) -> &'static str {
        self.list
    }
}

/// The row at the top of a list, and how far into it the view starts. A page’s trail (the
/// Library’s Back) keeps one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ListPlace {
    key: PlaceKey,
    row: RowKey,
    index: usize,
    within: f32,
}

#[derive(Default)]
pub struct Places {
    /// The one not used for the longest time is first.
    kept: Vec<ListPlace>,
    /// The key each list was last drawn under: another key is a return.
    shown: HashMap<&'static str, PlaceKey>,
}

impl Places {
    /// Once per draw of a list, before the page moves it. Gives the place to show (the row’s
    /// number and the pixels into it) when the list comes back or its rows changed under its
    /// place. Else it keeps the place that shows, `top`. `row` gives the id of a row by its number.
    /// A list that did not change asks for two rows at most.
    pub fn keep(
        &mut self,
        key: &PlaceKey,
        top: impl FnOnce() -> Option<(usize, f32)>,
        count: usize,
        row: impl Fn(usize) -> Option<RowKey>,
    ) -> Option<(usize, f32)> {
        if count == 0 {
            // Another campaign’s list, or one that is not read yet.
            self.shown.remove(key.list);
            return None;
        }
        let returned = self.shown.insert(key.list, *key) != Some(*key);
        let kept = self.place(key);
        let same = kept.is_some_and(|kept| row(kept.index) == Some(kept.row));
        let shown = match kept {
            Some(kept) if same => returned.then_some((kept.index, kept.within)),
            // Rows that came above the very top of a list show.
            Some(kept) if kept.index == 0 && kept.within <= 0.0 => Some((0, 0.0)),
            Some(kept) => match (0..count).find(|&at| row(at) == Some(kept.row)) {
                Some(index) => Some((index, kept.within)),
                None => returned.then_some((0, 0.0)),
            },
            None => returned.then_some((0, 0.0)),
        };
        let now = shown.or_else(top);
        if let Some((index, within)) = now.map(|(index, within)| (index.min(count - 1), within))
            && let Some(row) = row(index)
        {
            let key = *key;
            self.remember(ListPlace {
                key,
                row,
                index,
                within,
            });
        }
        shown
    }

    /// A measured list moved its own scroll with a splice, so the kept number moves with it.
    pub fn splice(&mut self, key: &PlaceKey, removed: Range<usize>, inserted: usize) {
        if self.shown.get(key.list) != Some(key) {
            return;
        }
        if let Some(at) = self.kept.iter().position(|kept| kept.key == *key) {
            let index = &mut self.kept[at].index;
            if removed.end <= *index {
                *index = *index - removed.len() + inserted;
            } else if removed.start <= *index {
                self.kept.remove(at);
            }
        }
    }

    /// The list shows its start at its next draw under that key.
    pub fn forget(&mut self, key: &PlaceKey) {
        self.kept.retain(|kept| kept.key != *key);
        self.shown.remove(key.list);
    }

    /// The next draw is a return. If the old top went away in this view, keep the
    /// first surviving row below it, or the last one above it.
    pub fn rebuilt(&mut self, key: &PlaceKey, old: &[RowKey], new: &[RowKey]) {
        if self.shown.remove(key.list) != Some(*key) {
            return;
        }
        let Some(top) = self.kept.iter_mut().find(|place| place.key == *key) else {
            return;
        };
        if old.get(top.index) != Some(&top.row) || new.contains(&top.row) {
            return;
        }
        let positions: HashMap<_, _> = new.iter().copied().zip(0..).collect();
        let (before, after) = old.split_at(top.index);
        let mut near = after.iter().chain(before.iter().rev());
        if let Some((row, index)) = near.find_map(|row| positions.get_key_value(row)) {
            top.row = *row;
            top.index = *index;
            top.within = 0.;
        }
    }

    pub fn place(&self, key: &PlaceKey) -> Option<ListPlace> {
        let kept = self.kept.iter().rev();
        kept.copied().find(|kept| kept.key == *key)
    }

    /// The list shows `place` at its next draw under that key.
    pub fn restore(&mut self, place: ListPlace) {
        self.shown.remove(place.key.list);
        self.remember(place);
    }

    fn remember(&mut self, place: ListPlace) {
        let old = self.kept.iter().rposition(|kept| kept.key == place.key);
        if let Some(old) = old.or((self.kept.len() >= KEPT).then_some(0)) {
            self.kept.remove(old);
        }
        self.kept.push(place);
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

    /// One list with rows 10 px high, and how many rows its last draw asked for.
    #[derive(Default)]
    struct Drawn {
        places: Places,
        top: f32,
        asked: Cell<usize>,
    }

    impl Drawn {
        fn draw(&mut self, key: &PlaceKey, ids: &[u32]) -> f32 {
            self.asked.set(0);
            let top = ((self.top / 10.0) as usize, self.top % 10.0);
            let shown = self.places.keep(
                key,
                || Some(top),
                ids.len(),
                |at| {
                    self.asked.set(self.asked.get() + 1);
                    ids.get(at).map(RowKey::of)
                },
            );
            if let Some((index, within)) = shown {
                self.top = index as f32 * 10.0 + within;
            }
            self.top
        }

        fn scroll(&mut self, top: f32, key: &PlaceKey, ids: &[u32]) {
            self.top = top;
            assert_eq!(self.draw(key, ids), top, "a scroll is the DM’s");
        }
    }

    #[test]
    fn a_list_keeps_its_top_row_by_id_for_each_campaign_and_view() {
        let mut list = Drawn::default();
        let campaign = |id| PlaceKey::new("list", Some(Uuid::from_u128(id)));
        let (a, b, search) = (campaign(1), campaign(2), campaign(1).view(&"wolf"));
        let ids: Vec<u32> = (0..100).collect();
        let more: Vec<u32> = [500, 501].into_iter().chain(0..100).collect();
        list.draw(&a, &ids);
        list.scroll(203.0, &a, &ids);
        assert_eq!(list.draw(&a, &more), 223.0, "two rows came above");
        for other in [b, search] {
            assert_eq!(list.draw(&other, &ids), 0.0, "a place of its own");
            assert_eq!(
                list.draw(&other, &more),
                0.0,
                "rows above the very top show"
            );
            list.scroll(50.0, &other, &more);
            assert_eq!(list.draw(&a, &more), 223.0, "back to the first");
            assert_eq!(list.draw(&other, &more), 50.0);
            list.draw(&a, &more);
        }
        assert_eq!(list.draw(&b, &[]), 223.0, "an empty list has no place");
        assert_eq!(list.draw(&b, &more), 50.0);
        list.draw(&a, &more);
        let fewer: Vec<u32> = more.iter().copied().filter(|&id| id != 20).collect();
        assert_eq!(list.draw(&a, &fewer), 223.0, "the top row went");
        let place = list.places.place(&a).expect("a place");
        list.scroll(500.0, &a, &fewer);
        list.places.restore(place);
        assert_eq!(list.draw(&a, &fewer), 223.0, "a trail gives its place back");
    }

    #[test]
    fn a_rebuilt_list_follows_the_old_order_when_several_rows_go() {
        let mut list = Drawn::default();
        let key = PlaceKey::new("list", None);
        let order = |ids: &[u32]| ids.iter().map(RowKey::of).collect::<Vec<_>>();
        let old = [1, 2, 3, 4, 5, 6];
        let new = [6, 1, 5, 2];
        list.draw(&key, &old);
        list.scroll(23., &key, &old);
        list.places.rebuilt(&key, &order(&old), &order(&new));
        assert_eq!(list.draw(&key, &new), 20., "5 followed 3 and 4");
        let last = [7, 1, 6];
        list.places.rebuilt(&key, &order(&new), &order(&last));
        assert_eq!(list.draw(&key, &last), 10., "1 preceded 5 and 2");
    }

    #[test]
    fn a_quiet_frame_and_a_fold_ask_for_two_rows() {
        let mut list = Drawn::default();
        let key = PlaceKey::new("tree", None);
        let mut ids: Vec<u32> = (0..20_000).collect();
        list.draw(&key, &ids);
        list.scroll(190_003.0, &key, &ids);
        for (removed, inserted, top) in [
            (0..0, 0, 190_003.0),
            (1..101, 0, 189_003.0),
            (1..1, 100, 190_003.0),
            (19_000..19_002, 0, 190_000.0),
        ] {
            list.places.splice(&key, removed.clone(), inserted);
            ids.splice(removed, 1..1 + inserted as u32);
            list.scroll(top, &key, &ids);
            assert!((1..=2).contains(&list.asked.get()), "{}", list.asked.get());
        }
    }

    #[test]
    fn a_place_in_use_stays_and_an_old_one_goes() {
        let mut list = Drawn::default();
        let (first, ids) = (PlaceKey::new("list", None), Vec::from_iter(0..100));
        list.draw(&first, &ids);
        list.scroll(70.0, &first, &ids);
        for words in 0..KEPT * 2 {
            list.draw(&first.view(&words), &ids);
            if words % 100 == 0 {
                assert_eq!(list.draw(&first, &ids), 70.0);
            }
        }
        assert_eq!(list.places.kept.len(), KEPT);
    }
}
