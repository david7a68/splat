use crate::design::list_place::Places;
pub use crate::design::list_place::{ListPlace, PlaceKey, RowKey};
use crate::gui::theme::SCROLL_BAR_WIDTH;
use gpui::{
    AnyElement, ElementId, InteractiveElement, IntoElement, ListOffset, ListState, ParentElement,
    Pixels, ScrollHandle, ScrollStrategy, StatefulInteractiveElement, Styled,
    UniformListScrollHandle, Window, div, px,
};
use gpui_component::scroll::ScrollableElement;
use std::collections::HashMap;

pub trait Scroller {
    fn top(&self, laid: Option<usize>) -> Option<(usize, f32)>;
    fn show(&self, index: usize, within: f32, laid: Option<usize>);
}

impl Scroller for ScrollHandle {
    fn top(&self, _laid: Option<usize>) -> Option<(usize, f32)> {
        (self.children_count() > 0).then(|| {
            let (index, offset) = self.logical_scroll_top();
            (index, -f32::from(offset))
        })
    }

    fn show(&self, index: usize, within: f32, _laid: Option<usize>) {
        // The rows' bounds are from the last layout, and leave out the scroll.
        match self.bounds_for_item(index) {
            Some(item) => self.set_offset(gpui::point(
                self.offset().x,
                self.bounds().top() - item.top() - px(within),
            )),
            None if index == 0 => self.set_offset(gpui::point(self.offset().x, px(0.0))),
            None => self.scroll_to_top_of_item(index),
        }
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
    columns: HashMap<&'static str, ScrollHandle>,
    settle: HashMap<&'static str, (PlaceKey, usize, f32)>,
    laid: HashMap<&'static str, usize>,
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

    pub fn rebuilt(&mut self, key: &PlaceKey) {
        self.places.rebuilt(key);
    }

    pub fn place(&self, key: &PlaceKey) -> Option<ListPlace> {
        self.places.place(key)
    }

    pub fn restore(&mut self, place: ListPlace) {
        self.places.restore(place);
    }

    fn column(&mut self, list: &'static str) -> ScrollHandle {
        self.columns.entry(list).or_default().clone()
    }
}

pub fn kept_column(
    places: &mut ListPlaces,
    key: &PlaceKey,
    gap: Pixels,
    rows: Vec<AnyElement>,
    row: impl Fn(usize) -> Option<RowKey>,
    window: &Window,
) -> AnyElement {
    let list = key.list();
    let handle = places.column(list);
    // The last frame showed a place from older bounds: show it again from that frame's layout.
    if let Some((shown, index, within)) = places.settle.remove(list)
        && shown == *key
    {
        handle.show(index, within, None);
    }
    if let Some((index, within)) = places
        .places
        .keep(key, || handle.top(None), rows.len(), row)
    {
        handle.show(index, within, None);
        places.settle.insert(list, (key.clone(), index, within));
        window.request_animation_frame();
    }
    let id = ElementId::Name(list.into());
    // A control in it that a key gave the keyboard, or a page's reveal, comes into view.
    let (before, after) = super::scroll::takes_asks(&handle, gpui::Axis::Vertical);
    div()
        .id(ElementId::NamedChild(
            std::sync::Arc::new(id.clone()),
            "frame".into(),
        ))
        .relative()
        .size_full()
        .min_h_0()
        .child(before)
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
                .children(rows),
        )
        .child(after)
        .vertical_scrollbar(&handle)
        .into_any_element()
}
