//! Back and Forward for the whole window: the places the DM visited in it, a page and what was
//! open there. The window's root owns one `Places` (`SplatRoot::places`), kept for the session
//! of the app only.
//!
//! No way to move records a place itself. After each draw the root reads the place the window
//! showed (`Splat::place`), and `Places::observe` leaves the last one on the trail when it
//! changed, so a new way to move (a link, a search result, `Open in …`, Start fight) cannot skip
//! the history. Only a settled page is a place: a page that is loading gives none.
//!
//! The arrows and their menus use `Places::visits`. It skips missing items,
//! other campaigns and consecutive visits to the same place. A jump opens only the chosen
//! visit. Each page keeps its own rules for unsaved work.
use crate::design::memo::{Memo, Revision};
use crate::history::{Step, Trail};
use crate::{EncounterSection, Page, PageTab, Splat};
use uuid::Uuid;

/// How many places the trail keeps; the oldest leave first.
pub(crate) const KEPT: usize = 200;

/// Arrow hints and destination checks share the roster's names until either roster changes.
pub(crate) type SheetNames = Memo<(Revision, Revision), std::collections::HashMap<String, String>>;

/// A place in the window: a campaign, a page and what was open on it, by its identity (not a
/// list row).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Place {
    campaign: Option<Uuid>,
    item: Item,
    card: Option<Box<CardVisit>>,
}

/// The placement a link led to, within the World or Session visit.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CardVisit {
    pub opened: Revision,
    pub board: String,
    pub target: CanvasTarget,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum CanvasTarget {
    Card(String),
    View(gpui::Point<gpui::Pixels>),
}

/// What was open on the page.
#[derive(Clone, Debug, PartialEq)]
enum Item {
    /// The page itself: no item of its own, or none open.
    Page(Page),
    /// A World note or a list of checks, with its search and filters.
    World(Box<crate::world::page::Place>),
    /// A session's note.
    Session(Uuid),
    /// The open event, independent of the list cursor.
    Event(String),
    /// A character the DM opened, never the roster's default preview.
    Sheet(String),
    Inventory,
    Tab(PageTab),
    Ledger(EncounterSection),
    Group(Uuid),
    /// A saved encounter in the editor.
    Encounter(Uuid),
    /// The open fight.
    Run(Uuid),
    /// A Library entry, with the list as it was shown with it.
    Library(Box<crate::library::Place>),
}

impl Item {
    /// A visit cannot open a different page from the one that owns its object.
    fn page(&self) -> Page {
        match self {
            Self::Page(page) => *page,
            Self::Tab(tab) => tab.page(),
            Self::World(_) => Page::World,
            Self::Session(_) => Page::Sessions,
            Self::Event(_) => Page::Timeline,
            Self::Sheet(_) | Self::Inventory => Page::Party,
            Self::Ledger(_) | Self::Group(_) | Self::Encounter(_) => Page::Encounters,
            Self::Run(_) => Page::Run,
            Self::Library(_) => Page::Library,
        }
    }

    /// Opening the first item replaces the empty visit, except for the
    /// inventory and the encounter list, which are destinations of their own.
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Inventory, Self::Page(_)) | (Self::Page(_), Self::Inventory) => false,
            (Self::Page(a), Self::Page(b)) => a == b,
            (Self::Page(page), item) | (item, Self::Page(page)) => {
                *page != Page::Encounters && *page == item.page()
            }
            (Self::World(a), Self::World(b)) => a.is(b),
            (Self::Library(a), Self::Library(b)) => a.file == b.file,
            _ => self == other,
        }
    }

    /// An item can already show its page. An empty page never shows an item.
    fn holds(&self, target: &Self) -> bool {
        (!matches!(self, Self::Page(_)) || matches!(target, Self::Page(_))) && self.same(target)
    }
}

impl Place {
    fn is(&self, other: &Self) -> bool {
        self.campaign == other.campaign && self.item.same(&other.item)
    }

