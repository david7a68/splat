//! Back and Forward for the whole window: the places the DM visited in it, a page and what was
//! open there. The window's root owns one `Places` (`SplatRoot::places`), kept for the session
//! of the app only.
//!
//! No way to move records a place itself. Once a frame, the root reads the place the window shows
//! (`Splat::place`) and `Places::observe` leaves the last one on the trail when it changed, so a
//! new way to move (a link, a search result, `Open in …`, Start fight) cannot skip the history.
//! Back and Forward go through `Places::step`, which opens a place as a click on the rail or a
//! link does: unsaved work stays, and a place whose item is gone is skipped.
use crate::history::{Step, Trail};
use crate::{Page, Splat};
use uuid::Uuid;

/// A place in the window: a page and what was open on it, by its identity (not a list row).
#[derive(Clone, Debug)]
pub(crate) struct Place {
    page: Page,
    item: Item,
}

/// What was open on the page.
#[derive(Clone, Debug)]
enum Item {
    /// The page itself: no item of its own, or none open.
    Page,
    /// A World note.
    World(Uuid),
    /// A session's note.
    Session(Uuid),
    /// A saved encounter in the editor.
    Encounter(Uuid),
    /// A Library entry, with the list as it was there.
    Library(crate::library::Place),
}

impl Place {
    /// Whether `other` is the same place: one page, one item.
    fn is(&self, other: &Self) -> bool {
        self.page == other.page
            && match (&self.item, &other.item) {
                (Item::Page, Item::Page) => true,
                (Item::World(a), Item::World(b))
                | (Item::Session(a), Item::Session(b))
                | (Item::Encounter(a), Item::Encounter(b)) => a == b,
                (Item::Library(a), Item::Library(b)) => a.is(b),
                _ => false,
            }
    }

    /// Whether this is an entry of the Library, for the reader's Back button.
    pub(crate) fn in_library(&self) -> bool {
        matches!(self.item, Item::Library(_))
    }
}

/// The window's history: the places Back and Forward go to, and the place shown now.
#[derive(Default)]
pub(crate) struct Places {
    trail: Trail<Place>,
    /// The place the window showed at the last look (`observe`), kept fresh while it stays.
    here: Option<Place>,
}

impl Places {
    /// Once a frame: `now` is the place the window shows. When it is another place than the
    /// last one, the last one goes on the trail, and nothing is ahead.
    pub(crate) fn observe(&mut self, now: Place) {
        match &mut self.here {
            Some(here) if here.is(&now) => *here = now,
            _ => {
                let left = self.here.replace(now);
                if left.is_some() {
                    self.trail.leave(left);
                }
            }
        }
    }

    /// Where a step would go.
    pub(crate) fn peek(&self, step: Step) -> Option<&Place> {
        self.trail.peek(step)
    }

    /// Back or Forward. Places whose item is gone drop out on the way. A place the app cannot
    /// open now, because unsaved work holds its page, stays on the trail, and the page says
    /// why. True when the window changed or said why.
    pub(crate) fn step(&mut self, step: Step, app: &mut Splat) -> bool {
        // A move and a step can come before one frame: the place shown now is recorded first.
        self.observe(app.place());
        loop {
            let Some(target) = self.trail.peek(step).cloned() else {
                return false;
            };
            if !app.has_place(&target) {
                // Gone: the place drops out, and the step goes on to the next one.
                let _ = self.trail.go(step, None::<Place>, |_| None::<()>);
                continue;
            }
            if !app.open_place(&target) {
                return true;
            }
            let now = app.place();
            if self.here.as_ref().is_some_and(|here| here.is(&now)) {
                // The page shows what it showed (a page with no note open keeps the open one):
                // the place is no step of its own, so it drops out too.
                let _ = self.trail.go(step, None::<Place>, |_| None::<()>);
                continue;
            }
            let here = self.here.replace(now);
            let _ = self.trail.go(step, here, |_| Some(()));
            return true;
        }
    }
}

