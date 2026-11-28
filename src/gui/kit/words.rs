//! Tests only: the words the kit's text parts lay out, and where, so the harness can read a page
//! (`harness::Shell::words`), as egui's tests read the painted text shapes. A part that draws
//! words itself marks them with [`record`]; in a normal build it does nothing.
//!
//! These are laid-out words, recorded as each part is placed: a scroll pane's clip, a truncated
//! line and a layer over them (a dialog, the full-size viewer) are not taken into account. A
//! check about what the DM can see keeps only words inside the window and its pane, with no
//! layer open, and finds a part's own words inside that part's bounds, not anywhere on the page.
use gpui::{ParentElement, SharedString};

/// Mark `element`'s words for the harness (see the module's doc).
#[allow(unused_variables)]
pub fn record<E: ParentElement>(element: E, words: impl Into<SharedString>) -> E {
    #[cfg(test)]
    {
        use gpui::IntoElement;
        let mut element = element;
        element.extend(std::iter::once(
            drawn::probe(words.into()).into_any_element(),
        ));
        element
    }
    #[cfg(not(test))]
    element
}

#[cfg(test)]
pub(crate) mod drawn {
    use gpui::{Bounds, IntoElement, Pixels, SharedString, Styled, canvas};
    use std::cell::RefCell;

    thread_local! {
        /// The words of the last frame, in layout order, with their bounds. One thread per test.
        static WORDS: RefCell<Vec<(SharedString, Bounds<Pixels>)>> = const { RefCell::new(Vec::new()) };
    }

    /// An invisible child as large as its parent, which records the parent's words and bounds.
    pub(super) fn probe(words: SharedString) -> impl IntoElement {
        canvas(
            move |bounds, _, _| {
                WORDS.with(|all| all.borrow_mut().push((words.clone(), bounds)));
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// Forget the last frame's words (with the targets, as each frame starts).
    pub(crate) fn clear() {
        WORDS.with(|all| all.borrow_mut().clear());
    }

    /// The last frame's words, in layout order, with their bounds.
    pub(crate) fn all() -> Vec<(SharedString, Bounds<Pixels>)> {
        WORDS.with(|all| all.borrow().clone())
    }
}