    fn holds(&self, other: &Self) -> bool {
        self.campaign == other.campaign && self.item.holds(&other.item) && self.card == other.card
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
    /// A link leaves its actual source on Back. Ordinary selection updates
    /// the current card in place, without adding a history entry.
    pub(crate) fn visit_card(&mut self, from: Option<CardVisit>, to: CardVisit) {
        if let Some(here) = &mut self.here {
            if let Some(from) = from {
                let mut left = here.clone();
                left.card = Some(Box::new(from));
                self.trail.leave(Some(left));
                self.trail.keep_last(KEPT);
            }
            here.card = Some(Box::new(to));
        }
    }

    /// Update descriptions in place. Removing a placement never creates a new stop.
    pub(crate) fn refresh_cards(
        &mut self,
        campaign: Uuid,
        mut update: impl FnMut(&mut CardVisit) -> bool,
    ) {
        self.trail.retain_mut(|place| {
            place.campaign != Some(campaign) || place.card.as_deref_mut().is_none_or(&mut update)
        });
    }

    pub(crate) fn follow_selection(&mut self, current: Option<CardVisit>) {
        if let Some(here) = &mut self.here
            && here.card.is_some()
        {
            here.card = current.map(Box::new);
        }
    }

    pub(crate) fn card(&self) -> Option<&CardVisit> {
        self.here.as_ref()?.card.as_deref()
    }

    pub(crate) fn on_sheet(&self) -> bool {
        self.here
            .as_ref()
            .is_some_and(|here| matches!(here.item, Item::Sheet(_)))
    }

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
            // A search may preview several first matches before the DM chooses one.
            // Replace those previews in place, leaving the last deliberate visit on Back.
            Some(here)
                if here.is(&now)
                    || (here.campaign == now.campaign
                        && now.item.page() == Page::Library
                        && matches!(&here.item, Item::Library(place) if place.preview)) =>
            {
                *here = now;
            }
            _ => {
                if let Some(left) = self.here.replace(now) {
                    self.trail.leave(Some(left));
                    self.trail.keep_last(KEPT);
                }
            }
        }
    }

    /// Where a step goes now: the nearest place that is still there and is not the place
    /// shown. The window's Back and Forward buttons use the same rule.
    pub(crate) fn destination(&self, step: Step, app: &mut Splat) -> Option<&Place> {
        self.visits(step, app).next().map(|(_, place)| place)
    }

    /// Count before filtering. A file disappearing while the menu is open must not
    /// give another visit its position. Repeated visits separated by a stop stay distinct.
    pub(crate) fn visits<'a>(
        &'a self,
        step: Step,
        app: &mut Splat,
    ) -> impl Iterator<Item = (usize, &'a Place)> {
        let mut previous = self.here.as_ref();
        self.trail
            .ahead(step)
            .enumerate()
            .filter(move |(_, place)| {
                if !place.exists(app) || previous.is_some_and(|last| last.holds(place)) {
                    return false;
                }
                previous = Some(place);
                true
            })
    }

    /// Follow a single step or a menu choice. Only open the destination, leaving
    /// the skipped visits available in the other direction.
    pub(crate) fn go(
        &mut self,
        step: Step,
        choice: Option<&(usize, Place)>,
        app: &mut Splat,
    ) -> bool {
        let Some((mut offset, target)) = self
            .visits(step, app)
            .find(|(i, place)| choice.is_none_or(|(at, expected)| i == at && *place == expected))
        else {
            return false;
        };
        let page = app.page;
        if !app.open_place(target) {
            // A draft can hold its page on a different item. If we crossed pages,
            // stop at the draft we actually revealed, preserving the way back.
            if page == app.page {
                return true;
            }
            let Some(actual) = self
                .trail
                .ahead(step)
                .take(offset)
                .position(|place| app.shows(place))
            else {
                return true;
            };
            offset = actual;
        }
        for _ in 0..=offset {
            self.here = self
                .trail
                .go(step, self.here.take(), |_| Some(()))
                .map(|(place, ())| place);
        }
        self.trail.retain(|place| place.exists(app));
        true
    }
}

impl Place {
    /// Look up each item in its page's index, including on a frame with no change.
    fn exists(&self, app: &mut Splat) -> bool {
        self.campaign == app.campaigns.active_id()
            && match &self.item {
                Item::Page(page) => *page != Page::Run || app.encounters.has_run(),
                Item::Tab(_) | Item::Ledger(_) => true,
                Item::Inventory => {
                    app.settings.login().is_some()
                        && app
                            .campaigns
                            .active_campaign()
                            .is_some_and(|active| active.dndbeyond_campaign_id.is_some())
                }
                Item::Group(id) => {
                    !app.encounters.is_read() || app.encounters.group_name(*id).is_some()
                }
                Item::World(_) if self.card.is_some() => true,
                Item::World(at) => at.note.is_none_or(|id| {
                    app.lookup
                        .index()
                        .is_none_or(|index| index.position(id).is_some())
                }),
                Item::Session(id) => app.sessions.gv_note_of(*id).is_some(),
                Item::Event(id) => app.timeline.position(id).is_some(),
                Item::Sheet(id) => app.sheet_title(id).is_some(),
                Item::Encounter(id) => app.encounters.has_encounter(*id),
                Item::Run(id) => app.encounters.run().is_some_and(|run| run.id() == *id),
                Item::Library(at) => app.library.has_place(at),
            }
    }

