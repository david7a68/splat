//! The party's shared equipment on D&D Beyond. The party reader owns this state, so a change of
//! campaign, link or sign-in drops the view, the catalogue and any late replies together.
#[path = "inventory/wire.rs"]
mod wire;

use crate::{
    auth::Session,
    design::{Acts, HasUndo, ResultOrder, acts::Redo},
    party_sync::Reader,
    state_context::StateContext,
};
use splat_content::matching::{NameList, Shown};
use std::{
    collections::{BTreeMap, HashSet},
    sync::{Arc, Weak, mpsc},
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
    raw: Arc<serde_json::Value>,
}

impl Item {
    pub fn bag(&self) -> Option<Bag> {
        self.can_store.then(|| Bag {
            id: self.id,
            name: self.name.clone(),
        })
    }

    /// `now` is this stack after a count of `left`, in the same place.
    fn left_as(&self, now: &Item, left: u32) -> bool {
        now.id == self.id
            && now.quantity == left
            && now.location == self.location
            && now.definition == self.definition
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
    Leave(Item, u32),
}

impl Change {
    /// To leave all of a stack changes nothing: the question only shows its facts.
    pub fn only_facts(&self) -> bool {
        matches!(self, Self::Leave(item, left) if *left == item.quantity)
    }

    /// Splat takes back a count. D&D Beyond makes a new stack of an item that comes back.
    fn has_undo(&self) -> HasUndo {
        match self {
            Self::Leave(_, left) if *left > 0 => HasUndo::Later,
            _ => HasUndo::No("the stack is new or gone"),
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Add(definition, ..) => &definition.name,
            Self::Leave(item, _) => &item.name,
        }
    }

    /// The stack or the new item, whose last result shows.
    fn object(&self) -> String {
        match self {
            Self::Add(definition, ..) => definition.name.clone(),
            Self::Leave(item, _) => item.id.to_string(),
        }
    }

    pub fn pieces(&self) -> u64 {
        match self {
            Self::Add(definition, count, _) => u64::from(*count) * u64::from(definition.bundle),
            Self::Leave(item, left) => item.quantity.abs_diff(*left).into(),
        }
    }

    fn allowed(&self, items: &[Item]) -> bool {
        match self {
            Self::Leave(item, left) => {
                let whole = *left == 0 || item.can_adjust();
                item.blocked.is_none() && whole && *left != item.quantity && items.contains(item)
            }
            Self::Add(definition, count, bag) => {
                (1..=MOST).contains(count)
                    && bag.as_ref().is_none_or(|bag| {
                        let mut bags = items.iter().filter_map(Item::bag);
                        !definition.loose_only() && bags.any(|now| now == *bag)
                    })
            }
        }
    }

    fn confirmed(&self, before: &[Item], after: &[Item], added: &[u64]) -> bool {
        match self {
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
                Some(now) => item.left_as(now, *left),
            },
        }
    }

    fn done(&self) -> String {
        match self {
            Self::Leave(item, left) if *left > 0 => {
                format!("Set {} in {} to {left}.", item.name, item.place())
            }
            Self::Leave(item, _) => {
                let bag = in_bag(" from", &item.location);
                format!("Removed {} × {}{bag}.", item.quantity, item.name)
            }
            Self::Add(definition, _, bag) => {
                let bag = in_bag(" to", bag);
                format!("Added {} × {}{bag}.", self.pieces(), definition.name)
            }
        }
    }
}

fn in_bag(joint: &str, bag: &Option<Bag>) -> String {
    bag.as_ref()
        .map_or(String::new(), |bag| format!("{joint} {}", bag.name))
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
    Send(u64, Box<Change>, ResultOrder),
}

enum Reply {
    Items(Vec<Item>, Option<Result<(), String>>),
    Catalog(Result<(Vec<Definition>, NameList), String>),
}

pub const MOST: u32 = 10;
const REFRESH: &str = "Refresh the party to check the inventory.";

