use crate::design::list_place::Places;
pub use crate::design::list_place::{ListPlace, PlaceKey, RowKey};
use gpui::{ListOffset, ListState, Pixels, ScrollStrategy, UniformListScrollHandle, px};
use std::collections::HashMap;

pub trait Scroller {
    fn top(&self, laid: Option<usize>) -> Option<(usize, f32)>;
    fn show(&self, index: usize, within: f32, laid: Option<usize>);
    /// The rows get another height now, so the place needs another offset.
    fn resized(&self, _laid: Option<usize>) -> bool {
        false
    }
}

fn uniform_row_height(handle: &UniformListScrollHandle, laid: Option<usize>) -> Option<f32> {
    let size = handle.0.borrow().last_item_size?;
    let height = f32::from(size.contents.height) / laid.filter(|&rows| rows > 0)? as f32;
    (height > 0.0).then_some(height)
}

impl Scroller for UniformListScrollHandle {
    fn top(&self, laid: Option<usize>) -> Option<(usize, f32)> {
        let height = uniform_row_height(self, laid)?;
        let offset = -f32::from(self.0.borrow().base_handle.offset().y);
        let index = (offset / height).floor().max(0.0);
        Some((index as usize, offset - index * height))
    }

    fn show(&self, index: usize, within: f32, laid: Option<usize>) {
        match uniform_row_height(self, laid) {
            Some(height) => {
                let base = self.0.borrow().base_handle.clone();
                base.set_offset(gpui::point(
                    base.offset().x,
                    px(-(index as f32 * height + within)),
                ));
            }
            None => self.scroll_to_item_strict(index, ScrollStrategy::Top),
        }
    }
}

/// A uniform list whose rows can have another height than at its last draw.
pub struct Rows<'a>(pub &'a UniformListScrollHandle, pub Pixels);

impl Scroller for Rows<'_> {
    fn top(&self, laid: Option<usize>) -> Option<(usize, f32)> {
        self.0.top(laid)
    }

    fn show(&self, index: usize, within: f32, _laid: Option<usize>) {
        let base = self.0.0.borrow().base_handle.clone();
        // A place past the end of a lower row shows that row whole.
        let within = Some(px(within)).filter(|within| *within < self.1);
        let top = self.1 * index as f32 + within.unwrap_or_default();
        base.set_offset(gpui::point(base.offset().x, -top));
    }

    fn resized(&self, laid: Option<usize>) -> bool {
        uniform_row_height(self.0, laid).is_some_and(|height| (px(height) - self.1).abs() > px(0.5))
    }
}

impl Scroller for ListState {
    fn top(&self, _laid: Option<usize>) -> Option<(usize, f32)> {
        (self.item_count() > 0).then(|| {
            let top = self.logical_scroll_top();
            (top.item_ix, f32::from(top.offset_in_item))
        })
    }

    fn show(&self, index: usize, within: f32, _laid: Option<usize>) {
        self.scroll_to(ListOffset {
            item_ix: index,
            offset_in_item: px(within),
        });
    }
}

#[derive(Default)]
pub struct ListPlaces {
    places: Places,
    laid: HashMap<&'static str, usize>,
    /// Only the current order of each measured list. Search history keeps a single row per view.
    orders: HashMap<&'static str, Vec<RowKey>>,
}

impl ListPlaces {
    pub fn keep(
        &mut self,
        key: &PlaceKey,
        scroll: &impl Scroller,
        count: usize,
        row: impl Fn(usize) -> Option<RowKey>,
    ) {
        // The count this list was drawn with last: a uniform list's row height comes from it.
        let laid = self.laid.insert(key.list(), count);
        let shown = self.places.keep(key, || scroll.top(laid), count, row);
        let shown = shown.or_else(|| scroll.top(laid).filter(|_| scroll.resized(laid)));
        if let Some((index, within)) = shown {
            scroll.show(index, within, laid);
        }
    }

    pub fn measured(
        &mut self,
        key: &PlaceKey,
        scroll: &ListState,
        rebuilt: bool,
        rows: impl Iterator<Item = RowKey>,
    ) {
        let order = self.orders.entry(key.list()).or_default();
        if rebuilt {
            let new: Vec<_> = rows.collect();
            self.places.rebuilt(key, order, &new);
            *order = new;
        }
        let top = || scroll.top(None);
        let row = |at: usize| order.get(at).copied();
        if let Some((index, within)) = self.places.keep(key, top, order.len(), row) {
            scroll.show(index, within, None);
        }
    }

    /// Before `keep` on a refresh, give each requested old row's key and its new position.
    pub fn rebuilt_by(
        &mut self,
        key: &PlaceKey,
        old_count: usize,
        moved: impl Fn(usize) -> (RowKey, Option<usize>),
    ) {
        self.places.rebuilt_by(key, old_count, moved);
    }

    /// Like rebuilt_by for groups whose first member can change. Give the old
    /// key and, for a surviving group, its new key and position.
    pub fn regrouped_by(
        &mut self,
        key: &PlaceKey,
        old_count: usize,
        moved: impl Fn(usize) -> (RowKey, Option<(RowKey, usize)>),
    ) {
        self.places.regrouped_by(key, old_count, moved);
    }

    pub fn forget(&mut self, key: &PlaceKey) {
        self.places.forget(key);
    }

    pub fn place(&self, key: &PlaceKey) -> Option<ListPlace> {
        self.places.place(key)
    }

    pub fn restore(&mut self, place: ListPlace) {
        self.places.restore(place);
    }
}

#[cfg(feature = "test-support")]
impl ListPlaces {
    /// The number of individual keys kept for a list instead of looking them up.
    pub fn measured_keys(&self, list: &str) -> usize {
        self.orders.get(list).map_or(0, Vec::len)
    }
}