    /// Arrow hints and the open menu use the same current name, by index.
    pub(crate) fn label(&self, app: &mut Splat) -> (String, Option<&'static str>) {
        let page = self.item.page().name();
        if let Some(card) = &self.card {
            return (format!("{} · {}", card.title, card.board), Some(page));
        }
        let title = match &self.item {
            Item::Page(_) => None,
            Item::Inventory => Some("Party inventory".to_owned()),
            Item::Group(id) => app.encounters.group_name(*id).map(str::to_owned),
            Item::Tab(tab) => Some(tab.label().to_owned()),
            Item::Ledger(tab) => Some(tab.label().to_owned()),
            Item::World(at) => app.lookup.index().and_then(|index| at.title(&index)),
            Item::Session(id) => app
                .sessions
                .gv_note_of(*id)
                .map(|note| format!("{} · {}", note.number, note.title)),
            Item::Event(id) => app
                .timeline
                .position(id)
                .map(|at| app.timeline.events()[at].label(app.timeline.shape().days()[at])),
            Item::Sheet(id) => app.sheet_title(id).map(str::to_owned),
            Item::Encounter(id) => app.encounters.encounter_name(*id).map(str::to_owned),
            Item::Run(_) => app.encounters.run().map(|run| run.name.clone()),
            Item::Library(at) => app.library.place_name(at).map(str::to_owned),
        };
        match title {
            Some(title) if !title.is_empty() && title != page => (title, Some(page)),
            _ => (page.to_owned(), None),
        }
    }

    /// The detail under matching titles in the history menu.
    pub(crate) fn source(&self, app: &Splat) -> Option<String> {
        match &self.item {
            Item::World(at) => at.passage_detail(app.lookup.index()?.as_ref()),
            Item::Encounter(id) => app.encounters.encounter_source(*id).map(str::to_owned),
            Item::Event(id) => app
                .timeline
                .position(id)
                .map(|at| format!("Event {}", at + 1)),
            Item::Library(at) => app.library.place_source(at),
            _ => None,
        }
    }
}

impl Splat {
    fn sheet_title(&mut self, id: &str) -> Option<&str> {
        let party = &self.party;
        let revisions = (party.reader.revision.revision(), party.by_hand.revision());
        self.sheet_names
            .get_or(revisions, || {
                party
                    .reader
                    .members
                    .iter()
                    .map(|member| (member.id.clone(), member.name.clone()))
                    .chain(
                        party
                            .by_hand
                            .members()
                            .iter()
                            .map(|member| (member.id.to_string(), member.facts.name.clone())),
                    )
                    .collect()
            })
            .get(id)
            .map(String::as_str)
    }

    fn opened_sheet(&self) -> Option<&str> {
        let id = self.party.opened.get(&self.campaigns.active_id()?)?;
        let shown = if let Some(form) = self.party.by_hand.form.as_ref() {
            form.of
                .as_ref()
                .is_some_and(|(current, ..)| id.parse::<Uuid>().ok() == Some(*current))
        } else {
            self.party.selected_sheet() == Some(id.as_str())
        };
        shown.then_some(id)
    }

    /// A wide window can show both panes. The last selection owns the history entry.
    pub(crate) fn inventory_selected(&self) -> bool {
        self.party.reader.inventory.open()
            && !self.party_sheet_open
            && self.party.by_hand.form.is_none()
    }

    /// The roster and history both return to the current inventory or catalogue.
    pub(crate) fn open_party_inventory(&mut self) -> bool {
        self.party.by_hand.leave();
        if self.party.by_hand.form.is_some() {
            return false;
        }
        self.party_sheet_open = false;
        self.party
            .reader
            .inventory
            .visit(splat_party::inventory::Visit::Resume);
        true
    }

    fn current_item(&self) -> Item {
        let Some(page) = self.content_page() else {
            return Item::Page(self.page);
        };
        let item = match page {
            Page::World => self.world_page.place().map(Box::new).map(Item::World),
            Page::Sessions => self.sessions.selected().map(Item::Session),
            Page::Timeline => self.timeline_page.selected.clone().map(Item::Event),
            Page::Settings => Some(Item::Tab(PageTab::Settings(self.settings_tab))),
            Page::Campaign => Some(Item::Tab(PageTab::Campaign(self.campaign_tab()))),
            Page::Party if self.inventory_selected() => Some(Item::Inventory),
            Page::Party => self.opened_sheet().map(|id| Item::Sheet(id.to_owned())),
            Page::Encounters => Some(
                self.encounters
                    .open_encounter()
                    .map(Item::Encounter)
                    .or_else(|| self.encounters.open_group_id().map(Item::Group))
                    .unwrap_or(Item::Ledger(
                        self.encounter_search_origin
                            .unwrap_or(self.encounter_section),
                    )),
            ),
            Page::Run => self.encounters.run().map(|run| Item::Run(run.id())),
            Page::Library => self.library.place().map(Box::new).map(Item::Library),
            Page::Screen => None,
        };
        item.unwrap_or(Item::Page(self.page))
    }

