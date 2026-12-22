//! The party's shared equipment on D&D Beyond. The party reader owns this state, so a change of
//! campaign, link or sign-in drops the view, the catalogue and any late replies together.
#[path = "inventory/wire.rs"]
mod wire;

use crate::{auth::Session, party_sync::Reader, state_context::StateContext};
use splat_content::matching::{NameList, Shown};
use std::{
    collections::HashSet,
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
    /// How many stacks a container holds.
    pub contents: Option<usize>,
    pub can_store: bool,
    pub detail: String,
    pub blocked: Option<String>,
    pub definition: Option<Definition>,
    /// A rename, a charge or a note can change under an open question.
    raw: Arc<serde_json::Value>,
}

impl Item {
    pub fn bag(&self) -> Option<Bag> {
        self.can_store.then(|| Bag {
            id: self.id,
            name: self.name.clone(),
        })
    }

    pub fn place(&self) -> &str {
        self.location
            .as_ref()
            .map_or("Loose items", |bag| &bag.name)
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

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Add(Definition, u32, Option<Bag>),
    /// The count that a stack keeps. Zero deletes the stack.
    Leave(Item, u32),
}

impl Change {
    /// Remove one, or all of a custom item.
    pub fn remove(item: Item) -> Self {
        let left = if item.whole_only() {
            0
        } else {
            item.quantity.saturating_sub(1)
        };
        Self::Leave(item, left)
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Add(definition, ..) => &definition.name,
            Self::Leave(item, _) => &item.name,
        }
    }

    /// How many to add, or to take off the stack.
    pub fn quantity(&self) -> u32 {
        match self {
            Self::Add(_, count, _) => *count,
            Self::Leave(item, left) => item.quantity.saturating_sub(*left),
        }
    }

    pub fn pieces(&self) -> u64 {
        match self {
            Self::Add(definition, count, _) => u64::from(*count) * u64::from(definition.bundle),
            Self::Leave(..) => self.quantity().into(),
        }
    }

    pub fn limit(&self) -> u32 {
        match self {
            Self::Add(..) => 10,
            Self::Leave(item, _) => item.quantity,
        }
    }

    fn allowed(&self, items: &[Item]) -> bool {
        match self {
            Self::Leave(item, left) => {
                let whole = *left == 0 || item.can_adjust();
                item.blocked.is_none() && whole && *left != item.quantity && items.contains(item)
            }
            Self::Add(definition, count, bag) => {
                (1..=self.limit()).contains(count)
                    && bag.as_ref().is_none_or(|bag| {
                        let mut bags = items.iter().filter_map(Item::bag);
                        !definition.loose_only() && bags.any(|now| now == *bag)
                    })
            }
        }
    }

    fn confirmed(&self, before: &[Item], after: &[Item], added: &[u64]) -> bool {
        match self {
            // A pack expands into its contents: look for the new stacks that the reply named.
            Self::Add(definition, ..) if definition.pack => {
                let has = |items: &[Item], id| items.iter().any(|item| item.id == id);
                let new = |&id: &u64| has(after, id) && !has(before, id);
                !added.is_empty() && added.iter().all(new)
            }
            // D&D Beyond can combine stacks, or make one for each copy.
            Self::Add(definition, _, bag) => {
                let bag = bag.as_ref().map(|bag| bag.id);
                let total = |items: &[Item]| {
                    let here = |item: &&Item| item.location.as_ref().map(|bag| bag.id) == bag;
                    copies(items.iter().filter(here), definition)
                };
                total(after) == total(before) + self.pieces()
            }
            Self::Leave(item, left) => match after.iter().find(|now| now.id == item.id) {
                None => *left == 0,
                Some(now) => {
                    now.quantity == *left
                        && now.location == item.location
                        && now.definition == item.definition
                }
            },
        }
    }

    fn done(&self) -> String {
        match self {
            Self::Leave(item, left) if *left > 0 => {
                format!("Set {} in {} to {left}.", item.name, item.place())
            }
            Self::Leave(item, _) => {
                format!(
                    "Removed {} × {} from {}.",
                    item.quantity,
                    item.name,
                    item.place()
                )
            }
            Self::Add(definition, _, bag) => {
                let bag = bag
                    .as_ref()
                    .map_or(String::new(), |bag| format!(" to {}", bag.name));
                format!("Added {} × {}{bag}.", self.pieces(), definition.name)
            }
        }
    }
}