impl Splat {
    /// The place the window shows now.
    pub(crate) fn place(&self) -> Place {
        let item = match self.page {
            Page::World => self.world_page.selected().map(Item::World),
            Page::Sessions => self.sessions.selected().map(Item::Session),
            Page::Encounters => self.encounters.open_encounter().map(Item::Encounter),
            Page::Library => self.library.place().map(Item::Library),
            _ => None,
        };
        Place {
            page: self.page,
            item: item.unwrap_or(Item::Page),
        }
    }

    /// Whether `place` is still there: its item is in the campaign, and a run is open for the
    /// Run page.
    fn has_place(&self, place: &Place) -> bool {
        match &place.item {
            Item::Page => place.page != Page::Run || self.encounters.has_run(),
            Item::World(id) => self
                .lookup
                .index()
                .is_none_or(|index| index.position(*id).is_some()),
            Item::Session(id) => self.sessions.has_session(*id),
            Item::Encounter(id) => self.encounters.has_encounter(*id),
            Item::Library(at) => self.library.has_place(at),
        }
    }

    /// Show `place`, as the rail shows a page and a link opens its item. False when unsaved
    /// work holds the page on another item: the page then shows, says why, and keeps the work.
    fn open_place(&mut self, place: &Place) -> bool {
        self.page = place.page;
        match &place.item {
            Item::Page => match place.page {
                Page::Encounters => match self.campaigns.active_campaign() {
                    Some(active) => self.encounters.return_to(None, &active),
                    None => true,
                },
                _ => true,
            },
            Item::World(id) => {
                if let Some(campaign) = self.campaigns.active_campaign() {
                    self.world_page.reveal(campaign.id, *id);
                }
                true
            }
            Item::Session(id) => {
                self.sessions.select(Some(*id));
                self.sessions.selected() == Some(*id)
            }
            Item::Encounter(id) => match self.campaigns.active_campaign() {
                Some(active) => self.encounters.return_to(Some(*id), &active),
                None => false,
            },
            Item::Library(at) => self.library.open_place(at),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(page: Page) -> Place {
        Place {
            page,
            item: Item::Page,
        }
    }

    #[test]
    fn a_step_returns_to_the_last_place_and_forward_comes_back() {
        let mut app = Splat::default();
        let mut places = Places::default();
        for page in [Page::Timeline, Page::Party, Page::Settings] {
            app.page = page;
            places.observe(app.place());
        }
        assert!(places.step(Step::Back, &mut app));
        assert_eq!(app.page, Page::Party);
        places.observe(app.place());
        assert!(places.step(Step::Back, &mut app));
        assert_eq!(app.page, Page::Timeline);
        assert!(!places.step(Step::Back, &mut app), "nothing is before it");
        assert!(places.step(Step::Forward, &mut app));
        assert!(places.step(Step::Forward, &mut app));
        assert_eq!(app.page, Page::Settings);
        assert!(!places.step(Step::Forward, &mut app));
    }

    #[test]
    fn a_frame_that_shows_the_same_place_records_nothing() {
        let mut app = Splat::default();
        let mut places = Places::default();
        app.page = Page::Timeline;
        places.observe(app.place());
        places.observe(app.place());
        assert!(places.peek(Step::Back).is_none());
        app.page = Page::Party;
        places.observe(app.place());
        assert!(
            places
                .peek(Step::Back)
                .is_some_and(|p| p.is(&at(Page::Timeline)))
        );
    }

    #[test]
    fn a_place_that_is_gone_is_skipped() {
        // The Run page with no run open is gone: Back goes past it to the page before.
        let mut app = Splat::default();
        let mut places = Places::default();
        for page in [Page::Timeline, Page::Run, Page::Party] {
            app.page = page;
            places.observe(app.place());
        }
        assert!(!app.encounters.has_run());
        assert!(places.step(Step::Back, &mut app));
        assert_eq!(app.page, Page::Timeline);
        assert!(
            places
                .peek(Step::Forward)
                .is_some_and(|p| p.is(&at(Page::Party))),
            "the gone place left the trail"
        );
    }
}
