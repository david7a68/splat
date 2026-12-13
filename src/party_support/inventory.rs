//! D&D Beyond's shared equipment. The party reader owns this state, so a change of
//! campaign, link or sign-in drops the view, the catalogue and any late replies together.
#[path = "inventory/wire.rs"]
mod wire;

use crate::{auth::Session, party_sync::Reader, state_context::StateContext};
use splat_content::matching::{NameList, Shown};
use std::{
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: u64,
    pub name: String,
    pub quantity: u32,
    pub location: String,
    pub detail: String,
    pub blocked: Option<String>,
    pub definition: Option<Definition>,
    // The whole mapping matters. A rename, charge or note can change under an open question.
    raw: Arc<serde_json::Value>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Definition {
    pub id: u64,
    pub kind: u64,
    pub bundle: u32,
    pub pack: bool,
    pub name: String,
    pub detail: String,
}

#[derive(Clone, Debug)]
pub enum Change {
    Add(Definition, u32),
    Remove(Item, u32),
}

impl Change {
    pub fn name(&self) -> &str {
        match self {
            Self::Add(d, _) => &d.name,
            Self::Remove(item, _) => &item.name,
        }
    }

    pub fn quantity(&self) -> u32 {
        match self {
            Self::Add(_, n) | Self::Remove(_, n) => *n,
        }
    }

    pub fn pieces(&self) -> u64 {
        match self {
            Self::Add(d, n) => u64::from(*n) * u64::from(d.bundle),
            Self::Remove(_, n) => u64::from(*n),
        }
    }

    pub fn limit(&self) -> u32 {
        match self {
            Self::Add(..) => 10,
            Self::Remove(item, _) => item.quantity,
        }
    }

    fn allowed(&self, items: &[Item]) -> bool {
        (1..=self.limit()).contains(&self.quantity())
            && match self {
                Self::Remove(item, _) => item.blocked.is_none() && items.contains(item),
                Self::Add(..) => true,
            }
    }

    fn confirmed(&self, before: &[Item], after: &[Item], added: &[u64]) -> bool {
        match self {
            Self::Add(d, _) if d.pack => {
                // A pack expands into its contents. Verify the new mappings returned by Beyond.
                let mut fresh = after
                    .iter()
                    .map(|i| i.id)
                    .collect::<std::collections::HashSet<_>>();
                for item in before {
                    fresh.remove(&item.id);
                }
                !added.is_empty() && added.iter().all(|id| fresh.contains(id))
            }
            Self::Add(d, _) => {
                // Beyond can combine stacks or make one mapping per copy.
                let total = |items: &[Item]| {
                    items
                        .iter()
                        .filter(|i| {
                            i.definition
                                .as_ref()
                                .is_some_and(|v| (v.kind, v.id) == (d.kind, d.id))
                        })
                        .map(|i| u64::from(i.quantity))
                        .sum::<u64>()
                };
                total(after) == total(before) + self.pieces()
            }
            Self::Remove(item, n) => {
                let left = after.iter().find(|i| i.id == item.id);
                if *n == item.quantity {
                    left.is_none()
                } else {
                    left.is_some_and(|i| i.quantity == item.quantity - n)
                }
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

#[derive(Clone)]
enum Request {
    Refresh,
    Catalog,
    Send(u64, Arc<Change>),
}

enum Reply {
    Items(Rows<Item>, Option<Result<String, String>>),
    Catalog(Rows<Definition>),
}

fn run(service: &mut impl Service, request: Request, gate: &Mutex<bool>) -> Result<Reply, String> {
    let rows = |items| Rows::new(items, |i: &Item| &i.name);
    match request {
        Request::Refresh => Ok(Reply::Items(rows(service.read()?), None)),
        Request::Catalog => Ok(Reply::Catalog(Rows::new(service.catalog()?, |d| &d.name))),
        Request::Send(character, change) => {
            service.check_character(character)?;
            let before = service.read()?;
            if !change.allowed(&before) {
                return Ok(Reply::Items(
                    rows(before),
                    Some(Err(
                        "This item changed on D&D Beyond. Check the list before removing it."
                            .into(),
                    )),
                ));
            }
            if !gate.lock().is_ok_and(|active| *active) {
                return Err("The campaign or sign-in changed.".into());
            }
            // An add is not idempotent. Read again even if the reply was lost. Never replay it.
            let sent = service.write(character, &change);
            let after = service.read().map_err(|_| {
                format!(
                    "Could not check the change to {}. Refresh the party before trying again.",
                    change.name()
                )
            })?;
            let result = sent.and_then(|added| {
                if !change.confirmed(&before, &after, &added) {
                    return Err(format!("D&D Beyond has not confirmed the change to {}. Check the quantity before trying again.", change.name()));
                }
                let verb = if matches!(*change, Change::Add(..)) { "Added" } else { "Removed" };
                Ok(format!("{verb} {} × {}.", change.pieces(), change.name()))
            });
            Ok(Reply::Items(rows(after), Some(result)))
        }
    }
}

#[derive(Default)]
pub enum Pane {
    #[default]
    Closed,
    Items,
    Catalog,
    Confirm(Change),
}

#[derive(Default)]
pub struct Inventory {
    pane: Pane,
    items: Option<Rows<Item>>,
    catalog: Option<Rows<Definition>>,
    query: String,
    shown: Option<Shown>,
    next: Option<Instant>,
    pending: Option<Pending>,
    pub error: Option<String>,
    pub result: Option<Result<String, String>>,
    #[cfg(any(test, feature = "test-support"))]
    fixture: Option<fixture::Shop>,
}

impl Inventory {
    pub fn pane(&self) -> &Pane {
        &self.pane
    }

    pub fn open(&self) -> bool {
        !matches!(self.pane, Pane::Closed)
    }

    pub fn adding(&self) -> bool {
        matches!(self.pane, Pane::Catalog | Pane::Confirm(Change::Add(..)))
    }

    pub fn show(&mut self, pane: Pane) {
        self.pane = pane;
        self.filter("");
    }

    pub fn confirm(&mut self, change: Change) {
        self.pane = Pane::Confirm(change);
    }

    pub fn cancel(&mut self) {
        self.pane = if self.adding() {
            Pane::Catalog
        } else {
            Pane::Items
        };
    }

    pub fn set_quantity(&mut self, quantity: u32) {
        if let Pane::Confirm(change) = &mut self.pane {
            let quantity = quantity.clamp(1, change.limit());
            match change {
                Change::Add(_, n) | Change::Remove(_, n) => *n = quantity,
            }
        }
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn filter(&mut self, query: &str) {
        self.query = query.to_owned();
        self.refilter();
    }

    fn refilter(&mut self) {
        let index = if self.adding() {
            self.catalog.as_ref().map(|r| &r.index)
        } else {
            self.items.as_ref().map(|r| &r.index)
        };
        self.shown = index.map(|i| i.holding(&self.query.trim().to_lowercase()));
    }

    pub fn count(&self) -> Option<usize> {
        self.items.as_ref().map(|r| r.entries.len())
    }

    pub fn visible(&self) -> usize {
        self.shown.as_ref().map_or(0, Shown::len)
    }

    pub fn row(&self, at: usize) -> Option<Change> {
        let i = self.shown.as_ref()?.at(at)?;
        Some(if self.adding() {
            Change::Add(self.catalog.as_ref()?.entries[i].clone(), 1)
        } else {
            let item = &self.items.as_ref()?.entries[i];
            Change::Remove(
                item.clone(),
                if item.whole_only() { item.quantity } else { 1 },
            )
        })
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
        if reply.is_err() {
            self.next = Some(Instant::now() + Duration::from_secs(60));
            if self.adding() {
                self.show(Pane::Items);
            }
        }
        match reply {
            Ok(Reply::Items(items, result)) => {
                self.items = Some(items);
                self.error = None;
                if let Some(result) = result {
                    if result.is_err() && self.adding() {
                        self.show(Pane::Items);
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
        if let Some(progress) = self.inventory.progress() {
            return Some(progress);
        }
        if self.inventory.error.is_some() || self.inventory.items.is_none() {
            return Some("Refresh the party to check the inventory.");
        }
        self.inventory_character().is_none().then_some(
            "To change the inventory, you need permission to edit a character in this campaign.",
        )
    }

    pub fn open_catalog(&mut self, session: Session, ctx: &StateContext) {
        if self.inventory_blocked().is_some() {
            return;
        }
        self.inventory.show(Pane::Catalog);
        if self.inventory.catalog.is_none() {
            self.request_inventory(session, ctx, Request::Catalog);
        }
    }

    pub fn send_inventory(&mut self, session: Session, ctx: &StateContext) {
        if self.inventory_blocked().is_some() {
            return;
        }
        let Some(character) = self.inventory_character() else {
            return;
        };
        let Pane::Confirm(change) = self.inventory.pane() else {
            return;
        };
        let request = Request::Send(character, change.clone().into());
        self.inventory.cancel();
        self.inventory.result = None;
        self.request_inventory(session, ctx, request);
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
            self.inventory.next =
                Some(Instant::now() + Duration::from_secs(if self.stream_open { 60 } else { 15 }));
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

    #[derive(Default)]
    pub(super) struct Shop {
        items: Vec<Item>,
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
                    name: name.to_string(),
                    detail: "Adventuring gear · Common".into(),
                })
                .collect::<Vec<_>>();
            let items = catalog
                .iter()
                .enumerate()
                .map(|(i, d)| Item {
                    id: i as u64 + 10,
                    name: d.name.clone(),
                    quantity: 3,
                    location: "Party inventory".into(),
                    detail: String::new(),
                    blocked: None,
                    definition: Some(d.clone()),
                    raw: serde_json::Value::Null.into(),
                })
                .collect();
            Self {
                items,
                catalog,
                ..Default::default()
            }
        }
    }

    impl Service for Shop {
        fn read(&mut self) -> Result<Vec<Item>, String> {
            Ok(self.items.clone())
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
                Change::Add(d, n) => {
                    self.items
                        .iter_mut()
                        .find(|i| i.definition.as_ref() == Some(d))
                        .unwrap()
                        .quantity += n
                }
                Change::Remove(item, n) => {
                    self.items
                        .iter_mut()
                        .find(|i| i.id == item.id)
                        .unwrap()
                        .quantity -= n;
                    self.items.retain(|i| i.quantity > 0);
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
        pub fn simulate(&mut self, names: &[&str]) {
            self.fixture = Some(Shop::new(names));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_write_even_when_the_reply_is_lost() {
        let mut shop = fixture::Shop::new(&["Rope", "Rope"]);
        let gate = Mutex::new(true);
        let mut inv = Inventory::default();
        inv.show(Pane::Items);
        inv.accept(run(&mut shop, Request::Refresh, &gate));
        inv.show(Pane::Catalog);
        inv.pending = Some(Pending {
            task: Request::Catalog,
            rx: mpsc::channel().1,
        });
        inv.accept(Err("No catalogue.".into()));
        assert!(
            inv.error.is_none() && matches!(inv.pane(), Pane::Items),
            "a catalogue error leaves removal available"
        );
        let first = inv.row(0).unwrap();
        let other = inv.row(1).unwrap();
        let mut pack = shop.catalog().unwrap()[0].clone();
        pack.pack = true;
        let items = shop.read().unwrap();
        let pack = Change::Add(pack, 1);
        assert!(
            pack.confirmed(&[], &items, &[10, 11]),
            "both pack entries arrived"
        );
        assert!(
            !pack.confirmed(&items, &items, &[10, 11]),
            "old entries do not confirm a pack"
        );
        let add = Change::Add(shop.catalog().unwrap()[0].clone(), 2);
        inv.show(Pane::Catalog);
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
                &Mutex::new(false)
            )
            .is_err()
        );
        assert_eq!(shop.writes, 2, "a closed campaign cannot write");
    }
}
