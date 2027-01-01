//! Back and Forward for the whole window. After each draw the root reads the place that the window
//! shows, and `Places::observe` leaves the last one on the trail when it changed, so no way to move
//! can skip the history. A page that is loading is no place.
use crate::design::memo::Revision;
use crate::encounters::{Listed, Reveal};
use crate::history::{Step, Trail};
use crate::sessions::page::View;
use crate::{EncounterSection, Page, PageTab, Splat};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

pub(crate) const KEPT: usize = 200;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Place {
    campaign: Option<Uuid>,
    item: Item,
    card: Option<Box<CardVisit>>,
    /// What Lookup showed when its entry opened on a page of its own. The way back shows it again.
    lookup: Option<Box<crate::lookup::Visit>>,
    /// The row that the list of Encounters showed.
    row: Option<Listed>,
}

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
    View(gpui::Point<gpui::Pixels>, f32),
}

/// The saved form of a place is `Item::kept`: `ui-state.json` holds one for each campaign.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Item {
    Page(Page),
    #[serde(skip)]
    World(Box<crate::world::page::Place>),
    Session(Uuid),
    Templates,
    /// The open event, independent of the list cursor.
    Event(String),
    /// The current character, and whether the DM opened it: a narrow page shows the list until then.
    Sheet(String, bool),
    Inventory,
    Tab(PageTab),
    Ledger(EncounterSection),
    Group(Uuid),
    Encounter(Uuid),
    Run(Uuid),
    Library(Box<crate::library::Place>),
}

impl Item {
    fn page(&self) -> Page {
        match self {
            Self::Page(page) => *page,
            Self::Tab(tab) => tab.page(),
            Self::World(_) => Page::World,
            Self::Session(_) | Self::Templates => Page::Sessions,
            Self::Event(_) => Page::Timeline,
            Self::Sheet(..) | Self::Inventory => Page::Party,
            Self::Ledger(_) | Self::Group(_) | Self::Encounter(_) => Page::Encounters,
            Self::Run(_) => Page::Run,
            Self::Library(_) => Page::Library,
        }
    }

    /// Opening the first item replaces the empty visit, except for two destinations of their own.
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Inventory | Self::Templates, Self::Page(_))
            | (Self::Page(_), Self::Inventory | Self::Templates) => false,
            (Self::Page(a), Self::Page(b)) => a == b,
            (Self::Page(page), item) | (item, Self::Page(page)) => {
                *page != Page::Encounters && *page == item.page()
            }
            (Self::World(a), Self::World(b)) => a.is(b),
            (Self::Library(a), Self::Library(b)) => a.file == b.file && a.passage == b.passage,
            (Self::Sheet(a, _), Self::Sheet(b, _)) => a == b,
            _ => self == other,
        }
    }

    /// The encounter or the group in the editor.
    fn in_editor(&self) -> Option<Uuid> {
        match self {
            Self::Group(id) | Self::Encounter(id) => Some(*id),
            _ => None,
        }
    }

    /// The page, tab and open item, without searches and scroll positions. World, Session and Party
    /// keep their own open item, and an open fight comes back by itself.
    fn kept(&self) -> Option<Self> {
        Some(match self {
            Self::Run(_) | Self::Page(Page::Run) => return None,
            Self::Session(_) => Self::Page(Page::Sessions),
            Self::Sheet(..) => Self::Page(Page::Party),
            Self::World(_) => Self::Page(Page::World),
            Self::Library(at) => Self::Library(Box::new(at.kept())),
            item => item.clone(),
        })
    }

    fn holds(&self, target: &Self) -> bool {
        (!matches!(self, Self::Page(_)) || matches!(target, Self::Page(_))) && self.same(target)
    }
}

impl Place {
    pub(crate) fn is_templates(&self) -> bool {
        matches!(self.item, Item::Templates)
    }

