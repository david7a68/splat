use crate::design::list_place::Places;
pub use crate::design::list_place::{ListPlace, PlaceKey, RowKey};
use gpui::{ListOffset, ListState, ScrollStrategy, UniformListScrollHandle, px};
use std::collections::HashMap;

pub trait Scroller {
    fn top(&self, laid: Option<usize>) -> Option<(usize, f32)>;
    fn show(&self, index: usize, within: f32, laid: Option<usize>);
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
        if let Some((index, within)) = self.places.keep(key, || scroll.top(laid), count, row) {
            scroll.show(index, within, laid);
        }
    }

    pub fn splice(
        &mut self,
        key: &PlaceKey,
        state: &ListState,
        removed: std::ops::Range<usize>,
        inserted: usize,
    ) {
        self.places.splice(key, removed.clone(), inserted);
        state.splice(removed, inserted);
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

    pub fn place(&self, key: &PlaceKey) -> Option<ListPlace> {
        self.places.place(key)
    }

    pub fn restore(&mut self, place: ListPlace) {
        self.places.restore(place);
    }
}
