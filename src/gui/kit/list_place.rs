//! A list's place (`design-system.md`, Lists keep their place): the row at the top of its view,
//! kept by the window for each list, campaign and view, so a list the DM comes back to shows
//! what it showed. A page gives its rows' ids; it keeps no scroll of its own.
//!
//! The window's [`ListPlaces`] (`SplatRoot::pages.lists`) holds, for each [`PlaceKey`], the row
//! at the top by its id (never its number) and how far into it the view starts. Each draw of a
//! list calls [`ListPlaces::keep`] once, before the page moves the list itself (a reveal):
//!
//! - The list is shown again under another key (another campaign, another view of the same list,
//!   or the first draw): it goes to its key's kept row, or to its top when it has none.
//! - The rows changed under the kept row (a note added above it, a sync, a new search order): the
//!   kept row comes back to the top if it is still there. A list at its very top stays there, so
//!   rows that came above it show.
//! - Else nothing moves; the place shown is kept again.
//!
//! A frame where nothing changed costs a map look-up and one row id; only a changed list looks
//! for its kept row, once (`find`). A column whose rows are all built (`kept_column`) keeps its
//! scroll in a handle that the window keeps, so its place outlasts a visit to another page.
use crate::gui::theme::SCROLL_BAR_WIDTH;
use gpui::{
    AnyElement, ElementId, InteractiveElement, IntoElement, ListOffset, ListState, ParentElement,
    Pixels, ScrollHandle, ScrollStrategy, StatefulInteractiveElement, Styled,
    UniformListScrollHandle, div, px,
};
use gpui_component::scroll::ScrollableElement;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use uuid::Uuid;

/// How many kept places the window holds before it forgets the ones not shown now. A search
/// gives each set of words a view of its own, so the count is bounded here, not by the lists.
const KEPT: usize = 256;

/// A row's identity in its list: from the id the page keeps for it, never its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RowKey(u64);

impl RowKey {
    /// The key of the row whose id is `id`.
    pub fn of(id: &impl Hash) -> Self {
        Self(hash(id))
    }
}

