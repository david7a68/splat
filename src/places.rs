//! Back and Forward for the whole window. After each draw the root reads the place that the window
//! shows, and `Places::observe` leaves the last one on the trail when it changed, so no way to move
//! can skip the history. A page that is loading is no place.
use crate::design::memo::Revision;
use crate::history::{Step, Trail};
use crate::{EncounterSection, Page, PageTab, Splat};
use uuid::Uuid;

/// How many places the trail keeps.
pub(crate) const KEPT: usize = 200;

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
    Page(Page),
    /// A World note or a list of checks, with its search and filters.
    World(Box<crate::world::page::Place>),
    Session(Uuid),
    /// The open event, independent of the list cursor.
    Event(String),
    /// A character the DM opened, never the roster's default preview.
    Sheet(String),
    Inventory,
    Tab(PageTab),
    Ledger(EncounterSection),
    Group(Uuid),
    Encounter(Uuid),
    Run(Uuid),
    /// A Library entry, with the list as it was shown with it.
    Library(Box<crate::library::Place>),
}

impl Item {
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
            (Self::Library(a), Self::Library(b)) => a.is(b),
            _ => self == other,
        }
    }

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

fn leave(trail: &mut Trail<Place>, place: Place) {
    trail.leave(Some(place));
    trail.keep_last(KEPT);
}

#[derive(Default)]
pub(crate) struct Places {
    trail: Trail<Place>,
    here: Option<Place>,
}

impl Places {
    /// A link leaves its source on Back.
    pub(crate) fn visit_card(&mut self, from: Option<CardVisit>, to: CardVisit) {
        if let Some(here) = &mut self.here {
            if let Some(from) = from {
                let mut left = here.clone();
                left.card = Some(Box::new(from));
                leave(&mut self.trail, left);
            }
            here.card = Some(Box::new(to));
        }
    }

    /// Keep the placements that `update` keeps.
    pub(crate) fn refresh_cards(
        &mut self,
        campaign: Uuid,
        mut update: impl FnMut(&mut CardVisit) -> bool,
    ) {
        self.trail.retain_mut(|place| {
            place.campaign != Some(campaign) || place.card.as_deref_mut().is_none_or(&mut update)
        });
    }

    /// An ordinary selection moves the current card without a new visit.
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
        let here = self.here.as_ref();
        here.is_some_and(|here| matches!(here.item, Item::Sheet(_)))
    }

    /// After a draw: what the window shows. A frame with no change copies nothing.
    pub(crate) fn observe(&mut self, app: &Splat) {
        if self.here.as_ref().is_some_and(|here| app.shows(here)) {
            return;
        }
        let Some(now) = app.place() else {
            return;
        };
        if let Some(here) = self.here.replace(now) {
            let now = self.here.as_ref();
            // A search previews its first match while the DM types: that is no visit.
            let replaced = |now: &Place| {
                here.is(now)
                    || here.campaign == now.campaign
                        && now.item.page() == Page::Library
                        && matches!(&here.item, Item::Library(place) if place.preview())
            };
            if !now.is_some_and(replaced) {
                leave(&mut self.trail, here);
            }
        }
    }

    /// The place that a step goes to now.
    pub(crate) fn destination(&self, step: Step, app: &mut Splat) -> Option<&Place> {
        self.visits(step, app).next().map(|(_, place)| place)
    }

    /// The visits that can open, nearest first, each with its place on the trail. It skips items
    /// that are gone, other campaigns and a second visit in a row to one place.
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
                let stop =
                    place.title(app).is_some() && previous.is_none_or(|last| !last.holds(place));
                if stop {
                    previous = Some(place);
                }
                stop
            })
    }

    /// Go one step, or to one visit of the menu. The skipped visits stay on the other side.
    pub(crate) fn go(
        &mut self,
        step: Step,
        choice: Option<&(usize, Place)>,
        app: &mut Splat,
    ) -> bool {
        let chosen = |(at, place): &(usize, &Place)| {
            choice.is_none_or(|(i, chosen)| i == at && *place == chosen)
        };
        let Some((mut offset, target)) = self.visits(step, app).find(chosen) else {
            return false;
        };
        let page = app.page;
        if !app.open_place(target) {
            // A draft holds its page on another item. Stop at the visit that shows now.
            let mut passed = self.trail.ahead(step).take(offset);
            match passed.position(|place| page != app.page && app.shows(place)) {
                Some(shown) => offset = shown,
                None => return true,
            }
        }
        for _ in 0..=offset {
            let here = self.here.take();
            self.here = self.trail.go(step, here, |_| Some(())).map(|(at, ())| at);
        }
        self.trail.retain(|place| place.title(app).is_some());
        true
    }
}

