//! D&D Beyond's shared equipment. The party reader owns this state, so a change of
//! campaign, link or sign-in drops the view, the catalogue and any late replies together.
#[path = "inventory/wire.rs"]
mod wire;

use crate::design::memo::{Changed, Revised, Revision};
use crate::{auth::Session, party_sync::Reader, state_context::StateContext};
use splat_content::matching::{NameList, Shown};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Bag {
    pub id: u64,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: u64,
    pub name: String,
    pub quantity: u32,
    pub location: Option<Bag>,
    pub contents: Option<usize>,
    pub can_store: bool,
    pub detail: String,
    pub blocked: Option<String>,
    pub definition: Option<Definition>,
    // The whole mapping matters. A rename, charge or note can change under an open question.
    raw: Arc<serde_json::Value>,
}

impl Item {
    pub fn bag(&self) -> Option<Bag> {
        self.can_store.then(|| Bag {
            id: self.id,
            name: self.name.clone(),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Definition {
    pub id: u64,
    pub kind: u64,
    pub bundle: u32,
    pub pack: bool,
    pub container: bool,
    pub name: String,
    pub detail: String,
}

impl Definition {
    pub fn loose_only(&self) -> bool {
        self.container || self.pack
    }
}

#[derive(Clone, Debug)]
pub enum Change {
    Add(Definition, u32, Option<Bag>),
    Remove(Item, u32),
    /// The new total of a single stack, independent of catalogue bundle sizes.
    Set(Item, u32),
}

impl Change {
    pub fn name(&self) -> &str {
        match self {
            Self::Add(d, _, _) => &d.name,
            Self::Remove(item, _) | Self::Set(item, _) => &item.name,
        }
    }

    pub fn quantity(&self) -> u32 {
        match self {
            Self::Add(_, n, _) | Self::Remove(_, n) | Self::Set(_, n) => *n,
        }
    }

    pub fn pieces(&self) -> u64 {
        match self {
            Self::Add(d, n, _) => u64::from(*n) * u64::from(d.bundle),
            Self::Remove(_, n) | Self::Set(_, n) => u64::from(*n),
        }
    }

    pub fn limit(&self) -> u32 {
        match self {
            Self::Add(..) => 10,
            Self::Remove(item, _) => item.quantity,
            Self::Set(..) => u32::MAX,
        }
    }

    pub fn location(&self) -> Option<&Bag> {
        match self {
            Self::Add(_, _, bag) => bag.as_ref(),
            Self::Remove(item, _) | Self::Set(item, _) => item.location.as_ref(),
        }
    }

    /// The same target drives the preview, the write and its readback. A target of
    /// zero always means deleting the mapping, never writing a zero quantity.
    fn stack_target(&self) -> Option<(&Item, u32)> {
        match self {
            Self::Set(item, n) if item.can_adjust() && *n != 0 && *n != item.quantity => {
                Some((item, *n))
            }
            Self::Remove(item, n) if item.blocked.is_none() && *n > 0 => {
                let remaining = item.quantity.checked_sub(*n)?;
                (remaining == 0 || !item.whole_only()).then_some((item, remaining))
            }
            _ => None,
        }
    }

    fn allowed(&self, items: &[Item]) -> bool {
        (1..=self.limit()).contains(&self.quantity())
            && match self {
                Self::Remove(..) | Self::Set(..) => self
                    .stack_target()
                    .is_some_and(|(item, _)| items.contains(item)),
                Self::Add(d, _, Some(bag)) => {
                    !d.loose_only()
                        && items
                            .iter()
                            .any(|i| i.can_store && i.id == bag.id && i.name == bag.name)
                }
                Self::Add(_, _, None) => true,
            }
    }

    fn confirmed(&self, before: &[Item], after: &[Item], added: &[u64]) -> bool {
        match self {
            Self::Add(d, _, _) if d.pack => {
                // A pack expands into its contents. Verify the new mappings returned by Beyond.
                let mut fresh = after.iter().map(|i| i.id).collect::<HashSet<_>>();
                for item in before {
                    fresh.remove(&item.id);
                }
                !added.is_empty() && added.iter().all(|id| fresh.contains(id))
            }
            Self::Add(d, _, destination) => {
                // Beyond can combine stacks or make one mapping per copy.
                let total = |items: &[Item]| {
                    items
                        .iter()
                        .filter(|i| {
                            i.location.as_ref().map(|b| b.id) == destination.as_ref().map(|b| b.id)
                                && i.definition
                                    .as_ref()
                                    .is_some_and(|v| (v.kind, v.id) == (d.kind, d.id))
                        })
                        .map(|i| u64::from(i.quantity))
                        .sum::<u64>()
                };
                total(after) == total(before) + self.pieces()
            }
            Self::Remove(..) | Self::Set(..) => {
                self.stack_target().is_some_and(|(item, target)| {
                    let left = after.iter().find(|i| i.id == item.id);
                    if target == 0 {
                        left.is_none()
                    } else {
                        left.is_some_and(|i| {
                            i.location == item.location
                                && i.definition == item.definition
                                && i.quantity == target
                        })
                    }
                })
            }
        }
    }
}

trait Service {
    fn read(&mut self) -> Result<Vec<Item>, String>;
    fn catalog(&mut self) -> Result<Vec<Definition>, String>;
    fn check_character(&mut self, id: u64) -> Result<(), String>;
    fn write(&mut self, character: u64, change: &Change) -> Result<Vec<u64>, String>;
}

struct Rows<T> {
    entries: Vec<T>,
    index: NameList,
}

impl<T> Rows<T> {
    fn new(entries: Vec<T>, name: impl Fn(&T) -> &str) -> Self {
        let index = NameList::new(entries.iter().map(name));
        Self { entries, index }
    }
}

/// Positions in the shared inventory. Only the Loose items heading has no stack.
pub type StackOrder = Vec<Option<usize>>;

struct Stock {
    rows: Rows<Item>,
    loose: usize,
    containers: usize,
    visible: Arc<StackOrder>,
    bags: Arc<[Bag]>,
    totals: HashMap<(u64, u64), u64>,
}

impl Stock {
    fn new(entries: Vec<Item>) -> Self {
        let mut bags = Vec::new();
        let mut totals = HashMap::new();
        let names = entries
            .iter()
            .map(|item| {
                if let Some(bag) = item.bag() {
                    bags.push(bag);
                }
                if let Some(d) = &item.definition {
                    *totals.entry((d.kind, d.id)).or_default() += u64::from(item.quantity);
                }
                match &item.location {
                    Some(bag) => format!("{}\n{}", item.name, bag.name),
                    None => item.name.clone(),
                }
            })
            .collect::<Vec<_>>();
        let index = NameList::new(names.iter().map(String::as_str));
        Self {
            loose: entries.iter().take_while(|i| i.contents.is_none()).count(),
            containers: entries.iter().filter(|i| i.contents.is_some()).count(),
            visible: Arc::default(),
            rows: Rows { entries, index },
            bags: bags.into(),
            totals,
        }
    }
}

#[derive(Clone)]
enum Request {
    Refresh,
    Catalog,
    Send(u64, Arc<Change>),
}

enum Reply {
    Items(Stock, Option<Result<String, String>>),
    Catalog(Rows<Definition>),
}

fn run(
    service: &mut impl Service,
    request: Request,
    gate: &Mutex<crate::party_sync::Gate>,
) -> Result<Reply, String> {
    match request {
        Request::Refresh => Ok(Reply::Items(Stock::new(service.read()?), None)),
        Request::Catalog => Ok(Reply::Catalog(Rows::new(service.catalog()?, |d| &d.name))),
        Request::Send(character, change) => {
            service.check_character(character)?;
            let before = service.read()?;
            if !change.allowed(&before) {
                return Ok(Reply::Items(
                    Stock::new(before),
                    Some(Err(
                        "The item or container changed on D&D Beyond. Check the inventory and try again."
                            .into(),
                    )),
                ));
            }
            if !gate.lock().is_ok_and(|active| active.open) {
                return Err("The campaign or sign-in changed.".into());
            }
            // An add is not idempotent. Read again even if the reply was lost. Never replay it.
            let place = change
                .location()
                .map_or("Loose items", |bag| bag.name.as_str());
            let target = format!("{} in {place}", change.name());
            let sent = service
                .write(character, &change)
                .map_err(|why| format!("{target}. {why}"));
            let after = service.read().map_err(|_| {
                format!(
                    "Could not check the change to {target}. Refresh the party before trying again."
                )
            })?;
            let result = sent.and_then(|added| {
                if !change.confirmed(&before, &after, &added) {
                    return Err(format!("D&D Beyond has not confirmed the change to {target}. Check the quantity before trying again."));
                }
                let (verb, preposition) = match change.as_ref() {
                    Change::Set(_, n) => return Ok(format!("Set {target} to {n}.")),
                    Change::Add(..) => ("Added", "to"),
                    Change::Remove(..) => ("Removed", "from"),
                };
                let place = change.location().map_or(String::new(), |bag| {
                    format!(" {preposition} {}", bag.name)
                });
                Ok(format!("{verb} {} × {}{place}.", change.pieces(), change.name()))
            });
            Ok(Reply::Items(Stock::new(after), Some(result)))
        }
    }
}

/// The catalogue belongs to one visit. Asking about an item keeps that visit alive.
#[derive(Default)]
struct Catalog {
    query: String,
    bag: Option<Bag>,
    matches: Option<Shown>,
}

pub enum Visit {
    Resume,
    LeaveCatalog,
    Close,
}

#[derive(Default)]
enum Pane {
    #[default]
    Closed,
    Items,
    Catalog(Catalog),
    Confirm(Revised<Review>, Option<Catalog>),
    Adjust(Revised<Review>),
    /// Back to the roster hides a proposed count without submitting or cancelling it.
    Paused(Revised<Review>),
}

/// Keep bad input with the proposal. A hidden stack cannot leave a valid
/// prefix in the confirmation bar after the DM has typed a larger number.
pub struct Review {
    pub change: Arc<Change>,
    pub rejected: Option<String>,
}

/// A button keeps the version it displayed, including the count and destination.
pub struct InventorySend(Revision);

impl From<Change> for Revised<Review> {
    fn from(change: Change) -> Self {
        Self::new(Review {
            change: Arc::new(change),
            rejected: None,
        })
    }
}

#[derive(Default)]
pub struct Inventory {
    pane: Pane,
    items: Option<Stock>,
    catalog: Option<Rows<Definition>>,
    query: String,
    collapsed: HashSet<u64>,
    next: Option<Instant>,
    pending: Option<Pending>,
    pub error: Option<String>,
    pub result: Option<Result<String, String>>,
    #[cfg(any(test, feature = "test-support"))]
    fixture: Option<fixture::Shop>,
}

impl Inventory {
    pub fn question(&self) -> Option<&Review> {
        match &self.pane {
            Pane::Confirm(review, _) => Some(review),
            _ => None,
        }
    }

    pub fn browsing_items(&self) -> bool {
        matches!(self.pane, Pane::Items)
    }

    fn valid_review(&self) -> Option<&Revised<Review>> {
        let (Pane::Confirm(review, _) | Pane::Adjust(review)) = &self.pane else {
            return None;
        };
        review.rejected.is_none().then_some(review)
    }

    pub fn proposal(&self) -> Option<InventorySend> {
        Some(InventorySend(self.valid_review()?.revision()))
    }

    fn take_proposal(&mut self, shown: &InventorySend, character: u64) -> Option<Request> {
        let current = self.valid_review()?;
        if current.revision() != shown.0 {
            return None;
        }
        let request = Request::Send(character, current.change.clone());
        self.cancel();
        self.result = None;
        Some(request)
    }

    pub fn open(&self) -> bool {
        !matches!(self.pane, Pane::Closed | Pane::Paused(_))
    }

    /// The roster and history use the same transitions. Showing a sheet leaves the
    /// visit alone. A different owner replaces the entire reader, including this state.
    pub fn visit(&mut self, visit: Visit) {
        self.pane = match (visit, std::mem::take(&mut self.pane)) {
            (Visit::Resume, Pane::Closed) | (Visit::LeaveCatalog, Pane::Catalog(_)) => Pane::Items,
            (Visit::Resume, Pane::Paused(review)) => Pane::Adjust(review),
            (Visit::Close, Pane::Adjust(review) | Pane::Paused(review)) => Pane::Paused(review),
            (Visit::Close, _) => {
                self.query.clear();
                Pane::Closed
            }
            (_, unchanged) => {
                self.pane = unchanged;
                return;
            }
        };
        self.refilter();
    }

    fn enter_catalog(&mut self, bag: Option<Bag>) {
        self.pane = Pane::Catalog(Catalog {
            bag,
            ..Default::default()
        });
        self.refilter();
    }

    fn catalog_view(&self) -> Option<&Catalog> {
        match &self.pane {
            Pane::Catalog(view) | Pane::Confirm(_, Some(view)) => Some(view),
            _ => None,
        }
    }

    pub fn adding(&self) -> bool {
        self.catalog_view().is_some()
    }

    pub fn catalog_matches(&self) -> Option<&Shown> {
        self.catalog_view()?.matches.as_ref()
    }

    pub fn confirm(&mut self, change: Change) {
        self.pane = match (std::mem::take(&mut self.pane), &change) {
            (Pane::Items, Change::Remove(..)) => Pane::Confirm(change.into(), None),
            (Pane::Catalog(view), Change::Add(..)) => Pane::Confirm(change.into(), Some(view)),
            (unchanged, _) => unchanged,
        };
    }

    pub fn adjustment(&self) -> Option<(&Item, u32)> {
        let (Pane::Adjust(review) | Pane::Paused(review)) = &self.pane else {
            return None;
        };
        if review.rejected.is_some()
            && let Change::Set(item, _) = &*review.change
        {
            return Some((item, item.quantity));
        }
        review.change.stack_target()
    }

    pub fn rejected_count(&self) -> Option<&str> {
        match &self.pane {
            Pane::Adjust(review) | Pane::Confirm(review, _) => review.rejected.as_deref(),
            _ => None,
        }
    }

    pub fn review_stack(&mut self, item: Item, amount: &Result<i64, String>) {
        if !matches!(self.pane, Pane::Items | Pane::Adjust(_)) || !item.can_adjust() {
            return;
        }
        let original = match self.adjustment() {
            Some((original, _)) if original.id == item.id => original.clone(),
            Some(_) => return,
            None => item,
        };
        let quantity = original.quantity;
        self.pane = match amount {
            Err(words) => Pane::Adjust(Revised::new(Review {
                change: Change::Set(original, quantity).into(),
                rejected: Some(words.clone()),
            })),
            Ok(target) if *target == i64::from(quantity) => Pane::Items,
            Ok(0) => Pane::Adjust(Change::Remove(original, quantity).into()),
            Ok(target) => {
                let Ok(target) = u32::try_from(*target) else {
                    return;
                };
                Pane::Adjust(Change::Set(original, target).into())
            }
        };
    }

    pub fn review_quantity(&mut self, amount: &Result<i64, String>) {
        match amount {
            Ok(n) => self.set_quantity(*n as u32),
            Err(words) => {
                if let Pane::Confirm(review, _) = &mut self.pane {
                    review.revise(|review| {
                        let previous = review.rejected.replace(words.clone());
                        Changed::from(previous.as_ref() != Some(words))
                    });
                }
            }
        }
    }

    #[cfg(test)]
    fn adjust(&mut self, item: Item, target: u32) {
        self.review_stack(item, &Ok(target.into()));
    }

    pub fn cancel(&mut self) {
        self.pane = match std::mem::take(&mut self.pane) {
            Pane::Confirm(_, Some(view)) => Pane::Catalog(view),
            Pane::Confirm(_, None) | Pane::Adjust(_) => Pane::Items,
            Pane::Paused(_) => Pane::Closed,
            unchanged => unchanged,
        };
    }

    pub fn set_quantity(&mut self, quantity: u32) {
        if let Pane::Confirm(review, _) = &mut self.pane {
            review.revise(|review| {
                let quantity = quantity.clamp(1, review.change.limit());
                let changed =
                    review.rejected.take().is_some() || quantity != review.change.quantity();
                match Arc::make_mut(&mut review.change) {
                    Change::Add(_, n, _) | Change::Remove(_, n) | Change::Set(_, n) => {
                        *n = quantity
                    }
                }
                Changed::from(changed)
            });
        }
    }

    pub fn query(&self) -> &str {
        self.catalog_view().map_or(&self.query, |view| &view.query)
    }

    pub fn filter(&mut self, query: &str) {
        match &mut self.pane {
            Pane::Catalog(view) | Pane::Confirm(_, Some(view)) => view.query = query.to_owned(),
            _ => self.query = query.to_owned(),
        }
        self.refilter();
    }

    fn refilter(&mut self) {
        let query = self.query().trim().to_lowercase();
        if let Pane::Catalog(view) | Pane::Confirm(_, Some(view)) = &mut self.pane {
            view.matches = self.catalog.as_ref().map(|r| r.index.holding(&query));
        } else if let Some(stock) = &mut self.items {
            let matches = stock.rows.index.holding(&query);
            let mut visible = Vec::with_capacity(matches.len() + 1);
            if query.is_empty() && stock.loose > 0 && stock.containers > 0 {
                visible.push(None);
            }
            for place in (0..matches.len()).filter_map(|i| matches.at(i)) {
                let item = &stock.rows.entries[place];
                if query.is_empty()
                    && item
                        .location
                        .as_ref()
                        .is_some_and(|b| self.collapsed.contains(&b.id))
                {
                    continue;
                }
                visible.push(Some(place));
            }
            stock.visible = Arc::new(visible);
        }
    }

    pub fn collapsed(&self, id: u64) -> bool {
        self.collapsed.contains(&id)
    }

    pub fn toggle(&mut self, id: u64) {
        if !self.collapsed.remove(&id) {
            self.collapsed.insert(id);
        }
        self.refilter();
    }

    pub fn containers(&self) -> usize {
        self.items.as_ref().map_or(0, |stock| stock.containers)
    }

    pub fn bags(&self) -> Arc<[Bag]> {
        self.items
            .as_ref()
            .map(|stock| stock.bags.clone())
            .unwrap_or_default()
    }

    pub fn held(&self, d: &Definition) -> u64 {
        self.items
            .as_ref()
            .and_then(|stock| stock.totals.get(&(d.kind, d.id)))
            .copied()
            .unwrap_or_default()
    }

    pub fn catalog_bag(&self) -> Option<&Bag> {
        self.catalog_view()?.bag.as_ref()
    }

    pub fn destination(&mut self, bag: Option<Bag>) {
        if let Pane::Confirm(review, _) = &mut self.pane {
            review.revise(|review| {
                let Change::Add(_, _, selected) = Arc::make_mut(&mut review.change) else {
                    return Changed::No;
                };
                let changed = *selected != bag;
                *selected = bag;
                Changed::from(changed)
            });
        }
    }

    pub fn count(&self) -> Option<usize> {
        self.items.as_ref().map(|r| r.rows.entries.len())
    }

    pub fn stacks(&self) -> Option<(&Arc<StackOrder>, &[Item])> {
        if self.adding() {
            return None;
        }
        let stock = self.items.as_ref()?;
        Some((&stock.visible, &stock.rows.entries))
    }

    pub fn visible(&self) -> usize {
        if self.adding() {
            self.catalog_matches().map_or(0, Shown::len)
        } else {
            self.items.as_ref().map_or(0, |stock| stock.visible.len())
        }
    }

    pub fn row(&self, at: usize) -> Option<Change> {
        Some(if self.adding() {
            let i = self.catalog_matches()?.at(at)?;
            Change::Add(
                self.catalog.as_ref()?.entries[i].clone(),
                1,
                self.catalog_bag().cloned(),
            )
        } else {
            let stock = self.items.as_ref()?;
            let item = &stock.rows.entries[(*stock.visible.get(at)?)?];
            Change::Remove(
                item.clone(),
                if item.whole_only() { item.quantity } else { 1 },
            )
        })
    }

    pub fn refreshing(&self) -> bool {
        self.items.is_some()
            && self
                .pending
                .as_ref()
                .is_some_and(|job| matches!(job.task, Request::Refresh))
    }

    pub fn progress(&self) -> Option<&'static str> {
        self.pending.as_ref().map(|job| match &job.task {
            Request::Refresh => "Refreshing inventory…",
            Request::Catalog => "Loading items…",
            Request::Send(..) => "Sending the inventory change…",
        })
    }

    pub fn writing(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|job| matches!(job.task, Request::Send(..)))
    }

    pub(crate) fn invalidate(&mut self) {
        self.next = None;
    }

    fn accept(&mut self, reply: Result<Reply, String>) {
        let task = self.pending.take().map(|job| job.task);
        if let Some(Request::Send(_, change)) = &task
            && let Change::Add(_, _, destination) = change.as_ref()
            && matches!(reply, Err(_) | Ok(Reply::Items(_, Some(Err(_)))))
        {
            // Make the uncertain write visible without opening unrelated containers.
            self.query.clear();
            if let Some(bag) = destination {
                self.collapsed.remove(&bag.id);
            }
        }
        if reply.is_err() {
            self.next = Some(Instant::now() + Duration::from_secs(60));
            // A background read can fail while the DM is reviewing an add.
            // Only a failed catalogue load or a submitted write ends that visit.
            if self.adding() && !matches!(task, Some(Request::Refresh)) {
                self.pane = Pane::Items;
            }
        }
        match reply {
            Ok(Reply::Items(items, result)) => {
                if let Some((item, _)) = self.adjustment()
                    && !items.rows.entries.contains(item)
                {
                    self.result = Some(Err(format!(
                        "{} changed on D&D Beyond. Check the stack and set the quantity again.",
                        item.name
                    )));
                    self.cancel();
                }
                if !self.collapsed.is_empty() {
                    self.collapsed = items
                        .rows
                        .entries
                        .iter()
                        .filter(|i| {
                            i.contents.is_some_and(|n| n > 0) && self.collapsed.contains(&i.id)
                        })
                        .map(|i| i.id)
                        .collect();
                }
                self.items = Some(items);
                self.error = None;
                if let Some(result) = result {
                    if result.is_err() && self.adding() {
                        self.pane = Pane::Items;
                    }
                    self.result = Some(result);
                }
            }
            Ok(Reply::Catalog(catalog)) => self.catalog = Some(catalog),
            Err(error) if matches!(task, Some(Request::Catalog)) => {
                self.result = Some(Err(format!("Could not load items to add. {error}")));
            }
            Err(error) if matches!(task, Some(Request::Send(..))) => {
                self.result = Some(Err(error));
                self.error = Some("Refresh the party to check the inventory.".into());
            }
            Err(error) => self.error = Some(error),
        }
        self.refilter();
    }
}

struct Pending {
    task: Request,
    rx: mpsc::Receiver<Result<Reply, String>>,
}

impl Reader {
    /// The API requires a character context even for campaign equipment. Use a live,
    /// editable member, independently of which sheet the DM last viewed.
    fn inventory_character(&self) -> Option<u64> {
        #[cfg(any(test, feature = "test-support"))]
        if self.inventory.fixture.is_some() {
            return Some(1);
        }
        self.online_ids.iter().find_map(|id| {
            (self.sheet(id)?.source.raw["canEdit"] == true && !self.errors.contains_key(id))
                .then(|| id.parse().ok())
                .flatten()
        })
    }

    pub fn inventory_blocked(&self) -> Option<&'static str> {
        if let Some(progress) = self.inventory.progress()
            && !self.inventory.refreshing()
        {
            return Some(progress);
        }
        if self.inventory.error.is_some() || self.inventory.items.is_none() {
            return Some("Refresh the party to check the inventory.");
        }
        self.inventory_character().is_none().then_some(
            "To change the inventory, you need permission to edit a character in this campaign.",
        )
    }

    pub fn open_catalog(&mut self, session: Session, ctx: &StateContext, bag: Option<Bag>) -> bool {
        if !self.inventory.browsing_items() || self.inventory_blocked().is_some() {
            return false;
        }
        self.inventory.enter_catalog(bag);
        if self.inventory.catalog.is_none() && !self.inventory.refreshing() {
            self.request_inventory(session, ctx, Request::Catalog);
        }
        true
    }

    pub fn send_inventory(
        &mut self,
        shown: &InventorySend,
        session: Session,
        ctx: &StateContext,
    ) -> bool {
        if self.inventory.pending.is_some() || self.inventory_blocked().is_some() {
            return false;
        }
        let Some(character) = self.inventory_character() else {
            return false;
        };
        let Some(request) = self.inventory.take_proposal(shown, character) else {
            return false;
        };
        self.request_inventory(session, ctx, request);
        true
    }

    pub(crate) fn tick_inventory(&mut self, session: &Session, ctx: &StateContext) {
        if let Some(job) = &self.inventory.pending {
            match job.rx.try_recv() {
                Ok(reply) => self.inventory.accept(reply),
                Err(mpsc::TryRecvError::Disconnected) => self
                    .inventory
                    .accept(Err("Could not check the party inventory.".into())),
                Err(mpsc::TryRecvError::Empty) => return,
            }
        }
        if self.on_page
            && self.inventory.open()
            && self.inventory.next.is_none_or(|t| Instant::now() >= t)
        {
            self.request_inventory(session.clone(), ctx, Request::Refresh);
        } else if self.on_page && self.inventory.adding() && self.inventory.catalog.is_none() {
            self.request_inventory(session.clone(), ctx, Request::Catalog);
        }
    }

    fn request_inventory(&mut self, session: Session, ctx: &StateContext, request: Request) {
        let Some(campaign) = self
            .remote_campaign()
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|id| *id > 0)
        else {
            return;
        };
        if self.inventory.pending.is_some() {
            return;
        }
        if !matches!(request, Request::Catalog) {
            self.inventory.next = Some(
                Instant::now() + Duration::from_secs(if self.stream_open() { 60 } else { 15 }),
            );
        }
        let (tx, rx) = mpsc::channel();
        self.inventory.pending = Some(Pending {
            task: request.clone(),
            rx,
        });
        let gate = self.gate.clone();
        if cfg!(any(test, feature = "test-support")) {
            #[cfg(any(test, feature = "test-support"))]
            if let Some(shop) = &mut self.inventory.fixture {
                let _ = tx.send(run(shop, request, &gate));
            }
            return;
        }
        let wake = ctx.waker();
        std::thread::spawn(move || {
            let reply = wire::Live::new(session, campaign)
                .and_then(|mut live| run(&mut live, request, &gate));
            let _ = tx.send(reply);
            wake.request_repaint();
        });
    }
}