fn changed(name: &str) -> String {
    format!("{name} or its container changed on D&D Beyond. Check the inventory and try again.")
}

fn run(service: &mut impl Service, request: Request, alive: &Weak<()>) -> Result<Reply, String> {
    let (character, change) = match request {
        Request::Refresh => return Ok(Reply::Items(service.read()?, None)),
        Request::Catalog => {
            return Ok(Reply::Catalog(service.catalog().map(|catalog| {
                let names = NameList::new(catalog.iter().map(|definition| &*definition.name));
                (catalog, names)
            })));
        }
        Request::Send(character, change, _) => (character, change),
    };
    service.check_character(character)?;
    let before = service.read()?;
    if !change.allowed(&before) {
        return Ok(Reply::Items(before, Some(Err(changed(change.name())))));
    }
    if alive.strong_count() == 0 {
        return Err("The campaign or sign-in changed.".into());
    }
    // An add is not idempotent. Read again even if the reply was lost. Never replay it.
    let sent = service.write(character, &change);
    let name = change.name();
    let after = service.read().map_err(|_| {
        format!("Could not check the change to {name}. Refresh the party before trying again.")
    })?;
    let result = match sent {
        Err(why) => Err(format!(
            "{name}. {why} Check the quantity before trying again."
        )),
        Ok(added) if change.confirmed(&before, &after, &added) => Ok(()),
        Ok(_) => Err(format!(
            "D&D Beyond has not confirmed the change to {name}. Check the quantity before trying again."
        )),
    };
    Ok(Reply::Items(after, Some(result)))
}

/// A count that the DM set, until D&D Beyond took it. `from` is the stack it was set on.
struct Count {
    from: Item,
    left: u32,
    at: Instant,
    /// Undo and Redo send an existing step. Only a new count has a fresh ticket.
    ticket: ResultOrder,
}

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

pub type StackOrder = Vec<Option<usize>>;

#[derive(Default)]
pub struct Inventory {
    pub open: bool,
    adding: Option<Visit>,
    question: Option<Review>,
    counts: BTreeMap<u64, Count>,
    items: Option<Vec<Item>>,
    visible: Arc<StackOrder>,
    catalog: Option<(Vec<Definition>, NameList)>,
    query: String,
    collapsed: HashSet<u64>,
    next: Option<Instant>,
    pending: Option<(Request, mpsc::Receiver<Result<Reply, String>>)>,
    pub error: Option<String>,
    pub acts: Acts<Inventory>,
    #[cfg(any(test, feature = "test-support"))]
    fixture: Option<fixture::Shop>,
}

impl Inventory {
    pub fn question(&self) -> Option<&Review> {
        self.question.as_ref()
    }

    pub fn browsing_items(&self) -> bool {
        self.open && !self.adding() && self.question.is_none()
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
        let rejected = None;
        self.question = self.open.then_some(Review { change, rejected });
    }

    pub fn amount(&self, item: &Item) -> u32 {
        let count = self.counts.get(&item.id);
        count.map_or(item.quantity, |count| count.left)
    }

    pub fn set_count(&mut self, item: &Item, left: u32) {
        // The count that D&D Beyond has sends nothing, so it is no step.
        if left == item.quantity && !self.sends(item.id) {
            if let Some(count) = self.counts.remove(&item.id) {
                self.replaced(count.ticket);
            }
            return;
        }
        let undo = Change::Leave(item.clone(), left).has_undo();
        self.queue(item, left, ResultOrder::step(undo));
    }

    fn queue(&mut self, item: &Item, left: u32, ticket: ResultOrder) {
        let previous = self.counts.insert(
            item.id,
            Count {
                from: item.clone(),
                left,
                at: Instant::now(),
                ticket,
            },
        );
        if let Some(previous) = previous
            && !matches!(self.pending, Some((Request::Send(_, _, id), _)) if id == previous.ticket)
        {
            self.replaced(previous.ticket);
        }
    }