fn copies<'a>(items: impl Iterator<Item = &'a Item>, wanted: &Definition) -> u64 {
    let same = |d: &Definition| (d.kind, d.id) == (wanted.kind, wanted.id);
    let items = items.filter(|item| item.definition.as_ref().is_some_and(same));
    items.map(|item| u64::from(item.quantity)).sum()
}

trait Service {
    fn read(&mut self) -> Result<Vec<Item>, String>;
    fn catalog(&mut self) -> Result<Vec<Definition>, String>;
    fn check_character(&mut self, id: u64) -> Result<(), String>;
    fn write(&mut self, character: u64, change: &Change) -> Result<Vec<u64>, String>;
}

#[derive(Clone)]
enum Request {
    Refresh,
    Catalog,
    Send(u64, Change),
}

enum Reply {
    Items(Vec<Item>, Option<Result<String, String>>),
    Catalog(Vec<Definition>, NameList),
}

const CHANGED: &str =
    "The item or container changed on D&D Beyond. Check the inventory and try again.";

fn run(
    service: &mut impl Service,
    request: Request,
    gate: &Mutex<crate::party_sync::Gate>,
) -> Result<Reply, String> {
    let (character, change) = match request {
        Request::Refresh => return Ok(Reply::Items(service.read()?, None)),
        Request::Catalog => {
            let catalog = service.catalog()?;
            let names = NameList::new(catalog.iter().map(|definition| &*definition.name));
            return Ok(Reply::Catalog(catalog, names));
        }
        Request::Send(character, change) => (character, change),
    };
    service.check_character(character)?;
    let before = service.read()?;
    if !change.allowed(&before) {
        return Ok(Reply::Items(before, Some(Err(CHANGED.into()))));
    }
    if !gate.lock().is_ok_and(|active| active.open) {
        return Err("The campaign or sign-in changed.".into());
    }
    // An add is not idempotent. Read again even if the reply was lost. Never replay it.
    let sent = service.write(character, &change);
    let name = change.name();
    let after = service.read().map_err(|_| {
        format!("Could not check the change to {name}. Refresh the party before trying again.")
    })?;
    let result = match sent {
        Err(why) => Err(format!("{name}. {why}")),
        Ok(added) if change.confirmed(&before, &after, &added) => Ok(change.done()),
        Ok(_) => Err(format!(
            "D&D Beyond has not confirmed the change to {name}. Check the quantity before trying again."
        )),
    };
    Ok(Reply::Items(after, Some(result)))
}

/// A change that the DM has not confirmed. Bad input stays with it.
pub struct Review {
    pub change: Change,
    pub rejected: Option<String>,
}

#[derive(Default)]
struct Visit {
    query: String,
    bag: Option<Bag>,
    matches: Option<Shown>,
}

/// Positions in the inventory. Only the Loose items heading has no stack.
pub type StackOrder = Vec<Option<usize>>;

#[derive(Default)]
pub struct Inventory {
    pub open: bool,
    /// The DM looks for an item to add.
    adding: Option<Visit>,
    question: Option<Review>,
    /// A count typed in a row. It waits when the DM goes back to the roster.
    count: Option<Review>,
    items: Option<Vec<Item>>,
    visible: Arc<StackOrder>,
    catalog: Option<(Vec<Definition>, NameList)>,
    query: String,
    collapsed: HashSet<u64>,
    next: Option<Instant>,
    pending: Option<(Request, mpsc::Receiver<Result<Reply, String>>)>,
    pub error: Option<String>,
    pub result: Option<Result<String, String>>,
    #[cfg(any(test, feature = "test-support"))]
    fixture: Option<fixture::Shop>,
}

impl Inventory {
    pub fn question(&self) -> Option<&Review> {
        self.question.as_ref()
    }

    pub fn browsing_items(&self) -> bool {
        self.open && !self.adding() && self.question.is_none() && self.count.is_none()
    }

    pub fn adding(&self) -> bool {
        self.adding.is_some()
    }

    pub fn show(&mut self) {
        self.open = true;
        self.refilter();
    }

    pub fn close(&mut self) {
        self.open = false;
        self.question = None;
        self.adding = None;
        if self.count.is_none() {
            self.query.clear();
        }
    }

