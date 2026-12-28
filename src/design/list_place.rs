//! A list’s place: the row at the top of its view, kept for each list, campaign and view, so a
//! list that the DM comes back to shows what it showed. A window has one [`Places`]
//! (`gui::kit::ListPlaces`); a page gives its rows’ ids and keeps no scroll.
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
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

impl ListPlace {
    fn at_start(&self) -> bool {
        self.index == 0 && self.within <= 0.0
    }

    /// The top row went away. Prefer a row below it to one above it.
    fn nearest(&mut self, count: usize, moved: impl Fn(usize) -> Option<(RowKey, usize)>) {
        let mut near = (self.index + 1..count).chain((0..self.index).rev());
        if let Some((row, index)) = near.find_map(moved) {
            self.row = row;
            self.index = index;
            self.within = 0.;
        }
    }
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
            Some(kept) if kept.at_start() => Some((0, 0.0)),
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

    /// The list shows its start at its next draw under that key.
    pub fn forget(&mut self, key: &PlaceKey) {
        self.kept.retain(|kept| kept.key != *key);
        self.shown.remove(key.list);
    }

    /// On a rebuild the next draw is a return. The old order only belongs to this view.
    fn rebuilding(&mut self, key: &PlaceKey) -> Option<&mut ListPlace> {
        if self.shown.remove(key.list) != Some(*key) {
            return None;
        }
        self.kept
            .iter_mut()
            .find(|place| place.key == *key && !place.at_start())
    }

    pub fn rebuilt(&mut self, key: &PlaceKey, old: &[RowKey], new: &[RowKey]) {
        let Some(top) = self.rebuilding(key) else {
            return;
        };
        if old.get(top.index) != Some(&top.row) || new.contains(&top.row) {
            return;
        }
        let positions: HashMap<_, _> = new.iter().copied().zip(0..).collect();
        top.nearest(old.len(), |at| Some((old[at], *positions.get(&old[at])?)));
    }

    /// The caller has both orders and can find the new position of an old row.
    pub fn rebuilt_by(
        &mut self,
        key: &PlaceKey,
        old_count: usize,
        moved: impl Fn(usize) -> (RowKey, Option<usize>),
    ) {
        self.regrouped_by(key, old_count, |at| {
            let (row, index) = moved(at);
            (row, index.map(|i| (row, i)))
        });
    }

    /// A group can keep its contents but change its key. Check the old key
    /// before following the group and keep its new key for the next draw.
    pub fn regrouped_by(
        &mut self,
        key: &PlaceKey,
        old_count: usize,
        moved: impl Fn(usize) -> (RowKey, Option<(RowKey, usize)>),
    ) {
        let Some(top) = self.rebuilding(key).filter(|top| top.index < old_count) else {
            return;
        };
        let (old, to) = moved(top.index);
        if old != top.row {
            return;
        }
        if let Some((row, index)) = to {
            top.row = row;
            top.index = index;
        } else {
            top.nearest(old_count, |at| moved(at).1);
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

        // At the very start, show the new first row even when the old one went away.
        let first = [8, 1, 6];
        list.scroll(0., &key, &last);
        list.places.rebuilt(&key, &order(&last), &order(&first));
        assert_eq!(
            list.draw(&key, &first),
            0.,
            "a measured list stays at the start"
        );
        list.scroll(0., &key, &first);
        list.places.rebuilt_by(&key, first.len(), |i| {
            (RowKey::of(&first[i]), (i > 0).then_some(i))
        });
        assert_eq!(
            list.draw(&key, &last),
            0.,
            "an indexed list stays at the start"
        );
    }

    #[test]
    fn a_quiet_frame_asks_for_two_rows() {
        let mut list = Drawn::default();
        let key = PlaceKey::new("tree", None);
        let ids: Vec<u32> = (0..20_000).collect();
        list.draw(&key, &ids);
        list.scroll(190_003.0, &key, &ids);
        list.scroll(190_003.0, &key, &ids);
        assert!((1..=2).contains(&list.asked.get()), "{}", list.asked.get());

        // The same row moves down one place, then goes away. A refresh can locate
        // just this row and, when it goes, the row after it.
        let mut more = ids.clone();
        more.insert(0, 20_000);
        let visits = Cell::new(0);
        list.places.rebuilt_by(&key, ids.len(), |at| {
            visits.set(visits.get() + 1);
            (RowKey::of(&ids[at]), Some(at + 1))
        });
        assert_eq!(list.draw(&key, &more), 190_013.0);
        assert_eq!(visits.replace(0), 1);
        assert!((1..=2).contains(&list.asked.get()));

        let mut fewer = more.clone();
        fewer.remove(19_001);
        let positions: HashMap<_, _> = fewer.iter().copied().zip(0..).collect();
        list.places.rebuilt_by(&key, more.len(), |at| {
            visits.set(visits.get() + 1);
            (RowKey::of(&more[at]), positions.get(&more[at]).copied())
        });
        assert_eq!(list.draw(&key, &fewer), 190_010.0);
        assert_eq!(visits.get(), 2);
        assert!((1..=2).contains(&list.asked.get()));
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