    /// Whether the page shown is settled: what it reads has been read. A page in between (a
    /// load, a reload) is no place.
    fn settled(&self) -> bool {
        match self.content_page() {
            Some(Page::World) => self.lookup.index().is_some(),
            Some(Page::Encounters) => self.encounters.is_read(),
            Some(Page::Library) => self.library.settled(),
            _ => true,
        }
    }

    /// The place the window shows now, when its page is settled.
    pub(crate) fn place(&self) -> Option<Place> {
        self.settled().then(|| Place {
            campaign: self.campaigns.active_id(),
            item: self.current_item(),
            card: None,
        })
    }

    /// Whether the window shows `place` now, item and list alike, compared without a copy.
    fn shows(&self, place: &Place) -> bool {
        place.item.page() == self.page
            && place.campaign == self.campaigns.active_id()
            && self.settled()
            && match &place.item {
                Item::World(at) => self.world_page.shows(at),
                Item::Library(at) => self.library.shows(at),
                Item::Event(id) => self.timeline_page.selected.as_ref() == Some(id),
                Item::Sheet(id) => {
                    !self.inventory_selected() && self.opened_sheet() == Some(id.as_str())
                }
                Item::Page(Page::Library) => self.library.selected().is_none(),
                item => self.page != Page::Library && *item == self.current_item(),
            }
    }

    /// Show the saved view, even on a return to the same note with a different search.
    /// If a draft holds the page on another item, show that page and keep the draft.
    fn open_place(&mut self, place: &Place) -> bool {
        self.page = place.item.page();
        let already_open = match &place.item {
            Item::World(at) => self.world_page.shows(at),
            Item::Library(at) if !self.library.dirty() => self.library.shows(at),
            _ => self.current_item().holds(&place.item),
        };
        if already_open {
            return true;
        }
        match &place.item {
            Item::Page(_) | Item::Run(_) => match self.page {
                Page::Party if self.party.reader.inventory.open() => {
                    self.party
                        .reader
                        .inventory
                        .visit(splat_party::inventory::Visit::Close);
                    true
                }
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
            Item::Event(id) => {
                self.timeline_page.reveal(id, &self.timeline);
                self.timeline_page.focus_title = false;
                true
            }
            Item::Tab(tab) => self.open_tab(*tab),
            Item::Group(id) => self
                .campaigns
                .active_campaign()
                .is_some_and(|active| self.encounters.return_to_group(*id, &active)),
            Item::Ledger(section) => {
                if let Some(active) = self.campaigns.active_campaign()
                    && !self.encounters.return_to(None, &active)
                {
                    return false;
                }
                self.encounter_search_origin = None;
                self.encounter_section = *section;
                true
            }
            Item::Inventory => self.open_party_inventory(),
            Item::Sheet(id) => {
                self.party.choose(id.clone());
                if self.opened_sheet() != Some(id.as_str()) {
                    return false;
                }
                self.party_sheet_open = self.party.by_hand.form.is_none();
                true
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
    use crate::SettingsTab;

    fn at(page: Page) -> Place {
        Place {
            campaign: None,
            item: Item::Page(page),
            card: None,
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
        assert!(places.go(Step::Back, None, &mut app));
        assert_eq!(app.page, Page::Party);
        places.observe(&app);
        assert!(places.go(Step::Back, None, &mut app));
        assert_eq!(app.page, Page::Timeline);
        assert!(
            !places.go(Step::Back, None, &mut app),
            "nothing is before it"
        );
        assert!(places.go(Step::Forward, None, &mut app));
        assert!(places.go(Step::Forward, None, &mut app));
        assert_eq!(app.page, Page::Settings);
        assert!(!places.go(Step::Forward, None, &mut app));
        app.settings_tab = SettingsTab::Recording;
        places.observe(&app);
        assert!(places.go(Step::Back, None, &mut app));
        assert_eq!(app.page, Page::Settings);
        assert_eq!(app.settings_tab, SettingsTab::Account);
        assert!(places.go(Step::Forward, None, &mut app));
        assert_eq!(app.settings_tab, SettingsTab::Recording);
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
        assert!(places.go(Step::Back, None, &mut app));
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
        assert!(places.destination(Step::Back, &mut app).is_none());
        assert!(!places.go(Step::Back, None, &mut app));
        assert_eq!(app.page, Page::Party);
        // Many visits keep at most `KEPT` places.
        for _ in 0..150 {
            visit(&mut app, &mut places, &[Page::Timeline, Page::Party]);
        }
        assert_eq!(places.trail.ahead(Step::Back).count(), KEPT);
    }
}