#[cfg(any(test, feature = "test-support"))]
mod fixture {
    use super::*;
    use serde_json::{Value, json};

    #[derive(Default)]
    pub(super) struct Shop {
        items: Vec<Value>,
        catalog: Vec<Definition>,
        pub writes: usize,
        pub lose_reply: bool,
    }

    impl Shop {
        pub fn new(names: &[&str]) -> Self {
            let catalog = names
                .iter()
                .enumerate()
                .map(|(i, name)| Definition {
                    id: i as u64 + 1,
                    kind: 2,
                    bundle: 1,
                    pack: false,
                    container: false,
                    name: name.to_string(),
                    detail: "Adventuring gear · Common".into(),
                })
                .collect::<Vec<_>>();
            let items = catalog
                .iter()
                .enumerate()
                .map(|(i, d)| mapping(i as u64 + 10, d, 3, None))
                .collect();
            Self {
                items,
                catalog,
                ..Default::default()
            }
        }
    }

    fn mapping(id: u64, d: &Definition, quantity: u32, bag: Option<u64>) -> Value {
        json!({"id":id,"entityTypeId":1439493548,"quantity":quantity,
            "containerEntityId":bag.unwrap_or(45),"containerEntityTypeId":if bag.is_some(){1439493548}else{618115330},
            "definition":{"id":d.id,"entityTypeId":d.kind,"name":d.name,"isContainer":d.container,"filterType":"Adventuring gear","rarity":"Common"}})
    }

