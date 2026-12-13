//! Back and Forward for the whole window: the places the DM visited in it, a page and what was
//! open there. The window's root owns one `Places` (`SplatRoot::places`), kept for the session
//! of the app only.
//!
//! No way to move records a place itself. After each draw the root reads the place the window
//! showed (`Splat::place`), and `Places::observe` leaves the last one on the trail when it
//! changed, so a new way to move (a link, a search result, `Open in …`, Start fight) cannot skip
//! the history. Only a settled page is a place: a page that is loading gives none.
//!
//! A step goes to `Places::destination`: the nearest place still there, of this campaign, that
//! is not the place shown. The Library's Back button asks the same function. A step to what its
//! page already has open only shows the page; anything else opens as the rail and a link do, and
//! unsaved work stays.
use crate::history::{Step, Trail};
use crate::{Page, Splat};
use uuid::Uuid;

/// How many places the trail keeps; the oldest leave first.
const KEPT: usize = 200;

/// A place in the window: a campaign, a page and what was open on it, by its identity (not a
/// list row).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Place {
    campaign: Option<Uuid>,
    page: Page,
    item: Item,
}

/// What was open on the page.
#[derive(Clone, Debug, PartialEq)]
enum Item {
    /// The page itself: no item of its own, or none open.
    Page,
    /// A World note or a list of checks, with its search and filters.
    World(Box<crate::world::page::Place>),
    /// A session's note.
    Session(Uuid),
    /// A saved encounter in the editor.
    Encounter(Uuid),
    /// The open fight.
    Run(Uuid),
    /// A Library entry, with the list as it was shown with it.
    Library(crate::library::Place),
}

impl Item {
    /// Whether `self` and `other` are one thing on `page`. Opening the first note of a page
    /// that had none open is no visit of its own; on Encounters the list is a place apart from
    /// an encounter.
    fn same(&self, other: &Self, page: Page) -> bool {
        match (self, other) {
            (Self::Page, Self::Page) => true,
            (Self::Page, _) | (_, Self::Page) => page != Page::Encounters,
            (Self::World(a), Self::World(b)) => a.is(b),
            (Self::Session(a), Self::Session(b))
            | (Self::Encounter(a), Self::Encounter(b))
            | (Self::Run(a), Self::Run(b)) => a == b,
            (Self::Library(a), Self::Library(b)) => a.is(b),
            _ => false,
        }
    }
}

impl Item {
    /// Whether a page that has `self` open holds `target` already, so a step to it opens
    /// nothing. A page with nothing open holds no item; a page with an item open holds the page
    /// itself, except on Encounters, where the list is a place apart.
    fn holds(&self, target: &Self, page: Page) -> bool {
        match (self, target) {
            (_, Self::Page) => page != Page::Encounters || *self == Self::Page,
            (Self::Page, _) => false,
            _ => self.same(target, page),
        }
    }
}

impl Place {
    /// Whether `other` is the same place: one campaign, one page, one item.
    fn is(&self, other: &Self) -> bool {
        self.campaign == other.campaign
            && self.page == other.page
            && self.item.same(&other.item, self.page)
    }

    /// Whether a window that shows `self` shows `other` too, so a step to it opens nothing.
    fn holds(&self, other: &Self) -> bool {
        self.campaign == other.campaign
            && self.page == other.page
            && self.item.holds(&other.item, self.page)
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
    /// The place the window showed at the last look (`observe`).
    here: Option<Place>,
}

impl Places {
    /// After a draw: what the window shows. When it is another place than the last one, the
    /// last one goes on the trail, and nothing is ahead. A frame that shows what the last one
    /// showed copies nothing.
    pub(crate) fn observe(&mut self, app: &Splat) {
        if self.here.as_ref().is_some_and(|here| app.shows(here)) {
            return;
        }
        let Some(now) = app.place() else {
            return;
        };
        match &mut self.here {
            Some(here) if here.is(&now) => *here = now,
            _ => {
                if let Some(left) = self.here.replace(now) {
                    self.trail.leave(Some(left));
                    self.trail.keep_last(KEPT);
                }
            }
        }
    }

    /// Where a step goes now: the nearest place that is still there and is not the place
    /// shown. The step and the Library's Back button both ask this, so they agree.
    pub(crate) fn destination(&self, step: Step, app: &Splat) -> Option<&Place> {
        let live = Live::new(app);
        self.trail
            .ahead(step)
            .find(|place| live.has(place) && !self.is_here(place))
    }