    fn replaced(&mut self, ticket: ResultOrder) {
        let why = "You set another count before this one was sent.";
        self.acts.answered(ticket, Some(why.into()));
    }

    /// A count of the stack is on its way.
    fn sends(&self, id: u64) -> bool {
        let Some((Request::Send(_, change, _), _)) = &self.pending else {
            return false;
        };
        matches!(&**change, Change::Leave(item, _) if item.id == id)
    }

    pub fn review_quantity(&mut self, amount: &Result<i64, String>) {
        if let Some(review) = &mut self.question
            && let Change::Add(_, quantity, _) = &mut review.change
        {
            review.rejected = amount.as_ref().err().cloned();
            *quantity = amount.as_ref().map_or(*quantity, |count| *count as u32);
        }
    }

    pub fn destination(&mut self, bag: Option<Bag>) {
        let review = self.question.as_mut();
        if let Some(Change::Add(_, _, into)) = review.map(|review| &mut review.change) {
            *into = bag;
        }
    }

    pub fn cancel(&mut self) {
        self.question = None;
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
        !self.counts.is_empty() || matches!(self.pending, Some((Request::Send(..), _)))
    }

    pub(crate) fn invalidate(&mut self) {
        self.next = None;
    }

    fn accept(&mut self, reply: Result<Reply, String>) {
        let sent = match self.pending.take() {
            Some((Request::Send(_, change, ticket), _)) => Some((*change, ticket)),
            _ => None,
        };
        let refused = matches!(reply, Err(_) | Ok(Reply::Items(_, Some(Err(_)))));
        if refused && matches!(sent, Some((Change::Add(..), _))) {
            self.adding = None;
        }
        match reply {
            Ok(Reply::Catalog(Ok(catalog))) => self.catalog = Some(catalog),
            Ok(Reply::Catalog(Err(why))) => {
                self.adding = None;
                self.question = None;
                let why = format!("Could not load items to add. {why}");
                self.acts.refuse(why);
            }
            Ok(Reply::Items(items, result)) => {
                if let (Some((change, ticket)), Some(result)) = (&sent, result) {
                    match result {
                        Ok(()) => self.say(change, *ticket),
                        Err(why) => self.refuse(change, *ticket, why),
                    }
                }
                self.settle(&items, sent.as_ref().map(|(change, _)| change));
                self.items = Some(items);
                self.error = None;
            }
            Err(why) => {
                self.next = Some(Instant::now() + Duration::from_secs(60));
                self.error = Some(match sent {
                    Some((change, ticket)) => {
                        self.refuse(&change, ticket, why);
                        REFRESH.into()
                    }
                    None => why,
                });
            }
        }
        self.refilter();
    }

    /// A count stays while its stack is as the DM saw it, or as Splat's own change left it. A
    /// count set after that change went is the next change.
    fn settle(&mut self, items: &[Item], sent: Option<&Change>) {
        let acts = &mut self.acts;
        self.counts.retain(|id, count| {
            let now = items.iter().find(|item| item.id == *id);
            if let (Some(Change::Leave(item, left)), Some(now)) = (sent, now)
                && item.id == *id
            {
                count.from = now.clone();
                return count.left != *left;
            }
            let same = now == Some(&count.from);
            if !same {
                let why = changed(&count.from.name);
                if !acts.answered(count.ticket, Some(why.clone())) {
                    acts.warn(notice(id), why);
                }
            }
            same
        });
    }

    /// The last good change and its Undo stay beside the reason.
    fn refuse(&mut self, change: &Change, ticket: ResultOrder, why: String) {
        if let Change::Leave(item, _) = change {
            self.counts.remove(&item.id);
        }
        if !self.acts.answered(ticket, Some(why.clone())) {
            self.acts.warn(notice(change.object()), why);
        }
    }