    impl Service for Shop {
        fn read(&mut self) -> Result<Vec<Item>, String> {
            wire::inventory(
                serde_json::from_value(json!({"partyItems":self.items})).unwrap(),
                45,
            )
        }
        fn catalog(&mut self) -> Result<Vec<Definition>, String> {
            Ok(self.catalog.clone())
        }
        fn check_character(&mut self, _: u64) -> Result<(), String> {
            Ok(())
        }
        fn write(&mut self, _: u64, change: &Change) -> Result<Vec<u64>, String> {
            self.writes += 1;
            match change {
                Change::Add(d, n, bag) => {
                    let into = bag.as_ref().map(|b| b.id);
                    let mut row = mapping(0, d, *n, into);
                    if !d.container
                        && let Some(found) = self.items.iter_mut().find(|i| {
                            i["definition"]["id"] == d.id
                                && i["containerEntityId"] == row["containerEntityId"]
                                && i["containerEntityTypeId"] == row["containerEntityTypeId"]
                        })
                    {
                        found["quantity"] =
                            json!(found["quantity"].as_u64().unwrap() + u64::from(*n));
                    } else {
                        row["id"] = json!(
                            self.items
                                .iter()
                                .map(|i| i["id"].as_u64().unwrap())
                                .max()
                                .unwrap_or_default()
                                + 1
                        );
                        self.items.push(row);
                    }
                }
                Change::Remove(..) | Change::Set(..) => {
                    let (item, target) = change.stack_target().unwrap();
                    let found = self.items.iter_mut().find(|i| i["id"] == item.id).unwrap();
                    found["quantity"] = json!(target);
                    self.items.retain(|i| i["quantity"] != 0);
                }
            }
            if self.lose_reply {
                Err("No reply.".into())
            } else {
                Ok(Vec::new())
            }
        }
    }