    /// Consecutive World visits, nearest first. Count before skipping missing notes
    /// so a sync cannot give another visit the same position in an open menu.
    pub(crate) fn world_visits<'a>(
        &'a self,
        step: Step,
        app: &Splat,
    ) -> impl Iterator<Item = (usize, &'a crate::world::page::Place)> {
        let live = Live::new(app);
        let mut previous = self.here.as_ref();
        self.trail
            .ahead(step)
            .take_while(move |p| p.page == Page::World && p.campaign == app.campaigns.active_id())
            .enumerate()
            .filter_map(move |(offset, p)| {
                let Item::World(visit) = &p.item else {
                    return None;
                };
                if !live.has(p) || previous.is_some_and(|last| last.holds(p)) {
                    return None;
                }
                previous = Some(p);
                Some((offset, visit.as_ref()))
            })
    }

    /// A click takes the nearest visit. A menu choice must still be at its original
    /// position. Move past the intervening entries without opening their notes.
    pub(crate) fn go_in_world(
        &mut self,
        step: Step,
        choice: Option<&(usize, crate::world::page::Place)>,
        app: &mut Splat,
    ) {
        let Some(campaign) = app.campaigns.active_id() else {
            return;
        };
        if app.page != Page::World || !app.settled() {
            return;
        }
        let Some((offset, visit)) = self
            .world_visits(step, app)
            .find(|(i, visit)| choice.is_none_or(|(at, expected)| i == at && *visit == expected))
        else {
            return;
        };
        app.world_page.open_place(campaign, visit);
        for _ in 0..=offset {
            self.here = self
                .trail
                .go(step, self.here.take(), |_| Some(()))
                .map(|(place, ())| place);
        }
    }

    /// Whether the window shows `place` now, so a step passes it: what is shown holds it.
    fn is_here(&self, place: &Place) -> bool {
        self.here.as_ref().is_some_and(|here| here.holds(place))
    }

    /// Back or Forward to `destination`. The places that are gone leave the trail in one pass,
    /// and the ones the step passes that are the place shown leave too. A page that holds
    /// unsaved work on another item refuses: it shows and says why, and the trail stays. True
    /// when the window changed or said why.
    pub(crate) fn step(&mut self, step: Step, app: &mut Splat) -> bool {
        {
            let live = Live::new(app);
            self.trail.retain(|place| live.has(place));
        }
        let target = loop {
            let Some(target) = self.trail.peek(step) else {
                return false;
            };
            if !self.is_here(target) {
                break target.clone();
            }
            let _ = self.trail.go(step, None::<Place>, |_| None::<()>);
        };
        if !app.open_place(&target) {
            return true;
        }
        let left = self.here.replace(target);
        let _ = self.trail.go(step, left, |_| Some(()));
        true
    }
}

/// What a step can reach: the places that are still there, read once for a step.
struct Live<'a> {
    app: &'a Splat,
    campaign: Option<Uuid>,
    /// The sessions' ids, made once for the step that asks about a session.
    sessions: std::cell::OnceCell<std::collections::HashSet<Uuid>>,
}

impl<'a> Live<'a> {
    fn new(app: &'a Splat) -> Self {
        Self {
            app,
            campaign: app.campaigns.active_id(),
            sessions: Default::default(),
        }
    }

    /// Whether `place` is still there: of this campaign, its item in the campaign, and for the
    /// Run page its fight open. Each is a lookup in an index the page keeps.
    fn has(&self, place: &Place) -> bool {
        let app = self.app;
        place.campaign == self.campaign
            && match &place.item {
                Item::Page => place.page != Page::Run || app.encounters.has_run(),
                Item::World(at) => at.note.is_none_or(|id| {
                    app.lookup
                        .index()
                        .is_none_or(|index| index.position(id).is_some())
                }),
                Item::Session(id) => self
                    .sessions
                    .get_or_init(|| app.sessions.gv_notes().iter().map(|note| note.id).collect())
                    .contains(id),
                Item::Encounter(id) => app.encounters.has_encounter(*id),
                Item::Run(id) => app.encounters.run().is_some_and(|run| run.id() == *id),
                Item::Library(at) => app.library.has_place(at),
            }
    }
}

impl Splat {
    /// What `page` has open now.
    fn item_on(&self, page: Page) -> Item {
        let item = match page {
            Page::World => self.world_page.place().map(Box::new).map(Item::World),
            Page::Sessions => self.sessions.selected().map(Item::Session),
            Page::Encounters => self.encounters.open_encounter().map(Item::Encounter),
            Page::Run => self.encounters.run().map(|run| Item::Run(run.id())),
            Page::Library => self.library.place().map(Item::Library),
            _ => None,
        };
        item.unwrap_or(Item::Page)
    }