    fn say(&mut self, change: &Change, id: ResultOrder) {
        self.acts.changed(notice(change.object()));
        if self.acts.answered(id, None) {
            if self.acts.of(change.object()).is_none() {
                self.acts.say(notice(change.object()), change.done());
            }
            return;
        }
        let (item, left) = match change {
            Change::Leave(item, left) if *left > 0 => (item.clone(), *left),
            _ => return self.acts.say(change.object(), change.done()),
        };
        let undo = format!("Undo set {}", item.name);
        self.acts.swap_at(
            id,
            item.id,
            change.done(),
            undo,
            Redo::NoWords,
            move |inv| {
                if inv.error.is_some() {
                    return Err(REFRESH.into());
                }
                let (from, to) = if inv.acts.wait(id) {
                    (left, item.quantity)
                } else {
                    (item.quantity, left)
                };
                let mut items = inv.items.iter().flatten();
                let now = items.find(|now| item.left_as(now, from));
                let now = now.filter(|_| !inv.counts.contains_key(&item.id)).cloned();
                let now = now.ok_or("Not put back. The stack changed since then.")?;
                inv.queue(&now, to, id);
                Ok(())
            },
        );
    }
}

fn notice(object: impl std::fmt::Display) -> String {
    format!("{object} notice")
}