/// Which list: its name, the campaign it shows and its view (a scope, a search).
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

    /// The same list in the view `view` (a scope, a section, a search): each view keeps its own
    /// place.
    pub fn view(self, view: &impl Hash) -> Self {
        Self {
            view: hash(view),
            ..self
        }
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

/// A list's scroll, as `ListPlaces` reads and moves it.
pub trait Scroller {
    /// The row at the top of the view and how far into it the view starts, from the last
    /// layout. None before the list was laid out.
    fn top(&self) -> Option<(usize, f32)>;
    /// Show row `index` at the top, `within` pixels into it.
    fn show(&self, index: usize, within: f32);
}

impl Scroller for ScrollHandle {
    fn top(&self) -> Option<(usize, f32)> {
        (self.children_count() > 0).then(|| {
            let (index, offset) = self.logical_scroll_top();
            (index, -f32::from(offset))
        })
    }

    fn show(&self, index: usize, _within: f32) {
        // The rows' bounds are known only after the next layout: the row comes to the top
        // there.
        if index == 0 {
            self.set_offset(gpui::point(self.offset().x, px(0.0)));
        } else {
            self.scroll_to_top_of_item(index);
        }
    }
}

impl Scroller for UniformListScrollHandle {
    fn top(&self) -> Option<(usize, f32)> {
        let state = self.0.borrow();
        let height = f32::from(state.last_item_size?.item.height);
        (height > 0.0).then(|| {
            let offset = -f32::from(state.base_handle.offset().y);
            let index = (offset / height).floor().max(0.0);
            (index as usize, offset - index * height)
        })
    }

    fn show(&self, index: usize, within: f32) {
        let height = self
            .0
            .borrow()
            .last_item_size
            .map(|size| f32::from(size.item.height));
        match height {
            Some(height) if height > 0.0 => {
                let base = self.0.borrow().base_handle.clone();
                base.set_offset(gpui::point(
                    base.offset().x,
                    px(-(index as f32 * height + within)),
                ));
            }
            _ => self.scroll_to_item_strict(index, ScrollStrategy::Top),
        }
    }
}

impl Scroller for ListState {
    fn top(&self) -> Option<(usize, f32)> {
        (self.item_count() > 0).then(|| {
            let top = self.logical_scroll_top();
            (top.item_ix, f32::from(top.offset_in_item))
        })
    }

    fn show(&self, index: usize, within: f32) {
        self.scroll_to(ListOffset {
            item_ix: index,
            offset_in_item: px(within),
        });
    }
}

/// The window's kept list places, one per list, campaign and view. A field of the window's root
/// (`pages::States::lists`): a window's places are its own.
#[derive(Default)]
pub struct ListPlaces {
    kept: HashMap<PlaceKey, Anchor>,
    /// The key each list was last drawn under: another key is a return.
    shown: HashMap<&'static str, PlaceKey>,
    /// The scroll of each `kept_column`, kept here so it outlasts the frames its page is away.
    columns: HashMap<&'static str, ScrollHandle>,
}

impl ListPlaces {
    /// Once per draw of the list `key`, before the page moves it itself: bring back its kept
    /// place when it is shown again or its rows changed under that place, then keep the place
    /// shown. `count` rows; `row` is the id of a row by its number, in one step.
    pub fn keep(
        &mut self,
        key: &PlaceKey,
        scroll: &impl Scroller,
        count: usize,
        row: impl Fn(usize) -> Option<RowKey>,
    ) {
        if count == 0 {
            // An empty list (or one whose rows are not read yet) has no place: the next draw
            // with rows is still the return.
            return;
        }
        let returned = self.shown.get(key.list) != Some(key);
        if returned {
            self.shown.insert(key.list, key.clone());
        }
        match self.kept.get(key).copied() {
            Some(anchor) if returned || row(anchor.index) != Some(anchor.row) => {
                let index = if anchor.index == 0 && anchor.within <= 0.0 {
                    // A list at its very top stays there: rows that came above show.
                    Some(0)
                } else if row(anchor.index) == Some(anchor.row) {
                    Some(anchor.index)
                } else {
                    // The rows changed: look for the kept row once. Its place is kept again
                    // below, so the next frame finds it in one step.
                    (0..count).find(|&at| row(at) == Some(anchor.row))
                };
                match index {
                    Some(index) => {
                        scroll.show(index, anchor.within);
                        self.kept.insert(key.clone(), Anchor { index, ..anchor });
                        return;
                    }
                    None if returned => scroll.show(0, 0.0),
                    None => {}
                }
            }
            None if returned => scroll.show(0, 0.0),
            _ => {}
        }
        if let Some((index, within)) = scroll.top()
            && let Some(id) = row(index.min(count - 1))
        {
            self.remember(
                key,
                Anchor {
                    row: id,
                    index: index.min(count - 1),
                    within,
                },
            );
        }
    }

    /// The page built the list `key` again (a virtual list's rows spliced anew, which moves it
    /// to its top): its next `keep` brings back its kept place as a return does.
    pub fn rebuilt(&mut self, key: &PlaceKey) {
        self.shown.remove(key.list);
    }

    fn remember(&mut self, key: &PlaceKey, anchor: Anchor) {
        if let Some(kept) = self.kept.get_mut(key) {
            *kept = anchor;
            return;
        }
        if self.kept.len() >= KEPT {
            let shown = &self.shown;
            self.kept.retain(|key, _| shown.get(key.list) == Some(key));
        }
        self.kept.insert(key.clone(), anchor);
    }

    /// The scroll handle the window keeps for the column `list`.
    fn column(&mut self, list: &'static str) -> ScrollHandle {
        self.columns.entry(list).or_default().clone()
    }
}

/// A list whose rows are all built, each with its id: a scroll column (`scroll_column_with`)
/// whose place the window keeps (`ListPlaces`). The rows are the column's own children, `gap`
/// apart; the element id is the key's list name.
pub fn kept_column(
    places: &mut ListPlaces,
    key: &PlaceKey,
    gap: Pixels,
    rows: Vec<(RowKey, AnyElement)>,
) -> AnyElement {
    let handle = places.column(key.list);
    places.keep(key, &handle, rows.len(), |at| {
        rows.get(at).map(|(id, _)| *id)
    });
    let id = ElementId::Name(key.list.into());
    div()
        .id(ElementId::NamedChild(
            std::sync::Arc::new(id.clone()),
            "frame".into(),
        ))
        .relative()
        .size_full()
        .min_h_0()
        .child(
            div()
                .id(id)
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&handle)
                .flex()
                .flex_col()
                .gap(gap)
                .pr(SCROLL_BAR_WIDTH)
                .children(rows.into_iter().map(|(_, row)| row)),
        )
        .vertical_scrollbar(&handle)
        .into_any_element()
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

    impl Scroller for Rows {
        fn top(&self) -> Option<(usize, f32)> {
            let top = self.top.get();
            Some(((top / 10.0) as usize, top % 10.0))
        }
        fn show(&self, index: usize, within: f32) {
            self.top.set(index as f32 * 10.0 + within);
        }
    }

    fn keep(places: &mut ListPlaces, key: &PlaceKey, scroll: &Rows, ids: &[u32]) {
        places.keep(key, scroll, ids.len(), |at| ids.get(at).map(RowKey::of));
    }

    #[test]
    fn a_list_keeps_its_top_row_by_id_for_each_campaign_and_view() {
        let mut places = ListPlaces::default();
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
        // A list at its very top stays at its top when rows come above.
        let top = PlaceKey::new("list", Some(Uuid::from_u128(2)));
        keep(&mut places, &top, &scroll, &ids);
        keep(&mut places, &top, &scroll, &more);
        assert_eq!(scroll.top.get(), 0.0, "rows that came above the top show");
        keep(&mut places, &a, &scroll, &more);
        assert_eq!(scroll.top.get(), 223.0);
        // The top row is deleted: the list stays where it is.
        let fewer: Vec<u32> = more.iter().copied().filter(|&id| id != 20).collect();
        keep(&mut places, &a, &scroll, &fewer);
        assert_eq!(scroll.top.get(), 223.0, "a deleted top row moves nothing");
    }

    #[test]
    fn a_frame_where_nothing_changed_looks_at_one_row() {
        let mut places = ListPlaces::default();
        let scroll = Rows::default();
        let key = PlaceKey::new("list", None);
        let ids: Vec<u32> = (0..1000).collect();
        keep(&mut places, &key, &scroll, &ids);
        scroll.top.set(5000.0);
        keep(&mut places, &key, &scroll, &ids);
        let asked = Cell::new(0);
        places.keep(&key, &scroll, ids.len(), |at| {
            asked.set(asked.get() + 1);
            ids.get(at).map(RowKey::of)
        });
        assert!(
            asked.get() <= 2,
            "a quiet frame asked for {} rows",
            asked.get()
        );
    }

    #[test]
    fn the_kept_places_are_bounded() {
        let mut places = ListPlaces::default();
        let scroll = Rows::default();
        let ids: Vec<u32> = (0..10).collect();
        for words in 0..(KEPT * 2) {
            let key = PlaceKey::new("list", None).view(&words);
            keep(&mut places, &key, &scroll, &ids);
        }
        assert!(places.kept.len() <= KEPT);
    }
}