    /// Whether the page shown is settled: what it reads has been read. A page in between (a
    /// load, a reload) is no place.
    fn settled(&self) -> bool {
        match self.page {
            Page::World => self.lookup.index().is_some(),
            Page::Encounters => self.encounters.is_read(),
            Page::Library => self.library.settled(),
            _ => true,
        }
    }

    /// The place the window shows now, when its page is settled.
    pub(crate) fn place(&self) -> Option<Place> {
        self.settled().then(|| Place {
            campaign: self.campaigns.active_id(),
            page: self.page,
            item: self.item_on(self.page),
        })
    }

    /// Whether the window shows `place` now, item and list alike, compared without a copy.
    fn shows(&self, place: &Place) -> bool {
        place.page == self.page
            && place.campaign == self.campaigns.active_id()
            && self.settled()
            && match &place.item {
                Item::World(at) => self.world_page.shows(at),
                Item::Library(at) => self.library.shows(at),
                Item::Page if self.page == Page::Library => self.library.selected().is_none(),
                item => self.page != Page::Library && *item == self.item_on(self.page),
            }
    }

    /// Show `place`. When its page has its item open already, the page only shows: nothing
    /// on it is opened again or cleared. Else the item opens as a click on the rail and a link
    /// do. False when unsaved work holds the page on another item: the page then shows, says
    /// why, and keeps the work.
    fn open_place(&mut self, place: &Place) -> bool {
        self.page = place.page;
        if self.item_on(place.page).holds(&place.item, place.page) {
            return true;
        }
        match &place.item {
            Item::Page | Item::Run(_) => match place.page {
                Page::Encounters => match self.campaigns.active_campaign() {
                    Some(active) => self.encounters.return_to(None, &active),
                    None => true,
                },
                _ => true,
            },
            Item::World(at) => {
                if let Some(campaign) = self.campaigns.active_campaign() {
                    self.world_page.open_place(campaign.id, at);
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
            campaign: None,
            page,
            item: Item::Page,
        }
    }

    fn visit(app: &mut Splat, places: &mut Places, pages: &[Page]) {
        for page in pages {
            app.page = *page;
            places.observe(app);
        }
    }

    #[test]
    fn a_step_returns_to_the_last_place_and_forward_comes_back() {
        let mut app = Splat::default();
        let mut places = Places::default();
        visit(
            &mut app,
            &mut places,
            &[Page::Timeline, Page::Party, Page::Settings],
        );
        assert!(places.step(Step::Back, &mut app));
        assert_eq!(app.page, Page::Party);
        places.observe(&app);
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
        visit(&mut app, &mut places, &[Page::Timeline, Page::Timeline]);
        assert!(places.trail.peek(Step::Back).is_none());
        visit(&mut app, &mut places, &[Page::Party]);
        assert!(
            places
                .trail
                .peek(Step::Back)
                .is_some_and(|p| p.is(&at(Page::Timeline)))
        );
    }

    #[test]
    fn a_place_that_is_gone_is_skipped() {
        // The Run page with no run open is gone: Back goes past it to the page before.
        let mut app = Splat::default();
        let mut places = Places::default();
        visit(
            &mut app,
            &mut places,
            &[Page::Timeline, Page::Run, Page::Party],
        );
        assert!(!app.encounters.has_run());
        assert!(places.step(Step::Back, &mut app));
        assert_eq!(app.page, Page::Timeline);
        assert!(
            places
                .trail
                .peek(Step::Forward)
                .is_some_and(|p| p.is(&at(Page::Party))),
            "the gone place left the trail"
        );
    }

    #[test]
    fn a_place_of_another_campaign_is_skipped_and_the_trail_is_bounded() {
        let mut app = Splat::default();
        let mut places = Places::default();
        // Timeline, seen in another campaign, then Party in this one: Back has nowhere to go.
        let mut other = at(Page::Timeline);
        other.campaign = Some(Uuid::from_u128(7));
        places.trail.leave(Some(other));
        visit(&mut app, &mut places, &[Page::Party]);
        assert!(places.destination(Step::Back, &app).is_none());
        assert!(!places.step(Step::Back, &mut app));
        assert_eq!(app.page, Page::Party);
        // Many visits keep at most `KEPT` places.
        for _ in 0..150 {
            visit(&mut app, &mut places, &[Page::Timeline, Page::Party]);
        }
        assert_eq!(places.trail.ahead(Step::Back).count(), KEPT);
    }
}