impl Reader {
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
        self.counts_blocked()
    }

    pub fn counts_blocked(&self) -> Option<&'static str> {
        if self.inventory.error.is_some() || self.inventory.items.is_none() {
            return Some(REFRESH);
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

    pub fn send_inventory(&mut self, session: Session, ctx: &StateContext) -> bool {
        let ready = self.inventory.pending.is_none() && self.inventory_blocked().is_none();
        let review = self.inventory.question.as_ref();
        let review = review.filter(|review| ready && review.rejected.is_none());
        let change = review.map(|review| review.change.clone());
        if let Some(change) = &change {
            self.inventory.question = None;
            let id = ResultOrder::step(change.has_undo());
            self.send_change(change.clone(), id, session, ctx);
        }
        change.is_some()
    }

    fn send_change(
        &mut self,
        change: Change,
        ticket: ResultOrder,
        session: Session,
        ctx: &StateContext,
    ) {
        if let Some(character) = self.inventory_character() {
            self.request_inventory(
                session,
                ctx,
                Request::Send(character, change.into(), ticket),
            );
        }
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
        let blocked = self.counts_blocked();
        let inventory = &mut self.inventory;
        inventory
            .counts
            .retain(|_, count| count.left != count.from.quantity);
        // A refresh can fail while a count waits to go, even after leaving Party.
        if let Some(why) = blocked {
            for (_, count) in std::mem::take(&mut inventory.counts) {
                inventory.refuse(
                    &Change::Leave(count.from, count.left),
                    count.ticket,
                    why.into(),
                );
            }
        }
        // The presses of one moment are one change.
        let ready = inventory
            .counts
            .values()
            .find(|count| count.at.elapsed().as_millis() >= 500);
        if let Some(count) = ready {
            let change = Change::Leave(count.from.clone(), count.left);
            let ticket = count.ticket;
            self.send_change(change, ticket, session.clone(), ctx);
        } else if !self.on_page || !inventory.open {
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
        let (alive, wake) = (Arc::downgrade(&self.alive), ctx.waker());
        #[cfg(any(test, feature = "test-support"))]
        if let Some(shop) = &mut self.inventory.fixture {
            let _ = tx.send(run(shop, request, &alive));
            return;
        }
        std::thread::spawn(move || {
            let live = wire::Live::new(session, campaign);
            let _ = tx.send(live.and_then(|mut live| run(&mut live, request, &alive)));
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
        pub fn lose_reply(&mut self) {
            self.fixture.as_mut().unwrap().lose_reply = true;
        }

        pub fn hold_refresh(&mut self) -> impl FnOnce() + use<> {
            let (tx, rx) = mpsc::channel();
            assert!(self.pending.is_none());
            self.pending = Some((Request::Refresh, rx));
            move || tx.send(Err("Lost connection.".into())).unwrap()
        }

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

        let alive = Arc::new(());
        let gate = Arc::downgrade(&alive);
        shop.lose_reply = true;
        let id = ResultOrder::step(add.has_undo());
        let send = Request::Send(1, add.into(), id);
        let reply = run(shop, send.clone(), &gate);
        inv.show();
        inv.enter_catalog(None);
        inv.confirm(Change::Add(rope.clone(), 1, None));
        inv.destination(Some(bag.clone()));
        inv.review_quantity(&Err("11".into()));
        assert!(inv.question().unwrap().rejected.is_some());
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
        assert!(
            !inv.adding(),
            "the DM sees the inventory after an uncertain add"
        );
        assert!(
            (0..inv.visible())
                .filter_map(|row| inv.stack(row))
                .any(|item| item.name == "Rope"
                    && item.location.as_ref() == Some(&bag)
                    && item.quantity == 2)
        );
    }

    fn open(names: &[&str]) -> (Reader, impl Fn(&mut Reader)) {
        let mut reader = Reader::default();
        reader.link_for_test("12");
        reader.inventory.simulate(names);
        reader.inventory.show();
        let session = Session::for_test(Duration::from_secs(9), Duration::from_secs(9));
        let ctx = StateContext::new();
        let tick = move |reader: &mut Reader| {
            for count in reader.inventory.counts.values_mut() {
                count.at -= Duration::from_secs(1);
            }
            reader.tick_inventory(&session, &ctx);
        };
        tick(&mut reader);
        tick(&mut reader);
        (reader, tick)
    }

    fn held(reader: &Reader) -> Vec<u32> {
        let items = reader.inventory.items.iter().flatten();
        items.map(|item| item.quantity).collect()
    }

    fn undo(reader: &mut Reader, id: u64) {
        let act = reader.inventory.acts.of(id).unwrap().id;
        crate::design::acts::undo(&mut reader.inventory, |inv| &mut inv.acts, act);
    }

    #[test]
    fn a_count_set_while_another_is_on_its_way_still_goes() {
        let (mut reader, tick) = open(&["Oil", "Rope"]);
        let [oil, rope] = [0, 1].map(|at| reader.inventory.stack(at).unwrap().clone());
        reader.inventory.set_count(&oil, 4);
        let step = ResultOrder::latest();
        reader.inventory.set_count(&oil, oil.quantity);
        assert_eq!(ResultOrder::latest(), step, "nothing to send is no step");
        assert!(!reader.inventory.writing());
        reader.inventory.set_count(&oil, 4);
        tick(&mut reader);
        reader.inventory.set_count(&oil, 6);
        reader.inventory.set_count(&rope, 2);
        let reserved = ResultOrder::latest();
        assert_eq!(
            ResultOrder::latest_with_undo(),
            reserved,
            "before the reply"
        );
        tick(&mut reader);
        assert_eq!(
            (held(&reader), reader.inventory.amount(&oil)),
            (vec![4, 3], 6)
        );
        while reader.inventory.writing() {
            tick(&mut reader);
        }
        assert_eq!(held(&reader), [6, 2]);
        assert_eq!(
            ResultOrder::latest(),
            reserved,
            "replies leave a later Undo available for Redo"
        );
        // The same stack in a bag is another place, so Undo leaves it.
        let items = reader.inventory.items.as_mut().unwrap();
        items[0].location = Some(Bag {
            id: 201,
            name: "Backpack".into(),
        });
        undo(&mut reader, oil.id);
        assert!(reader.inventory.acts.of(oil.id).unwrap().refused.is_some());
        reader.inventory.items.as_mut().unwrap()[0].location = None;
        undo(&mut reader, oil.id);
        while reader.inventory.writing() {
            tick(&mut reader);
        }
        assert_eq!(held(&reader), [4, 2], "Undo takes back the last count only");
        let ticket = reader.inventory.acts.of(rope.id).unwrap().id;
        undo(&mut reader, rope.id);
        let shop = reader.inventory.fixture.as_mut().unwrap();
        shop.write(1, &Change::Leave(rope.clone(), 9)).unwrap();
        tick(&mut reader);
        tick(&mut reader);
        let refused = reader.inventory.acts.of(rope.id).unwrap();
        assert!(refused.id == ticket && refused.refused.is_some());
        assert_eq!(held(&reader), [4, 9]);
        assert_ne!(reader.inventory.acts.next(false).unwrap().id, ticket);
    }

    #[test]
    fn a_refused_count_leaves_the_others_and_the_newer_stack() {
        let (mut reader, tick) = open(&["Oil", "Rope"]);
        let [oil, rope] = [0, 1].map(|at| reader.inventory.stack(at).unwrap().clone());
        reader.inventory.set_count(&oil, 5);
        reader.inventory.set_count(&rope, 5);
        let shop = reader.inventory.fixture.as_mut().unwrap();
        shop.write(1, &Change::Leave(oil.clone(), 9)).unwrap();
        while reader.inventory.writing() {
            tick(&mut reader);
        }
        assert_eq!(
            held(&reader),
            [9, 5],
            "the newer count stays, and Rope still goes"
        );
        let acts = &reader.inventory.acts;
        let refused = acts.of(notice(oil.id)).unwrap();
        assert!(
            refused.words.contains("Oil or its container changed"),
            "{}",
            refused.words
        );
        assert!(
            acts.of(rope.id).is_some(),
            "each stack keeps its own result"
        );
        let shop = reader.inventory.fixture.as_ref().unwrap();
        assert_eq!(shop.writes, 2);
    }

    #[test]
    fn one_write_even_when_the_reply_is_lost() {
        let mut shop = fixture::Shop::new(&["Rope", "Rope"]);
        let alive = Arc::new(());
        let gate = Arc::downgrade(&alive);
        let mut inv = Inventory::default();
        inv.show();
        inv.accept(run(&mut shop, Request::Refresh, &gate));
        inv.enter_catalog(None);
        inv.pending = Some((Request::Catalog, mpsc::channel().1));
        inv.accept(Ok(Reply::Catalog(Err("No catalogue.".into()))));
        assert!(
            inv.error.is_none() && inv.browsing_items(),
            "a catalogue error leaves removal available"
        );
        let first = Change::Leave(inv.stack(0).unwrap().clone(), 2);
        let other = Change::Leave(inv.stack(1).unwrap().clone(), 2);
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
        let send = |inv: &mut Inventory, shop: &mut fixture::Shop, change: Change| {
            let id = ResultOrder::step(change.has_undo());
            let send = Request::Send(1, change.into(), id);
            inv.pending = Some((send.clone(), mpsc::channel().1));
            inv.accept(run(shop, send, &gate));
        };
        send(&mut inv, &mut shop, add);
        assert!(
            inv.acts.of(notice("Rope")).is_some(),
            "a lost reply is not success"
        );
        assert_eq!(
            inv.stack(0).unwrap().quantity,
            5,
            "read back after a lost reply"
        );
        shop.lose_reply = false;
        send(&mut inv, &mut shop, first);
        assert_eq!(shop.writes, 1, "never replay or remove a changed stack");
        let said = &inv.acts.newest_first().next().unwrap().words;
        assert!(said.contains("changed"));
        send(&mut inv, &mut shop, other);
        assert_eq!(
            inv.stack(1).unwrap().quantity,
            2,
            "only the other mapping changes"
        );
        assert_eq!(inv.stack(0).unwrap().quantity, 5);
        let remove = Change::Leave(inv.stack(0).unwrap().clone(), 0);
        assert!(
            run(
                &mut shop,
                Request::Send(1, remove.into(), ResultOrder::issue()),
                &Weak::new()
            )
            .is_err()
        );
        assert_eq!(shop.writes, 2, "a closed campaign cannot write");
    }
}