    pub fn leave_catalog(&mut self) {
        self.adding = None;
        self.refilter();
    }

    fn enter_catalog(&mut self, bag: Option<Bag>) {
        self.adding = Some(Visit {
            bag,
            ..Default::default()
        });
        self.refilter();
    }

    pub fn catalog_matches(&self) -> Option<&Shown> {
        self.adding.as_ref()?.matches.as_ref()
    }

    pub fn catalog_bag(&self) -> Option<&Bag> {
        self.adding.as_ref()?.bag.as_ref()
    }

    pub fn confirm(&mut self, change: Change) {
        if self.open && self.count.is_none() {
            let rejected = None;
            self.question = Some(Review { change, rejected });
        }
    }

    /// The stack with a new count, and that count.
    pub fn adjustment(&self) -> Option<(&Item, u32)> {
        match self.count.as_ref()? {
            Review {
                change: Change::Leave(item, left),
                ..
            } => Some((item, *left)),
            _ => None,
        }
    }

    pub fn rejected_count(&self) -> Option<&str> {
        let review = self.question.as_ref().or(self.count.as_ref())?;
        review.rejected.as_deref()
    }

    pub fn review_stack(&mut self, item: Item, amount: &Result<i64, String>) {
        let original = self.adjustment().map(|(item, _)| item.clone());
        let other = original.as_ref().is_some_and(|first| first.id != item.id);
        if other || !(self.count.is_some() || self.browsing_items()) || !item.can_adjust() {
            return;
        }
        let item = original.unwrap_or(item);
        let (left, rejected) = match amount {
            Ok(count) => (u32::try_from(*count).unwrap_or(item.quantity), None),
            Err(words) => (item.quantity, Some(words.clone())),
        };
        let staged = rejected.is_some() || left != item.quantity;
        self.count = staged.then_some(Review {
            change: Change::Leave(item, left),
            rejected,
        });
    }

    pub fn review_quantity(&mut self, amount: &Result<i64, String>) {
        let Some(review) = &mut self.question else {
            return;
        };
        let limit = review.change.limit();
        review.rejected = amount.as_ref().err().cloned();
        if let Ok(count) = amount {
            let count = (*count).clamp(1, limit.into()) as u32;
            match &mut review.change {
                Change::Add(_, quantity, _) => *quantity = count,
                Change::Leave(item, left) => *left = item.quantity - count,
            }
        }
    }

    pub fn destination(&mut self, bag: Option<Bag>) {
        let review = self.question.as_mut();
        if let Some(Change::Add(_, _, into)) = review.map(|review| &mut review.change) {
            *into = bag;
        }
    }

    pub fn cancel(&mut self) {
        if self.question.take().is_none() {
            self.count = None;
        }
    }

    pub fn query(&self) -> &str {
        self.adding
            .as_ref()
            .map_or(&self.query, |visit| &visit.query)
    }

    pub fn filter(&mut self, query: &str) {
        let visit = self.adding.as_mut();
        *visit.map_or(&mut self.query, |visit| &mut visit.query) = query.to_owned();
        self.refilter();
    }

    fn refilter(&mut self) {
        let query = self.query().trim().to_lowercase();
        if let Some(visit) = &mut self.adding {
            let catalog = self.catalog.as_ref();
            visit.matches = catalog.map(|(_, names)| names.holding(&query));
            return;
        }
        let items = self.items.as_deref().unwrap_or_default();
        let shows = |item: &Item| match &item.location {
            _ if !query.is_empty() => {
                let name = item.name.to_lowercase();
                let bag = item.location.as_ref().map(|bag| bag.name.to_lowercase());
                name.contains(&query) || bag.is_some_and(|bag| bag.contains(&query))
            }
            Some(bag) => !self.collapsed.contains(&bag.id),
            None => true,
        };
        let loose = items.first().is_some_and(|item| item.contents.is_none());
        let heading = query.is_empty() && loose && self.containers() > 0;
        let shown = (0..items.len()).filter(|at| shows(&items[*at])).map(Some);
        self.visible = Arc::new(heading.then_some(None).into_iter().chain(shown).collect());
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
        let items = self.items.iter().flatten();
        items.filter(|item| item.contents.is_some()).count()
    }