    pub(crate) fn is(&self, other: &Self) -> bool {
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

#[derive(Default, PartialEq)]
enum Arrival {
    #[default]
    Visit,
    History,
    Preview(gpui::ElementId),
}

#[derive(Default)]
pub(crate) struct Places {
    trail: Trail<Place>,
    here: Option<Place>,
    arrival: Arrival,
    /// Where the DM was in each campaign.
    pub(crate) last: BTreeMap<Uuid, Item>,
    /// The campaign of the last frame.
    campaign: Option<Uuid>,
    /// The last place of a campaign that just opened, until its page can show it.
    arriving: Option<Item>,
}

impl From<BTreeMap<Uuid, Item>> for Places {
    fn from(last: BTreeMap<Uuid, Item>) -> Self {
        Self {
            last,
            ..Self::default()
        }
    }
}

impl Places {
    /// Before the frame: a campaign opens where the DM left it. True asks for another frame.
    pub(crate) fn arrive(&mut self, app: &mut Splat) -> bool {
        let now = app.campaigns.active_id();
        let opened = std::mem::take(&mut app.campaigns.opened);
        if self.campaign != now {
            let from = std::mem::replace(&mut self.campaign, now);
            // Another change of the campaign (a removed one, its Undo, a checked folder) shows its
            // result on a page of its own.
            let arrives = opened || self.here.is_none();
            let last = now.filter(|_| arrives).and_then(|id| self.last.get(&id));
            // At the start, and with no campaign, the DM has a page already.
            let goes = opened && (from.is_some() || app.page == Page::Settings);
            let last = last.filter(|last| goes || last.page() == app.page);
            self.arriving = last.cloned();
            if let Some(last) = &self.arriving {
                app.page = last.page();
            }
            return self.arriving.is_some();
        }
        if self
            .arriving
            .as_ref()
            .is_some_and(|last| last.page() != app.page)
        {
            self.arriving = None;
        }
        if app.settled()
            && let Some(mut item) = self.arriving.take()
        {
            if let Item::Library(at) = &mut item {
                let Some(place) = app.library.arriving(at) else {
                    return false;
                };
                **at = place;
            }
            let (campaign, card) = (now, None);
            let place = Place {
                campaign,
                item,
                card,
                lookup: None,
                row: None,
            };
            if place.title(app).is_some() {
                app.open_place(&place);
            }
        }
        false
    }

    /// A link leaves its source on Back.
    pub(crate) fn visit_card(&mut self, from: CardVisit, to: CardVisit) {
        if let Some(here) = &mut self.here {
            let mut left = here.clone();
            left.card = Some(Box::new(from));
            leave(&mut self.trail, left);
            here.card = Some(Box::new(to));
        }
    }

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

    /// Lookup gives the page of its entry the room.
    pub(crate) fn left_lookup(&mut self, shown: Option<crate::lookup::Visit>) {
        if let Some(here) = &mut self.here {
            here.lookup = shown.map(Box::new);
        }
    }

    pub(crate) fn card(&self) -> Option<&CardVisit> {
        self.here.as_ref()?.card.as_deref()
    }

    /// The World notes that the DM opened, the latest first.
    pub(crate) fn world_notes(&self) -> impl Iterator<Item = Uuid> + '_ {
        let places = self.here.iter().chain(self.trail.ahead(Step::Back));
        places.filter_map(|place| match &place.item {
            Item::World(at) => at.note,
            _ => None,
        })
    }

    pub(crate) fn on_sheet(&self) -> bool {
        let here = self.here.as_ref();
        here.is_some_and(|here| matches!(here.item, Item::Sheet(..)))
    }

    /// Until another press, a reveal or a change of owner belongs to the history step.
    pub(crate) fn pressed(&mut self, moving: bool) {
        // The DM acts before the page is read: it stays as the DM leaves it.
        self.arriving = None;
        if !moving || self.arrival == Arrival::History {
            self.arrival = Arrival::Visit;
        }
    }

    #[cfg(test)]
    pub(crate) fn observe(&mut self, app: &Splat) {
        self.observe_from(app, None);
    }

    /// After the draw. True when the last place of the campaign is another one.
    pub(crate) fn observe_from(&mut self, app: &Splat, preview: Option<gpui::ElementId>) -> bool {
        let Some(mut now) = app.place() else {
            return false;
        };
        if matches!(now.item, Item::Ledger(_)) {
            now.row.clone_from(&app.encounters.listed);
        }
        // Back and Forward set `here` themselves, so this comes before the check of a new place.
        let kept = now.campaign.zip(now.item.kept());
        let kept =
            kept.filter(|(id, item)| self.arriving.is_none() && self.last.get(id) != Some(item));
        let moved = kept.is_some();
        self.last.extend(kept);
        let same = |here: &Place| (here.campaign, &here.item) == (now.campaign, &now.item);
        if let Some(here) = self.here.as_mut().filter(|here| same(here)) {
            // The entry did not open, or it stood here already: this visit goes on.
            here.lookup = None;
            here.row = now.row;
            return moved;
        }
        // Revealing another row can update the stored scroll position before a pause
        // opens that row. It is still part of the same walk through the list.
        if matches!(self.arrival, Arrival::Preview(_))
            && self.here.as_ref().is_some_and(|here| here.holds(&now))
        {
            self.here = Some(now);
            return moved;
        }
        let next = preview.map_or(Arrival::Visit, Arrival::Preview);
        let walking = matches!(next, Arrival::Preview(_)) && self.arrival == next;
        if self.arrival != Arrival::History {
            self.arrival = next;
        }
        if let Some(here) = self.here.replace(now) {
            let now = self.here.as_ref();
            // A search previews its first match while the DM types: that is no visit.
            let replaced = |now: &Place| {
                here.is(now)
                    || here.campaign == now.campaign
                        && (walking
                            || now.item.page() == Page::Library
                                && matches!(&here.item, Item::Library(place) if place.preview))
            };
            if self.arrival != Arrival::History && !now.is_some_and(replaced) {
                leave(&mut self.trail, here);
            }
        }
        moved
    }

    pub(crate) fn destination(&self, step: Step, app: &mut Splat) -> Option<&Place> {
        self.visits(step, app).next().map(|(_, place)| place)
    }

    /// Where an arrow leads. When a World note stays open, the tab says what changes.
    pub(crate) fn way(&self, step: Step, app: &mut Splat) -> Option<String> {
        let to = self.destination(step, app)?;
        if let (Some(Item::World(here)), Item::World(at)) =
            (self.here.as_ref().map(|here| &here.item), &to.item)
            && here.note == at.note
            && here.tab() != at.tab()
        {
            return Some(at.tab().to_owned());
        }
        Some(to.label(app).0)
    }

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

    /// The row that the list of Encounters shows after a step to its visit. The nearest visit from
    /// an editor shows what was open there. Each other one shows the row that it had.
    fn row_after(&self, nth: usize, to: &Place, app: &Splat) -> Option<Listed> {
        let open = self.here.as_ref().filter(|_| nth == 0);
        let open = open.and_then(|here| here.item.in_editor());
        let open = open.filter(|id| app.encounters.has_row(*id));
        open.map(Listed::Note).or_else(|| to.row.clone())
    }

    /// What tells the `nth` visit of the menu from another one with its title.
    pub(crate) fn source(&self, nth: usize, place: &Place, app: &Splat) -> Option<String> {
        match place.item {
            Item::Ledger(_) => app
                .encounters
                .listed_name(&self.row_after(nth, place, app)?),
            _ => place.source(app),
        }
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
        let mut visits = self.visits(step, app).enumerate();
        let found = visits.find(|(_, visit)| chosen(visit));
        let Some((nth, (mut offset, target))) = found else {
            return false;
        };
        drop(visits);
        let page = app.page;
        let row = self.row_after(nth, target, app);
        let opened = app.open_place(target);
        if matches!(target.item, Item::Ledger(_)) {
            app.encounters.reveal = row.map(Reveal::Visit);
        }
        self.arrival = Arrival::History;
        if !opened {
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
        if let Some(here) = &mut self.here
            && let Some(shown) = here.lookup.take()
        {
            app.in_lookup(|lookup| lookup.return_to(*shown));
        }
        self.trail.retain_mut(|place| place.title(app).is_some());
        true
    }
}

impl Place {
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
            Item::Templates => name("Templates"),
            Item::Inventory => {
                app.settings.login()?;
                app.campaigns.active_campaign()?.dndbeyond_campaign_id?;
                name("Party inventory")
            }
            Item::Group(_) | Item::Encounter(_)
                if !app.encounters.is_read() || app.encounters.busy() =>
            {
                name("")
            }
            Item::Group(id) => name(app.encounters.group_name(*id)?),
            Item::Encounter(id) => name(app.encounters.encounter_name(*id)?),
            Item::World(_) if self.card.is_some() => name(""),
            Item::World(at) => {
                let Some(index) = app.lookup.index() else {
                    return name("");
                };
                at.title(&index)
            }
            Item::Session(id) => {
                if app.sessions.shares_label(*id) {
                    return app.sessions.distinct_name(*id);
                }
                let note = app.sessions.gv_note_of(*id)?;
                Some(format!("{} · {}", note.number, note.title))
            }
            Item::Event(id) => {
                let (timeline, at) = (&app.timeline, app.timeline.position(id)?);
                Some(timeline.events()[at].label(timeline.shape().days[at]))
            }
            Item::Sheet(id, opened) => {
                let member = app.sheet_title(id)?;
                name(if *opened { member } else { "" })
            }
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

    fn source(&self, app: &Splat) -> Option<String> {
        match &self.item {
            Item::World(at) => {
                let passage = at.passage_detail(app.lookup.index()?.as_ref());
                passage.or_else(|| Some(at.tab().to_owned()))
            }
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

    /// A new character can cover a linked sheet. When that form goes away,
    /// only another linked selection can take the sheet's place.
    pub(crate) fn party_sheet_open(&self) -> bool {
        self.party_sheet_requested && self.party.selected_sheet().is_some()
    }

    pub(crate) fn party_member_open(&self) -> bool {
        self.party.by_hand.form.is_some() || self.party_sheet_open()
    }

    /// A wide window can show both panes. The last selection owns the history entry.
    pub(crate) fn inventory_selected(&self) -> bool {
        self.party.reader.inventory.open && !self.party_member_open()
    }

    pub(crate) fn open_party_inventory(&mut self) -> bool {
        if !self.party.by_hand.leave() {
            return false;
        }
        self.party_sheet_requested = false;
        self.party.reader.inventory.show();
        true
    }

    /// The list of Encounters shows this tab, also after the end of its search.
    pub(crate) fn show_encounter_tab(&mut self, section: EncounterSection) {
        (self.encounter_section, self.encounter_search_origin) = (section, None);
    }

    /// A return to the list visits the tab that holds the requested row.
    pub(crate) fn reveal_encounter(&mut self) {
        if let Some(Reveal::Note(_, section) | Reveal::Run(_, section)) = self.encounters.reveal {
            self.show_encounter_tab(section);
        }
    }

    fn current_item(&self) -> Item {
        let Some(page) = self.content_page() else {
            return Item::Page(self.page);
        };
        let item = match page {
            Page::World => Some(Item::World(Box::new(self.world_page.place()))),
            Page::Sessions if self.sessions.gv_templates_shown() => Some(Item::Templates),
            Page::Sessions => self.sessions.gv_selected().map(Item::Session),
            Page::Timeline => self.timeline_page.selected.clone().map(Item::Event),
            Page::Settings => Some(Item::Tab(PageTab::Settings(self.settings_tab))),
            Page::Campaign => Some(Item::Tab(PageTab::Campaign(self.campaign_tab()))),
            Page::Party if self.inventory_selected() => Some(Item::Inventory),
            Page::Party => self.party.current().map(|member| {
                let opened = self.party_member_open();
                Item::Sheet(member.to_string(), opened)
            }),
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
            lookup: None,
            row: None,
        })
    }

    fn shows(&self, place: &Place) -> bool {
        let now = self.place();
        now.is_some_and(|now| (now.campaign, &now.item) == (place.campaign, &place.item))
    }

    fn open_place(&mut self, place: &Place) -> bool {
        self.page = place.item.page();
        let already_open = match &place.item {
            Item::World(_) | Item::Sheet(..) => self.shows(place),
            Item::Library(_) if !self.library.dirty() => self.shows(place),
            // Two visits to one tab can have two rows.
            Item::Ledger(_) => false,
            _ => self.current_item().holds(&place.item),
        };
        if already_open {
            return true;
        }
        match &place.item {
            Item::Page(_) | Item::Run(_) => match self.page {
                Page::Party if self.party.reader.inventory.open => {
                    self.party.reader.inventory.close();
                    true
                }
                Page::Encounters => self.encounters.return_to(None),
                Page::Sessions => {
                    self.sessions.gv_show_notes();
                    true
                }
                _ => true,
            },
            Item::World(at) => {
                if let Some(campaign) = self.campaigns.active_campaign() {
                    self.world_page.open_place(&campaign, at);
                }
                true
            }
            Item::Templates => {
                self.sessions.view = View::Templates;
                true
            }
            Item::Session(id) => {
                self.sessions.gv_show_notes();
                self.sessions.select(Some(*id));
                self.sessions.gv_selected() == Some(*id)
            }
            Item::Event(id) => {
                self.timeline_page.reveal(id, &mut self.timeline);
                self.timeline_page.focus_title = false;
                true
            }
            Item::Tab(tab) => self.open_tab(*tab),
            Item::Group(id) | Item::Encounter(id) => self.encounters.return_to(Some(*id)),
            Item::Ledger(section) => {
                self.encounters.return_to(None);
                // The words of the search can lead to a row of another tab. Without them the list
                // is on this one again.
                self.encounter_search_origin = Some(*section);
                self.encounter_section = *section;
                true
            }
            Item::Inventory => self.open_party_inventory(),
            Item::Sheet(id, opened) => {
                let shown = self.party.choose(id.clone());
                if !shown || !(*opened || self.party.by_hand.leave()) {
                    return false;
                }
                if !opened {
                    self.party.reader.inventory.close();
                }
                self.party_sheet_requested = *opened && self.party.by_hand.form.is_none();
                true
            }
            Item::Library(at) => self.library.open_place(at),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SettingsTab;

    fn visit(app: &mut Splat, places: &mut Places, pages: &[Page]) {
        for page in pages {
            app.page = *page;
            places.observe(app);
        }
    }

    #[test]
    fn a_step_returns_to_the_last_place_and_forward_comes_back() {
        let (mut app, mut places) = (Splat::default(), Places::default());
        // A page shown twice is one visit, and the Run page with no run is gone.
        let pages = [Page::Timeline, Page::Timeline, Page::Run, Page::Party];
        visit(&mut app, &mut places, &pages);
        visit(&mut app, &mut places, &[Page::Settings]);
        app.settings_tab = SettingsTab::Recording;
        places.observe(&app);
        for (step, went, page) in [
            (Step::Back, true, Page::Settings),
            (Step::Back, true, Page::Party),
            (Step::Back, true, Page::Timeline),
            (Step::Back, false, Page::Timeline),
            (Step::Forward, true, Page::Party),
            (Step::Forward, true, Page::Settings),
            (Step::Forward, true, Page::Settings),
            (Step::Forward, false, Page::Settings),
        ] {
            assert_eq!(places.go(step, None, &mut app), went);
            assert_eq!(app.page, page);
            places.observe(&app);
        }
        assert_eq!(app.settings_tab, SettingsTab::Recording);
    }

    #[test]
    fn a_place_of_another_campaign_is_skipped_and_the_trail_is_bounded() {
        let (mut app, mut places) = (Splat::default(), Places::default());
        places.trail.leave(Some(Place {
            campaign: Some(Uuid::from_u128(7)),
            item: Item::Page(Page::Timeline),
            card: None,
            lookup: None,
            row: None,
        }));
        visit(&mut app, &mut places, &[Page::Party]);
        assert!(!places.go(Step::Back, None, &mut app));
        for _ in 0..KEPT {
            visit(&mut app, &mut places, &[Page::Timeline, Page::Party]);
        }
        assert_eq!(places.trail.ahead(Step::Back).count(), KEPT);
    }
}