    impl Inventory {
        pub fn simulate_containers(&mut self, names: &[&str], loose_scrolls: usize) {
            let mut shop = Shop::new(names);
            let mut bag = shop.catalog[0].clone();
            bag.container = true;
            bag.id = 1000;
            bag.name = "Backpack".into();
            for id in [201, 202] {
                shop.items.push(mapping(id, &bag, 1, None));
            }
            shop.catalog.insert(0, bag.clone());
            bag.name = "Belt pouch".into();
            bag.id += 1;
            shop.items.push(mapping(203, &bag, 1, None));
            bag.name = "Scroll case".into();
            bag.id += 1;
            shop.items.push(mapping(204, &bag, 1, None));
            for (i, item) in shop.items.iter_mut().take(names.len()).enumerate() {
                let id = match i {
                    0..=1 => continue,
                    2..=4 => 201,
                    5..=6 => 202,
                    _ if i - 7 < loose_scrolls => continue,
                    _ => 204,
                };
                item["containerEntityId"] = json!(id);
                item["containerEntityTypeId"] = json!(1439493548);
            }
            shop.items[0]["quantity"] = json!(120);
            shop.items[2]["limitedUse"] = json!({"maxUses":6,"numberUsed":2});
            shop.items[6]["isAttuned"] = json!(true);
            shop.items
                .push(mapping(205, &shop.catalog[2], 2, Some(202)));
            self.fixture = Some(shop);
        }