    pub fn bags(&self) -> Vec<Bag> {
        self.items.iter().flatten().filter_map(Item::bag).collect()
    }

    pub fn held(&self, definition: &Definition) -> u64 {
        copies(self.items.iter().flatten(), definition)
    }

    pub fn count(&self) -> Option<usize> {
        self.items.as_ref().map(Vec::len)
    }

    pub fn stacks(&self) -> (&Arc<StackOrder>, &[Item]) {
        (&self.visible, self.items.as_deref().unwrap_or_default())
    }

    pub fn visible(&self) -> usize {
        match &self.adding {
            Some(visit) => visit.matches.as_ref().map_or(0, Shown::len),
            None => self.visible.len(),
        }
    }

    pub fn stack(&self, at: usize) -> Option<&Item> {
        self.items.as_ref()?.get((*self.visible.get(at)?)?)
    }

    pub fn definition(&self, at: usize) -> Option<&Definition> {
        self.catalog
            .as_ref()?
            .0
            .get(self.catalog_matches()?.at(at)?)
    }

    pub fn refreshing(&self) -> bool {
        self.items.is_some() && matches!(self.pending, Some((Request::Refresh, _)))
    }

    pub fn progress(&self) -> Option<&'static str> {
        self.pending.as_ref().map(|(task, _)| match task {
            Request::Refresh => "Refreshing inventory…",
            Request::Catalog => "Loading items…",
            Request::Send(..) => "Sending the inventory change…",
        })
    }

    pub fn writing(&self) -> bool {
        matches!(self.pending, Some((Request::Send(..), _)))
    }

    pub(crate) fn invalidate(&mut self) {
        self.next = None;
    }

    fn accept(&mut self, reply: Result<Reply, String>) {
        let task = self.pending.take().map(|(task, _)| task);
        let failed = matches!(reply, Err(_) | Ok(Reply::Items(_, Some(Err(_)))));
        // A background read can fail while the DM reviews an add. That review stays.
        if failed && !matches!(task, Some(Request::Refresh)) {
            self.adding = None;
            self.question = None;
            if let Some(Request::Send(_, Change::Add(_, _, bag))) = &task {
                // Show where the uncertain item would be.
                self.query.clear();
                self.collapsed
                    .retain(|id| bag.as_ref().is_none_or(|bag| bag.id != *id));
            }
        }
        if reply.is_err() {
            self.next = Some(Instant::now() + Duration::from_secs(60));
        }
        match (reply, task) {
            (Ok(Reply::Items(items, result)), _) => {
                self.result = result.or(self.result.take());
                if let Some((item, _)) = self.adjustment()
                    && !items.contains(item)
                {
                    self.result = Some(Err(format!(
                        "{} changed on D&D Beyond. Check the stack and set the quantity again.",
                        item.name
                    )));
                    self.count = None;
                }
                self.collapsed.retain(|id| {
                    let mut items = items.iter();
                    items.any(|item| item.id == *id && item.contents.is_some_and(|n| n > 0))
                });
                self.items = Some(items);
                self.error = None;
            }
            (Ok(Reply::Catalog(catalog, names)), _) => self.catalog = Some((catalog, names)),
            (Err(why), Some(Request::Catalog)) => {
                self.result = Some(Err(format!("Could not load items to add. {why}")));
            }
            (Err(why), Some(Request::Send(..))) => {
                self.result = Some(Err(why));
                self.error = Some("Refresh the party to check the inventory.".into());
            }
            (Err(why), _) => self.error = Some(why),
        }
        self.refilter();
    }
}

impl Reader {
    /// A write needs a character, even for campaign equipment: any one that the DM can edit.
    fn inventory_character(&self) -> Option<u64> {
        #[cfg(any(test, feature = "test-support"))]
        if self.inventory.fixture.is_some() {
            return Some(1);
        }
        let editable = |id: &&String| {
            let sheet = self.sheet(id).filter(|_| !self.errors.contains_key(*id));
            sheet.is_some_and(|sheet| sheet.source.raw["canEdit"] == true)
        };
        self.online_ids.iter().find(editable)?.parse().ok()
    }