impl Place {
    /// Its current name, or none when it is gone. A page without an open item has an empty name.
    /// Each item is found by an index: this runs on every frame.
    fn title(&self, app: &mut Splat) -> Option<String> {
        if self.campaign != app.campaigns.active_id() {
            return None;
        }
        let name = |name: &str| Some(name.to_owned());
        match &self.item {
            Item::Page(Page::Run) if !app.encounters.has_run() => None,
            Item::Page(_) => name(""),
            Item::Tab(tab) => name(tab.label()),
            Item::Ledger(tab) => name(tab.label()),
            Item::Inventory => {
                app.settings.login()?;
                app.campaigns.active_campaign()?.dndbeyond_campaign_id?;
                name("Party inventory")
            }
            Item::Group(_) | Item::Encounter(_) if !app.encounters.is_read() => name(""),
            Item::Group(id) => name(app.encounters.group_name(*id)?),
            Item::Encounter(id) => name(app.encounters.encounter_name(*id)?),
            Item::World(_) if self.card.is_some() => name(""),
            Item::World(at) => {
                let Some(index) = app.lookup.index() else {
                    return name("");
                };
                if let Some(id) = at.note {
                    index.position(id)?;
                }
                Some(at.title(&index).unwrap_or_default())
            }
            Item::Session(id) => {
                let note = app.sessions.gv_note_of(*id)?;
                Some(format!("{} · {}", note.number, note.title))
            }
            Item::Event(id) => {
                let (timeline, at) = (&app.timeline, app.timeline.position(id)?);
                Some(timeline.events()[at].label(timeline.shape().days()[at]))
            }
            Item::Sheet(id) => name(app.sheet_title(id)?),
            Item::Run(id) => {
                let run = app.encounters.run().filter(|run| run.id() == *id);
                name(&run?.name)
            }
            Item::Library(at) if app.library.has_place(at) => {
                name(app.library.place_name(at).unwrap_or_default())
            }
            Item::Library(_) => None,
        }
    }

    /// Its name and its page, or the page alone.
    pub(crate) fn label(&self, app: &mut Splat) -> (String, Option<&'static str>) {
        let page = self.item.page().name();
        let title = match &self.card {
            Some(card) => format!("{} · {}", card.title, card.board),
            None => self.title(app).unwrap_or_default(),
        };
        if title.is_empty() || title == page {
            return (page.to_owned(), None);
        }
        (title, Some(page))
    }

    /// What tells it from a visit with the same name in the menu.
    pub(crate) fn source(&self, app: &Splat) -> Option<String> {
        match &self.item {
            Item::World(at) => at.passage_detail(app.lookup.index()?.as_ref()),
            Item::Encounter(id) => app.encounters.encounter_source(*id).map(str::to_owned),
            Item::Event(id) => Some(format!("Event {}", app.timeline.position(id)? + 1)),
            Item::Library(at) => app.library.place_source(at),
            _ => None,
        }
    }
}

impl Splat {
    fn sheet_title(&self, id: &str) -> Option<&str> {
        let mut linked = self.party.reader.members.iter();
        if let Some(member) = linked.find(|member| member.id == id) {
            return Some(&member.name);
        }
        let id = id.parse::<Uuid>().ok()?;
        let mut by_hand = self.party.by_hand.members().iter();
        Some(&by_hand.find(|member| member.id == id)?.facts.name)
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

    /// Whether what the page reads has been read.
    fn settled(&self) -> bool {
        match self.content_page() {
            Some(Page::World) => self.lookup.index().is_some(),
            Some(Page::Encounters) => self.encounters.is_read(),
            Some(Page::Library) => self.library.settled(),
            _ => true,
        }
    }

    pub(crate) fn place(&self) -> Option<Place> {
        self.settled().then(|| Place {
            campaign: self.campaigns.active_id(),
            item: self.current_item(),
            card: None,
        })
    }

    /// Whether the window shows `place` now, item and list alike.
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