        pub fn simulate(&mut self, names: &[&str]) {
            self.fixture = Some(Shop::new(names));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bag_add_requires_the_same_destination_before_and_after() {
        let mut inv = Inventory::default();
        inv.simulate_containers(
            &["Chalk", "Rope", "Lantern", "Oil", "Piton", "Ration", "Ring"],
            0,
        );
        let shop = inv.fixture.as_mut().unwrap();
        let before = shop.read().unwrap();
        let bag = Bag {
            id: 201,
            name: "Backpack #201".into(),
        };
        let rope = shop.catalog().unwrap()[2].clone();
        let add = Change::Add(rope.clone(), 1, Some(bag.clone()));
        assert!(add.allowed(&before));
        shop.write(1, &Change::Add(rope.clone(), 1, None)).unwrap();
        let wrong = shop.read().unwrap();
        assert!(
            !add.confirmed(&before, &wrong, &[]),
            "a loose copy cannot confirm a bag add"
        );
        shop.write(1, &add).unwrap();
        assert!(add.confirmed(&wrong, &shop.read().unwrap(), &[]));
        let mut renamed = before;
        renamed.iter_mut().find(|i| i.id == bag.id).unwrap().name = "Other".into();
        assert!(!add.allowed(&renamed), "the target changed");

        let gate = Mutex::new(crate::party_sync::Gate::opened());
        shop.lose_reply = true;
        let send = Request::Send(1, add.into());
        let reply = run(shop, send.clone(), &gate);
        inv.toggle(201);
        inv.toggle(202);
        inv.filter("Chalk");
        inv.enter_catalog(None);
        inv.confirm(Change::Add(rope, 1, None));
        let loose = inv.proposal().unwrap();
        inv.destination(Some(bag.clone()));
        assert!(inv.take_proposal(&loose, 1).is_none());
        let single = inv.proposal().unwrap();
        inv.review_quantity(&Err("11".into()));
        assert!(inv.take_proposal(&single, 1).is_none());
        inv.set_quantity(2);
        assert!(inv.take_proposal(&single, 1).is_none());
        inv.filter("Rope");
        let pair = inv.proposal().unwrap();
        let mut reader = Reader::default();
        let read = |inv: &mut Inventory| {
            let refresh = run(inv.fixture.as_mut().unwrap(), Request::Refresh, &gate);
            inv.accept(refresh);
        };
        read(&mut inv);
        inv.pending = Some(Pending {
            task: Request::Refresh,
            rx: mpsc::channel().1,
        });
        inv.accept(Err("No reply.".into()));
        reader.inventory = inv;
        assert_eq!(
            reader.inventory_blocked(),
            Some("Refresh the party to check the inventory."),
            "a failed refresh blocks sending"
        );
        read(&mut reader.inventory);
        assert_eq!(
            reader.inventory_blocked(),
            None,
            "a fresh read permits review"
        );
        let mut inv = std::mem::take(&mut reader.inventory);
        assert_eq!(
            inv.query(),
            "Rope",
            "the catalogue search survives a failed read"
        );
        assert!(
            matches!(inv.take_proposal(&pair, 1), Some(Request::Send(_, change))
            if change.quantity() == 2 && change.location() == Some(&bag))
        );
        assert!(inv.take_proposal(&pair, 1).is_none());
        inv.pending = Some(Pending {
            task: send,
            rx: mpsc::channel().1,
        });
        inv.accept(reply);
        assert!(matches!(&inv.pane, Pane::Items) && inv.query().is_empty());
        assert!(
            !inv.collapsed(201) && inv.collapsed(202),
            "expose only the uncertain destination"
        );
        assert!((0..inv.visible()).any(|row| matches!(inv.row(row),
            Some(Change::Remove(item, _)) if item.name == "Rope" && item.location.as_ref() == Some(&bag) && item.quantity == 2
        )));

        let mut shop = inv.fixture.take().unwrap();
        shop.lose_reply = false;
        let before = shop.read().unwrap();
        let rope = before
            .iter()
            .find(|i| i.name == "Rope" && i.location.as_ref() == Some(&bag))
            .unwrap();
        inv.adjust(rope.clone(), 0);
        assert_eq!(inv.adjustment(), Some((rope, 0)));
        inv.adjust(rope.clone(), rope.quantity);
        assert!(matches!(&inv.pane, Pane::Items), "no change to send");
        inv.adjust(rope.clone(), 7);
        // A stale stepper, menu or Back action cannot replace a pending count.
        let other = before.iter().find(|i| i.id == 11).unwrap();
        inv.adjust(other.clone(), 9);
        inv.confirm(Change::Remove(other.clone(), 1));
        inv.visit(Visit::LeaveCatalog);
        assert_eq!(inv.adjustment(), Some((rope, 7)));
        inv.toggle(201);
        inv.filter("Chalk");
        assert_eq!(
            inv.adjustment(),
            Some((rope, 7)),
            "a hidden item keeps its proposal"
        );
        inv.visit(Visit::Close);
        assert!(!inv.open());
        inv.visit(Visit::Resume);
        assert!(inv.open());
        assert_eq!(inv.query(), "Chalk");
        assert_eq!(inv.adjustment(), Some((rope, 7)));
        inv.filter("");
        inv.toggle(201);
        inv.accept(run(&mut shop, Request::Refresh, &gate));
        assert_eq!(
            inv.adjustment(),
            Some((rope, 7)),
            "a refresh preserves the original mapping"
        );
        let Pane::Adjust(review) = &inv.pane else {
            panic!("expected a staged quantity")
        };
        let change = &review.change;
        let send = Request::Send(1, change.clone());
        let mut moved = rope.clone();
        moved.quantity = 7;
        moved.location = None;
        assert!(!change.confirmed(&before, &[moved], &[]));
        inv.cancel();
        inv.accept(run(&mut shop, send.clone(), &gate));
        assert_eq!(
            inv.result.as_ref().unwrap().as_deref().unwrap(),
            "Set Rope in Backpack #201 to 7."
        );
        let after = shop.read().unwrap();
        let updated = after.iter().find(|i| i.id == rope.id).unwrap();
        assert_eq!(updated.quantity, 7);
        assert_eq!(
            after.iter().find(|i| i.id == 11).unwrap().quantity,
            4,
            "the loose copy is unchanged"
        );
        let writes = shop.writes;
        inv.accept(run(&mut shop, send, &gate));
        assert_eq!(
            shop.writes, writes,
            "a stale quantity cannot overwrite the new one"
        );

        inv.adjust(updated.clone(), 3);
        shop.write(1, &Change::Set(updated.clone(), 9)).unwrap();
        inv.accept(run(&mut shop, Request::Refresh, &gate));
        assert!(matches!(&inv.pane, Pane::Items));
        assert!(inv.result.unwrap().unwrap_err().contains("Rope changed"));
    }

    #[test]
    fn one_write_even_when_the_reply_is_lost() {
        let mut shop = fixture::Shop::new(&["Rope", "Rope"]);
        let gate = Mutex::new(crate::party_sync::Gate::opened());
        let mut inv = Inventory::default();
        inv.visit(Visit::Resume);
        inv.accept(run(&mut shop, Request::Refresh, &gate));
        inv.enter_catalog(None);
        inv.pending = Some(Pending {
            task: Request::Catalog,
            rx: mpsc::channel().1,
        });
        inv.accept(Err("No catalogue.".into()));
        assert!(
            inv.error.is_none() && matches!(&inv.pane, Pane::Items),
            "a catalogue error leaves removal available"
        );
        let first = inv.row(0).unwrap();
        let other = inv.row(1).unwrap();
        let mut pack = shop.catalog().unwrap()[0].clone();
        pack.pack = true;
        let items = shop.read().unwrap();
        let pack = Change::Add(pack, 1, None);
        assert!(
            pack.confirmed(&[], &items, &[10, 11]),
            "both pack entries arrived"
        );
        assert!(
            !pack.confirmed(&items, &items, &[10, 11]),
            "old entries do not confirm a pack"
        );
        let add = Change::Add(shop.catalog().unwrap()[0].clone(), 2, None);
        inv.enter_catalog(None);
        shop.lose_reply = true;
        inv.accept(run(&mut shop, Request::Send(1, add.into()), &gate));
        assert!(
            matches!(inv.result, Some(Err(_))),
            "a lost reply is not success"
        );
        assert_eq!(
            inv.row(0).unwrap().limit(),
            5,
            "read back after a lost reply"
        );
        inv.accept(run(&mut shop, Request::Refresh, &gate));
        shop.lose_reply = false;
        inv.accept(run(&mut shop, Request::Send(1, first.into()), &gate));
        assert_eq!(shop.writes, 1, "never replay or remove a changed stack");
        assert!(
            inv.result
                .as_ref()
                .unwrap()
                .as_ref()
                .unwrap_err()
                .contains("changed")
        );
        inv.accept(run(&mut shop, Request::Send(1, other.into()), &gate));
        assert_eq!(
            inv.row(1).unwrap().limit(),
            2,
            "only the other mapping changes"
        );
        assert_eq!(inv.row(0).unwrap().limit(), 5);
        let remove = inv.row(0).unwrap();
        assert!(
            run(
                &mut shop,
                Request::Send(1, remove.into()),
                &Mutex::new(crate::party_sync::Gate::default())
            )
            .is_err()
        );
        assert_eq!(shop.writes, 2, "a closed campaign cannot write");
    }
}
