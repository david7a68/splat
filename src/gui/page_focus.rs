//! Where the keyboard is when no control has it: the root's handle, or a page's own, which a
//! page takes from the root so its keys reach it. One value, made only by the root
//! (`SplatRoot::new`), holds every such handle: the Notes panel asks it whether typed words
//! belong to no control (`sessions::note`), so a page cannot keep a fallback handle that the
//! panel does not know. A new page does not compile until `PageFocus::of` says whether it has
//! one.
use crate::Page;
use gpui::{App, FocusHandle};

/// Each page's own keyboard, and the root's.
pub struct PageFocus {
    root: FocusHandle,
    run: FocusHandle,
    encounters: FocusHandle,
    timeline: FocusHandle,
    library: FocusHandle,
    campaign: FocusHandle,
}

impl PageFocus {
    /// Made once, by the root, with the root's own handle.
    pub(super) fn new(root: FocusHandle, cx: &mut App) -> Self {
        Self {
            root,
            run: cx.focus_handle(),
            encounters: cx.focus_handle(),
            timeline: cx.focus_handle(),
            library: cx.focus_handle(),
            campaign: cx.focus_handle(),
        }
    }

    /// The handle `page` takes while no control holds the keyboard, or `None` for a page whose
    /// keys the root takes wherever the keyboard is (the DM screen) or that has no keys of its
    /// own.
    pub fn of(&self, page: Page) -> Option<&FocusHandle> {
        match page {
            Page::Run => Some(&self.run),
            Page::Encounters => Some(&self.encounters),
            Page::Timeline => Some(&self.timeline),
            Page::Library => Some(&self.library),
            Page::Campaign => Some(&self.campaign),
            Page::Screen | Page::Sessions | Page::World | Page::Party | Page::Settings => None,
        }
    }

    /// Whether `focused` is the root's or a page's own handle: no control has the keyboard.
    pub fn holds_no_control(&self, focused: &FocusHandle) -> bool {
        // Every field, by name: a new one is named here or this does not compile.
        let Self {
            root,
            run,
            encounters,
            timeline,
            library,
            campaign,
        } = self;
        [root, run, encounters, timeline, library, campaign].contains(&focused)
    }
}