    pub fn inventory_blocked(&self) -> Option<&'static str> {
        let inventory = &self.inventory;
        if !inventory.refreshing() && inventory.pending.is_some() {
            return inventory.progress();
        }
        if inventory.error.is_some() || inventory.items.is_none() {
            return Some("Refresh the party to check the inventory.");
        }
        self.inventory_character().is_none().then_some(
            "To change the inventory, you need permission to edit a character in this campaign.",
        )
    }

    pub fn open_catalog(&mut self, session: Session, ctx: &StateContext, bag: Option<Bag>) -> bool {
        let free = self.inventory.browsing_items() && self.inventory_blocked().is_none();
        if free {
            self.inventory.enter_catalog(bag);
            if self.inventory.catalog.is_none() {
                self.request_inventory(session, ctx, Request::Catalog);
            }
        }
        free
    }

    /// Send the change that the DM saw. False when another one is under review now.
    pub fn send_inventory(&mut self, shown: &Change, session: Session, ctx: &StateContext) -> bool {
        let inventory = &self.inventory;
        let review = inventory.question.as_ref().or(inventory.count.as_ref());
        let same = |review: &&Review| review.rejected.is_none() && review.change == *shown;
        let ready = inventory.open && inventory.pending.is_none();
        let character = self.inventory_character();
        let Some(character) = character.filter(|_| ready && review.is_some_and(|r| same(&r)))
        else {
            return false;
        };
        if self.inventory_blocked().is_some() {
            return false;
        }
        self.inventory.cancel();
        self.inventory.result = None;
        self.request_inventory(session, ctx, Request::Send(character, shown.clone()));
        true
    }

    pub(crate) fn tick_inventory(&mut self, session: &Session, ctx: &StateContext) {
        if let Some((_, reply)) = &self.inventory.pending {
            let reply = match reply.try_recv() {
                Ok(reply) => reply,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => Err("Could not check the party inventory.".into()),
            };
            self.inventory.accept(reply);
        }
        let inventory = &self.inventory;
        if !self.on_page || !inventory.open {
        } else if inventory.next.is_none_or(|next| Instant::now() >= next) {
            self.request_inventory(session.clone(), ctx, Request::Refresh);
        } else if inventory.adding() && inventory.catalog.is_none() {
            self.request_inventory(session.clone(), ctx, Request::Catalog);
        }
    }

    fn request_inventory(&mut self, session: Session, ctx: &StateContext, request: Request) {
        let campaign = self.remote_campaign().and_then(|id| id.parse::<u64>().ok());
        let (Some(campaign), None) = (campaign, &self.inventory.pending) else {
            return;
        };
        // Test builds have no route to D&D Beyond.
        #[cfg(any(test, feature = "test-support"))]
        if self.inventory.fixture.is_none() {
            return;
        }
        if !matches!(request, Request::Catalog) {
            let wait = if self.stream_open() { 60 } else { 15 };
            self.inventory.next = Some(Instant::now() + Duration::from_secs(wait));
        }
        let (tx, rx) = mpsc::channel();
        self.inventory.pending = Some((request.clone(), rx));
        let (gate, wake) = (self.gate.clone(), ctx.waker());
        #[cfg(any(test, feature = "test-support"))]
        if let Some(shop) = &mut self.inventory.fixture {
            let _ = tx.send(run(shop, request, &gate));
            return;
        }
        std::thread::spawn(move || {
            let live = wire::Live::new(session, campaign);
            let _ = tx.send(live.and_then(|mut live| run(&mut live, request, &gate)));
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
                Change::Leave(item, target) => {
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
        let send = Request::Send(1, add);
        let reply = run(shop, send.clone(), &gate);
        inv.show();
        inv.toggle(201);
        inv.toggle(202);
        inv.filter("Chalk");
        inv.enter_catalog(None);
        inv.confirm(Change::Add(rope.clone(), 1, None));
        inv.destination(Some(bag.clone()));
        inv.review_quantity(&Err("11".into()));
        assert_eq!(inv.rejected_count(), Some("11"));
        inv.review_quantity(&Ok(2));
        inv.filter("Rope");
        let mut reader = Reader::default();
        let read = |inv: &mut Inventory| {
            let refresh = run(inv.fixture.as_mut().unwrap(), Request::Refresh, &gate);
            inv.accept(refresh);
        };
        read(&mut inv);
        inv.pending = Some((Request::Refresh, mpsc::channel().1));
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
        let question = inv.question().unwrap();
        assert_eq!(question.change, Change::Add(rope, 2, Some(bag.clone())));
        inv.pending = Some((send, mpsc::channel().1));
        inv.accept(reply);
        assert!(inv.browsing_items() && inv.query().is_empty());
        assert!(
            !inv.collapsed(201) && inv.collapsed(202),
            "expose only the uncertain destination"
        );
        assert!(
            (0..inv.visible())
                .filter_map(|row| inv.stack(row))
                .any(|item| item.name == "Rope"
                    && item.location.as_ref() == Some(&bag)
                    && item.quantity == 2)
        );

        let mut shop = inv.fixture.take().unwrap();
        shop.lose_reply = false;
        let before = shop.read().unwrap();
        let rope = before
            .iter()
            .find(|i| i.name == "Rope" && i.location.as_ref() == Some(&bag))
            .unwrap();
        inv.review_stack(rope.clone(), &Ok(0));
        assert_eq!(inv.adjustment(), Some((rope, 0)));
        inv.review_stack(rope.clone(), &Ok(rope.quantity.into()));
        assert!(inv.browsing_items(), "no change to send");
        inv.review_stack(rope.clone(), &Ok(7));
        // A stale stepper, menu or Back action cannot replace a pending count.
        let other = before.iter().find(|i| i.id == 11).unwrap();
        inv.review_stack(other.clone(), &Ok(9));
        inv.confirm(Change::remove(other.clone()));
        assert!(inv.question().is_none());
        assert_eq!(inv.adjustment(), Some((rope, 7)));
        inv.toggle(201);
        inv.filter("Chalk");
        assert_eq!(
            inv.adjustment(),
            Some((rope, 7)),
            "a hidden item keeps its proposal"
        );
        inv.close();
        assert!(!inv.open);
        inv.show();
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
        let change = Change::Leave(rope.clone(), 7);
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

        inv.review_stack(updated.clone(), &Ok(3));
        shop.write(1, &Change::Leave(updated.clone(), 9)).unwrap();
        inv.accept(run(&mut shop, Request::Refresh, &gate));
        assert!(inv.browsing_items());
        assert!(inv.result.unwrap().unwrap_err().contains("Rope changed"));
    }

    #[test]
    fn one_write_even_when_the_reply_is_lost() {
        let mut shop = fixture::Shop::new(&["Rope", "Rope"]);
        let gate = Mutex::new(crate::party_sync::Gate::opened());
        let mut inv = Inventory::default();
        inv.show();
        inv.accept(run(&mut shop, Request::Refresh, &gate));
        inv.enter_catalog(None);
        inv.pending = Some((Request::Catalog, mpsc::channel().1));
        inv.accept(Err("No catalogue.".into()));
        assert!(
            inv.error.is_none() && inv.browsing_items(),
            "a catalogue error leaves removal available"
        );
        let first = Change::remove(inv.stack(0).unwrap().clone());
        let other = Change::remove(inv.stack(1).unwrap().clone());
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
        inv.accept(run(&mut shop, Request::Send(1, add), &gate));
        assert!(
            matches!(inv.result, Some(Err(_))),
            "a lost reply is not success"
        );
        assert_eq!(
            inv.stack(0).unwrap().quantity,
            5,
            "read back after a lost reply"
        );
        inv.accept(run(&mut shop, Request::Refresh, &gate));
        shop.lose_reply = false;
        inv.accept(run(&mut shop, Request::Send(1, first), &gate));
        assert_eq!(shop.writes, 1, "never replay or remove a changed stack");
        assert!(
            inv.result
                .as_ref()
                .unwrap()
                .as_ref()
                .unwrap_err()
                .contains("changed")
        );
        inv.accept(run(&mut shop, Request::Send(1, other), &gate));
        assert_eq!(
            inv.stack(1).unwrap().quantity,
            2,
            "only the other mapping changes"
        );
        assert_eq!(inv.stack(0).unwrap().quantity, 5);
        let remove = Change::remove(inv.stack(0).unwrap().clone());
        assert!(
            run(
                &mut shop,
                Request::Send(1, remove),
                &Mutex::new(crate::party_sync::Gate::default())
            )
            .is_err()
        );
        assert_eq!(shop.writes, 2, "a closed campaign cannot write");
    }
}
