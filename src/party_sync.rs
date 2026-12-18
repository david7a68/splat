//! Read-only API transport and the background reads that keep every party sheet current,
//! whichever page is showing, from the time Splat connects to D&D Beyond.
#[path = "party_support/live_rolls.rs"]
pub mod live_rolls;
use crate::auth::{Login, Session};
use crate::state_context::StateContext;
use reqwest::{
    blocking::{Client, Response},
    redirect::Policy,
};
use serde::Deserialize;
use serde_json::Value;
use splat::character::{CampaignCopyError, EntitySnapshot, campaign_package::Destinations, now};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;
const MAX_RESPONSE: u64 = 16 * 1024 * 1024;
const INTERVAL: Duration = Duration::from_secs(15);
/// The longest any sheet goes without a read, even if the stream reports nothing.
const SAFETY_READ: Duration = Duration::from_secs(60);
/// D&D Beyond can announce a change before its computed sheet has it, so a changed sheet is
/// read this many times.
const READS_OF_A_CHANGE: u8 = 2;
const PORTRAIT_HOSTS: &[&str] = &["www.dndbeyond.com", "media.dndbeyond.com"];
const PORTRAIT_RETRY: Duration = Duration::from_secs(60 * 60);
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    #[serde(deserialize_with = "crate::dndbeyond::campaign_id")]
    pub id: String,
    pub name: String,
    pub level: Option<u64>,
}
#[derive(Debug)]
pub struct Failure {
    pub message: String,
    pub retry_after: Duration,
}
impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self {
            message,
            retry_after: Duration::from_secs(60),
        }
    }
}
impl From<&str> for Failure {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}
fn response(response: Response) -> Result<Vec<u8>, Failure> {
    let retry = response
        .headers()
        .get("Retry-After")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(60)
        .max(15);
    match response.status().as_u16() {
        200..=299 => {}
        401 | 403 => {
            return Err(
                "Access denied. Reconnect in Settings and check character sharing on D&D Beyond."
                    .into(),
            );
        }
        404 => return Err("The character or campaign is no longer available.".into()),
        429 => {
            return Err(Failure {
                message: "D&D Beyond is limiting requests. Updates will retry after a delay."
                    .into(),
                retry_after: Duration::from_secs(retry),
            });
        }
        _ => {
            return Err(
                "D&D Beyond could not complete the request. The local copy was kept.".into(),
            );
        }
    }
    let mut bytes = Vec::new();
    response
        .take(MAX_RESPONSE + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Failure::from("Could not read the D&D Beyond response."))?;
    if bytes.len() as u64 > MAX_RESPONSE {
        return Err("The D&D Beyond response is too large.".into());
    }
    Ok(bytes)
}
pub fn client() -> Result<Client, Failure> {
    Client::builder()
        .timeout(Duration::from_secs(20))
        .redirect(Policy::none())
        .user_agent("Splat/0.1")
        .build()
        .map_err(|_| "Could not start the D&D Beyond client.".into())
}
fn get(client: &Client, session: &Session, url: &str, website: bool) -> Result<Vec<u8>, Failure> {
    let request = client.get(url).header("Accept", "application/json");
    let request = if website {
        crate::auth::website_request(session, request)?
    } else {
        session.authorize(request)?
    };
    response(
        request
            .send()
            .map_err(|_| Failure::from("Could not reach D&D Beyond. The local copy was kept."))?,
    )
}
/// The address to download a portrait from. Sheet data names the address, so only D&D
/// Beyond's own hosts are accepted. The request carries no session.
fn portrait_request(url: &str) -> Option<String> {
    let mut url = reqwest::Url::parse(url).ok()?;
    let trusted = url.scheme() == "https"
        && url
            .host_str()
            .is_some_and(|host| PORTRAIT_HOSTS.contains(&host));
    trusted.then(|| {
        url.set_query(Some("width=512&height=512&fit=crop&quality=90"));
        url.into()
    })
}
/// Download a character's portrait if the cache does not have it yet. After a failure, the
/// same address waits before another attempt. Returns false while it waits, as nothing changed.
fn store_portrait(
    client: &Client,
    gate: &Mutex<Gate>,
    failures: &Mutex<BTreeMap<String, Instant>>,
    local: Uuid,
    record: &EntitySnapshot,
) -> Result<bool, String> {
    let Some(url) = record.portrait_url() else {
        return Ok(true);
    };
    let (remote, id) = (&record.source.campaign_id, &record.source.character_id);
    let cache = crate::hermetic::character_cache()?;
    if cache.portrait_path(local, remote, id, url)?.exists() {
        return Ok(true);
    }
    let waiting = failures
        .lock()
        .ok()
        .and_then(|failures| failures.get(url).copied())
        .is_some_and(|failed| failed.elapsed() < PORTRAIT_RETRY);
    if waiting {
        return Ok(false);
    }
    let failed = || {
        if let Ok(mut failures) = failures.lock() {
            failures.insert(url.to_owned(), Instant::now());
        }
        format!(
            "No portrait saved for {}. The download failed.",
            record.definition.splat_name
        )
    };
    let request = portrait_request(url).ok_or_else(failed)?;
    let bytes = client
        .get(request)
        .send()
        .map_err(|_| failed())
        .and_then(|reply| response(reply).map_err(|_| failed()))?;
    // A slow download must not write into a campaign the DM has left.
    if let Ok(active) = gate.lock()
        && active.open
    {
        cache
            .save_portrait(local, remote, id, url, &bytes)
            .map_err(|_| failed())?;
    }
    Ok(true)
}
/// Where the cached portrait of a character is, when it has one. No file-system call: a
/// view draws it each frame, and `kit::portrait` shows the initial while no file is there.
pub fn portrait_path(local: Uuid, record: &EntitySnapshot) -> Option<std::path::PathBuf> {
    let source = &record.source;
    crate::hermetic::character_cache()
        .and_then(|cache| {
            cache.portrait_path(
                local,
                &source.campaign_id,
                &source.character_id,
                record.portrait_url().ok_or("No portrait.")?,
            )
        })
        .ok()
}
pub fn roster(bytes: &[u8]) -> Result<Vec<Member>, Failure> {
    #[derive(Deserialize)]
    struct Envelope {
        status: String,
        data: Vec<Member>,
    }
    let v: Envelope = serde_json::from_slice(bytes)
        .map_err(|_| Failure::from("Unexpected D&D Beyond party response."))?;
    let mut ids = std::collections::HashSet::new();
    if v.status != "success"
        || v.data.len() > 100
        || v.data
            .iter()
            .any(|m| m.name.trim().is_empty() || !ids.insert(&m.id))
    {
        return Err("Invalid D&D Beyond party list.".into());
    }
    Ok(v.data)
}
fn computed(bytes: &[u8], id: &str) -> Result<Value, Failure> {
    let v: Value = serde_json::from_slice(bytes)
        .map_err(|_| Failure::from("Unexpected computed-character response."))?;
    let found = v["foundCharacters"]
        .as_array()
        .ok_or("D&D Beyond omitted computed characters.")?;
    let matches = found
        .iter()
        .filter(|v| v["characterId"].as_u64().map(|n| n.to_string()).as_deref() == Some(id))
        .collect::<Vec<_>>();
    if matches.len() == 1 {
        return Ok(matches[0].clone());
    }
    if splat::character::list(&v["queuedIds"])
        .iter()
        .any(|v| v.as_u64().map(|n| n.to_string()).as_deref() == Some(id))
    {
        return Err(Failure {
            message:
                "D&D Beyond is preparing the computed sheet. Keeping the local copy and retrying."
                    .into(),
            retry_after: INTERVAL,
        });
    }
    Err("D&D Beyond did not return this computed character. Check access and refresh.".into())
}
pub fn fetch_roster(
    client: &Client,
    session: &Session,
    campaign: &str,
) -> Result<Vec<Member>, Failure> {
    roster(&get(
        client,
        session,
        &format!("https://www.dndbeyond.com/api/campaign/characters/{campaign}"),
        true,
    )?)
}

pub fn fetch(
    client: &Client,
    session: &Session,
    id: &str,
    campaign: &str,
) -> Result<EntitySnapshot, Failure> {
    if id.parse::<u64>().ok().is_none_or(|n| n == 0) || !id.bytes().all(|b| b.is_ascii_digit()) {
        return Err("Invalid character ID.".into());
    }
    let raw: Value = serde_json::from_slice(&get(
        client,
        session,
        &format!("https://character-service.dndbeyond.com/character/v5/character/{id}"),
        false,
    )?)
    .map_err(|_| Failure::from("Unexpected character response."))?;
    if raw["success"] != true {
        return Err("D&D Beyond could not read this character.".into());
    }
    let raw_time = now();
    // SCDS uses POST for a read query. This endpoint cannot edit a character.
    let bytes=response(session.authorize(client.post("https://character-service-scds.dndbeyond.com/v2/characters"))?.json(&serde_json::json!({"characterIds":[id.parse::<u64>().map_err(|_|Failure::from("Invalid ID."))?]})).send().map_err(|_|Failure::from("Could not reach computed-character service."))?)?;
    Ok(EntitySnapshot::from_beyond(
        raw["data"].clone(),
        computed(&bytes, id)?,
        campaign,
        id,
        raw_time,
        now(),
    )?)
}
#[derive(Clone, PartialEq)]
struct Scope {
    epoch: Option<u64>,
    local: Uuid,
    remote: String,
    path: std::path::PathBuf,
}
enum Event {
    Cache(Result<Vec<EntitySnapshot>, String>),
    Roster(Result<Vec<Member>, Failure>),
    Sheet(String, Box<Result<EntitySnapshot, Failure>>),
    /// A newer sheet arrived before the requested replacement had written anything.
    RetryReplacement(String),
    Published(String, Publication),
    Stored(Stored, Result<(), String>),
}
/// What a local storage warning is about. The next success for the same thing clears it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stored {
    SavedSheets,
    Roster,
    Sheet(String),
    CampaignCopy(String),
    Portrait(String),
    /// The note that says which computer saves the sheets. See `sheet_writer`.
    Writer,
}
/// Where a campaign's new definitions go. Settings that cannot be read list no packages, so
/// new definitions go to the campaign package.
fn destinations(path: &std::path::Path) -> Destinations {
    let modules = crate::persistence::Store::user()
        .and_then(|mut store| store.load())
        .map(|data| data.modules)
        .unwrap_or_default();
    crate::content_workspace::destinations(path, &modules)
}
/// A manual refresh may publish on any computer. Only a reviewed replacement
/// may archive local edits. Reading a cached character never writes it back.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SheetRead {
    Cached,
    Automatic,
    Refresh,
    Replace,
}

#[derive(Default)]
struct Publication {
    cache: Option<Result<(), String>>,
    turn: Option<crate::sheet_writer::Turn>,
    copy: Option<Result<Vec<PathBuf>, CampaignCopyError>>,
}

impl Scope {
    /// The same policy applies on the roster worker and to a confirmed combat
    /// or rest read. Check the writer immediately before each automatic write.
    fn publish(
        &self,
        record: &EntitySnapshot,
        read: SheetRead,
        routes: &mut Option<Destinations>,
    ) -> Publication {
        use crate::sheet_writer::{self, Turn};
        let mut report = Publication::default();
        if read != SheetRead::Cached {
            report.cache = Some(
                crate::hermetic::character_cache()
                    .and_then(|cache| cache.save(self.local, record))
                    .map(|_| ()),
            );
        }
        let automatic = matches!(read, SheetRead::Automatic | SheetRead::Cached);
        if automatic {
            let (device, name) = crate::hermetic::device();
            report.turn = Some(sheet_writer::take(
                &self.path,
                device,
                &name,
                crate::hermetic::now(),
            ));
            if report.turn != Some(Turn::Mine) {
                return report;
            }
        }
        let routes = routes.get_or_insert_with(|| destinations(&self.path));
        let result = if read == SheetRead::Replace {
            record.overwrite_campaign_copy_to(&self.path, routes)
        } else {
            record
                .save_campaign_copy_to(&self.path, routes)
                .map(|_| Vec::new())
        };
        // Local edits need the DM's decision. A failed write lets a different
        // computer take over.
        if automatic && matches!(result, Err(CampaignCopyError::Failed(_))) {
            let (device, _) = crate::hermetic::device();
            sheet_writer::release(&self.path, device, crate::hermetic::now());
        }
        report.copy = Some(result);
        report
    }
}

fn cached_records(scope: &Scope, tx: &mpsc::Sender<Event>) -> Result<Vec<EntitySnapshot>, String> {
    crate::hermetic::character_cache()?.load_with(scope.local, &scope.remote, |id, error| {
        let _ = tx.send(Event::Stored(Stored::Sheet(id.to_owned()), Err(error)));
        Ok(())
    })
}
/// Saves the campaign copies of cached sheets, each only while this computer has the turn.
/// A claim that has not settled asks for the saves again later.
fn save_cached<'a>(
    records: impl IntoIterator<Item = &'a EntitySnapshot>,
    scope: &Scope,
    gate: &Arc<Mutex<Gate>>,
    tx: &mpsc::Sender<Event>,
) {
    // One reading of the packages serves the whole party; it took about a quarter of each save.
    let mut destinations = None;
    for record in records {
        // Hold the gate through the save, so a campaign switch cannot meet a save halfway.
        let Ok(active) = gate.lock() else {
            break;
        };
        if !active.open {
            break;
        }
        if active.superseded.contains(&record.source.character_id) {
            continue;
        }
        let report = scope.publish(record, SheetRead::Cached, &mut destinations);
        let waiting = report.copy.is_none();
        let _ = tx.send(Event::Published(record.source.character_id.clone(), report));
        if waiting {
            break;
        }
        drop(active);
    }
}
/// A sheet note moved aside when a force read replaced the DM's edits in it: its kept result,
/// `<name>’s sheet now matches D&D Beyond. Your edited version is kept.`
pub struct Archived {
    /// Where the edited version is kept now.
    pub path: std::sync::Arc<std::path::Path>,
    /// The character whose sheet it was.
    pub owner: String,
}

/// The archive a result is about: one result per moved-aside note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchivedSheet(PathBuf);

crate::design::results::result_scope!(ArchivedSheet, ());

impl crate::design::results::Kept for Archived {
    type Owner = ArchivedSheet;
    const ENDS: crate::design::results::Ends = crate::design::results::Ends {
        owner_changed: crate::design::results::OwnerChanged::Stays,
        // The note stays where it was moved; a later read does not end what it says.
        disk_changed: crate::design::results::DiskChanged::Stays,
        // Its close icon uses it up.
        press: crate::design::results::Press::Use,
    };
    fn owner(&self) -> ArchivedSheet {
        ArchivedSheet(self.path.to_path_buf())
    }
}

/// The lock covers a save. Closing it retires the whole campaign. Within
/// the one running batch, a newer sheet read retires only that character.
#[derive(Default)]
pub(crate) struct Gate {
    pub(crate) open: bool,
    superseded: BTreeSet<String>,
}
impl Gate {
    fn superseded_read(&self, id: &str, forced: bool, tx: &mpsc::Sender<Event>) -> bool {
        if !self.superseded.contains(id) {
            return false;
        }
        if forced {
            let _ = tx.send(Event::RetryReplacement(id.to_owned()));
        }
        true
    }

    pub(crate) fn opened() -> Self {
        Self {
            open: true,
            ..Self::default()
        }
    }
}

enum ReadSheets {
    Automatic {
        full: bool,
    },
    /// The DM's request saves on this computer regardless of the automatic writer.
    ByHand,
}

#[derive(Default)]
pub struct Reader {
    pub inventory: crate::inventory::Inventory,
    portrait_failures: Arc<Mutex<BTreeMap<String, Instant>>>,
    scope: Option<Scope>,
    pending: Option<Receiver<Event>>,
    #[cfg(any(test, feature = "test-support"))]
    held_roster: std::sync::Weak<()>,
    pub(crate) gate: Arc<Mutex<Gate>>,
    pub members: Vec<Member>,
    pub sheets: BTreeMap<String, Arc<EntitySnapshot>>,
    pub errors: BTreeMap<String, String>,
    pub error: Option<String>,
    pub warnings: BTreeMap<Stored, String>,
    /// Characters whose campaign notes have local edits, each with the note that stopped its save.
    /// Each path has a new revision when it moves or the reader changes.
    pub conflicts: BTreeMap<String, crate::design::memo::Revised<PathBuf>>,
    /// Archives that hold edits a force read replaced: one kept result each, with the order of
    /// the read that made it. Each stays until its close icon.
    pub archived: crate::design::Results<ArchivedSheet, Archived>,
    /// Characters whose next read replaces those edits. The DM asked for this.
    force: BTreeSet<String>,
    /// The characters that the running read replaces edits for.
    forcing: BTreeSet<String>,
    pub selected: Option<String>,
    /// The campaign's saved choice. A partial offline cache can omit a member.
    preferred: Option<String>,
    /// Advances at each change of the members or their sheets (`Reader::glances_changed`), so
    /// what is worked out from them (the DM screen's party tile) is kept until they change.
    pub revision: crate::design::memo::Revised<u64>,
    pub loaded: bool,
    pub online_ids: std::collections::BTreeSet<String>,
    stream: Option<crate::party_stream::Stream>,
    pub connection: live_rolls::Connection,
    pub rolls: live_rolls::History,
    reconnect_at: Option<Instant>,
    stream_failures: u32,
    refresh_requested: bool,
    /// The Party page shows. With the stream down, only then is a 15-second read worth its cost.
    pub on_page: bool,
    /// Members the stream says changed, each with the reads still owed.
    changed: BTreeMap<String, u8>,
    followup: Option<Instant>,
    last_check: Option<Instant>,
    cooldown: Option<Instant>,
    next: Option<Instant>,
    last_roster: Option<Instant>,
    backoff: u32,
    cache_loaded: bool,
    /// The computer that saves the sheets from automatic reads, when it is not this one.
    pub writer_elsewhere: Option<String>,
    /// When to save the cached sheets again, after a new claim settles.
    cache_saves_at: Option<Instant>,
}
impl Drop for Reader {
    fn drop(&mut self) {
        if let Ok(mut gate) = self.gate.lock() {
            gate.open = false;
        }
    }
}
impl Reader {
    pub(crate) fn sync(
        &mut self,
        ctx: &StateContext,
        login: Option<&Login>,
        campaign: Option<(Uuid, String, std::path::PathBuf)>,
        preferred: Option<&str>,
        visible: bool,
    ) {
        let scope = campaign.map(|(local, remote, path)| Scope {
            epoch: login.map(Login::epoch),
            local,
            remote,
            path,
        });
        if scope != self.scope {
            // Assignment drops the old reader and closes its gate before loading.
            let mut next = Self::default();
            next.scope = scope;
            next.preferred = preferred.map(str::to_owned);
            next.gate = Arc::new(Mutex::new(Gate::opened()));
            *self = next;
            self.load_cache(ctx);
        }
        self.on_page = visible;
        self.tick(login.and_then(Login::session), ctx);
    }
    /// A live read from any source can establish permission to edit the inventory.
    fn accept_live(&mut self, record: Arc<EntitySnapshot>) {
        let id = record.source.character_id.clone();
        self.errors.remove(&id);
        if let Some(row) = self.members.iter_mut().find(|m| m.id == id) {
            *row = member(&record);
        }
        self.online_ids.insert(id.clone());
        self.sheets.insert(id, record);
        self.glances_changed();
    }

    pub fn local_scope(&self) -> Option<Uuid> {
        self.scope.as_ref().map(|s| s.local)
    }
    pub fn sheet(&self, id: &str) -> Option<&EntitySnapshot> {
        self.sheets.get(id).map(|sheet| &**sheet)
    }

    pub(crate) fn remote_campaign(&self) -> Option<&str> {
        self.scope.as_ref().map(|scope| scope.remote.as_str())
    }

    pub fn campaign_path(&self) -> Option<&std::path::Path> {
        self.scope.as_ref().map(|s| s.path.as_path())
    }
    pub(crate) fn supersede(&mut self, id: &str) -> bool {
        self.pending.is_some()
            && self
                .gate
                .lock()
                .is_ok_and(|mut gate| gate.superseded.insert(id.to_owned()))
    }

    fn superseded(&self, id: &str) -> bool {
        self.gate
            .lock()
            .is_ok_and(|gate| gate.superseded.contains(id))
    }

    pub fn connection(&self) -> Option<(u64, &str)> {
        let scope = self.scope.as_ref()?;
        Some((scope.epoch?, &scope.remote))
    }

    pub fn loading(&self) -> bool {
        self.pending.is_some()
    }
    /// Every manual read observes the same limit as the background reader.
    pub fn refresh_wait(&self) -> Option<String> {
        if self.loading() {
            return Some("Already refreshing.".into());
        }
        let remaining = self.cooldown?.checked_duration_since(Instant::now())?;
        Some(format!(
            "Retry in {}\u{a0}s.",
            remaining.as_millis().div_ceil(1000).max(1)
        ))
    }
    /// Block until the read in flight has sent all it has (its thread ends, never a clock),
    /// and hand its events to the next `poll`, which takes them as it takes any. A test's wait.
    #[cfg(any(test, feature = "test-support"))]
    pub fn wait_for_load(&mut self) {
        if let Some(rx) = self.pending.take() {
            let (tx, ready) = mpsc::channel();
            for event in rx.iter() {
                let _ = tx.send(event);
            }
            self.pending = Some(ready);
        }
    }
    /// Deliver a roster refresh through the same event as the online reader.
    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_roster(&mut self, members: Vec<Member>) {
        assert!(self.pending.is_none());
        let (tx, rx) = mpsc::channel();
        tx.send(Event::Roster(Ok(members))).unwrap();
        self.pending = Some(rx);
    }
    /// Hold a refresh until the test delivers the roster reply.
    #[cfg(any(test, feature = "test-support"))]
    pub fn hold_roster(&mut self) -> impl FnOnce(Result<Vec<Member>, Failure>) + use<> {
        assert!(!self.loading());
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let held = Arc::new(());
        self.held_roster = Arc::downgrade(&held);
        move |reply| {
            tx.send(Event::Roster(reply)).unwrap();
            drop(held);
        }
    }
    /// The test harness must not wait for a reply that the test still holds.
    #[cfg(any(test, feature = "test-support"))]
    pub fn loading_in_background(&self) -> bool {
        self.loading() && self.held_roster.strong_count() == 0
    }
    fn load_cache(&mut self, ctx: &StateContext) {
        let Some(scope) = self.scope.clone() else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let ctx = ctx.waker();
        let gate = self.gate.clone();
        thread::spawn(move || {
            let result = cached_records(&scope, &tx);
            if let Ok(records) = &result {
                save_cached(records, &scope, &gate, &tx);
            }
            let _ = tx.send(Event::Cache(result));
            ctx.request_repaint();
        });
    }
    /// Saves the cached sheets again, after this computer's claim has settled. It works without
    /// a session, so a DM who starts offline still gets the copies.
    fn save_cached_later(&mut self, ctx: &StateContext) {
        let Some(scope) = self.scope.clone() else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let ctx = ctx.waker();
        let gate = self.gate.clone();
        // Retry the accepted sheets. An older disk cache can outlive a failed save.
        let sheets = self.sheets.clone();
        thread::spawn(move || {
            save_cached(sheets.values().map(Arc::as_ref), &scope, &gate, &tx);
            ctx.request_repaint();
        });
    }
    fn tick(&mut self, session: Option<Session>, ctx: &StateContext) {
        self.poll();
        // An idle app draws no frames, so ask for one when the cached saves are due.
        if let Some(due) = self.cache_saves_at {
            ctx.request_repaint_after(
                due.saturating_duration_since(Instant::now())
                    .max(Duration::from_millis(250)),
            );
        }
        if self.pending.is_none() && self.cache_saves_at.is_some_and(|t| t <= Instant::now()) {
            self.cache_saves_at = None;
            self.save_cached_later(ctx);
            return;
        }
        if !self.cache_loaded && self.pending.is_none() {
            self.load_cache(ctx);
            return;
        }
        if let Some(session) = session.as_ref() {
            if self.stream.is_none()
                && !session.needs_refresh()
                && self.reconnect_at.is_none_or(|t| t <= Instant::now())
                && let Some(scope) = &self.scope
            {
                self.stream = Some(crate::party_stream::Stream::start(
                    session.clone(),
                    scope.remote.clone(),
                    ctx,
                ));
            }
            let events: Vec<_> = self
                .stream
                .as_ref()
                .map_or_else(Vec::new, |stream| stream.rx.try_iter().collect());
            for event in events {
                self.receive(event);
            }
            self.tick_inventory(session, ctx);
        }
        if self.followup.is_some_and(|t| t <= Instant::now()) {
            self.followup = None;
            self.refresh_requested = true;
            self.next = None;
        }
        if !self.wants_refresh(Instant::now()) {
            return;
        }
        if let Some(session) = session {
            // Each check can come an interval late, and every sheet is still read each minute.
            let roster = self
                .last_roster
                .is_none_or(|t| t.elapsed() + INTERVAL >= SAFETY_READ);
            self.refresh(session, ctx, roster);
        }
    }
    /// The stream says a sheet changed. `*` means it could be any of them. Any member's change
    /// is read, because a page other than Party may be showing that member.
    fn note_change(&mut self, id: &str) {
        let everyone = id == "*";
        if everyone {
            self.inventory.invalidate();
        }

        if everyone || self.members.iter().any(|m| m.id == id) {
            for member in &self.members {
                if everyone || member.id == id {
                    self.changed.insert(member.id.clone(), READS_OF_A_CHANGE);
                }
            }
            self.refresh_requested = true;
            self.next = Some(Instant::now() + Duration::from_millis(750));
            self.followup = Some(Instant::now() + Duration::from_secs(5));
        } else {
            self.last_roster = None;
            self.refresh_requested = true;
            self.next = None;
        }
    }
    /// The members to read for a change, with one read fewer owed for each.
    fn take_changed(&mut self) -> Vec<String> {
        let changed = self.changed.keys().cloned().collect();
        self.changed.retain(|_, owed| {
            *owed -= 1;
            *owed > 0
        });
        changed
    }
    fn wants_refresh(&self, now: Instant) -> bool {
        let safety_due = self
            .last_check
            .is_none_or(|t| now.duration_since(t) >= SAFETY_READ);
        self.pending.is_none()
            && self.cooldown.is_none_or(|t| t <= now)
            && self.next.is_none_or(|t| t <= now)
            && (self.refresh_requested || (!self.stream_open() && self.on_page) || safety_due)
    }
    pub fn refresh(&mut self, session: Session, ctx: &StateContext, full: bool) {
        self.read_sheets(session, ctx, ReadSheets::Automatic { full });
    }

    fn read_sheets(&mut self, session: Session, ctx: &StateContext, how: ReadSheets) {
        if self.refresh_wait().is_some() || self.connection().map(|c| c.0) != Some(session.epoch())
        {
            return;
        }
        // Test builds have no route to D&D Beyond. A signed-in test keeps its saved sheets.
        if cfg!(any(test, feature = "test-support")) {
            self.refresh_requested = false;
            self.last_check = Some(Instant::now());
            self.next = Some(Instant::now() + INTERVAL);
            for id in std::mem::take(&mut self.force) {
                if let Some(record) = self.sheet(&id).cloned()
                    && let Some(scope) = &self.scope
                {
                    let report = scope.publish(&record, SheetRead::Replace, &mut None);
                    self.published(id, report);
                }
            }
            return;
        }
        let Some(scope) = self.scope.clone() else {
            return;
        };
        let selected = self.selected.clone();
        let full = selected.is_none() || !matches!(how, ReadSheets::Automatic { full: false });
        let by_hand = matches!(how, ReadSheets::ByHand);
        let changed = self.take_changed();
        let force = std::mem::take(&mut self.force);
        self.forcing = force.clone();
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.refresh_requested = false;
        self.last_check = Some(Instant::now());
        self.next = Some(Instant::now() + INTERVAL);
        let ctx = ctx.waker();
        let gate = self.gate.clone();
        let failures = self.portrait_failures.clone();
        thread::spawn(move || {
            let run = || -> Result<(), Failure> {
                let client = client()?;
                let members = if full {
                    let members = fetch_roster(&client, &session, &scope.remote)?;
                    if tx.send(Event::Roster(Ok(members.clone()))).is_err() {
                        return Ok(());
                    }
                    ctx.request_repaint();
                    // The authoritative roster prevents removed members from returning offline.
                    if let Ok(active) = gate.lock()
                        && active.open
                    {
                        let saved = crate::hermetic::character_cache().and_then(|c| {
                            c.save_roster(
                                scope.local,
                                &scope.remote,
                                &members.iter().map(|m| m.id.clone()).collect::<Vec<_>>(),
                            )
                        });
                        let _ = tx.send(Event::Stored(Stored::Roster, saved));
                    }
                    members.into_iter().map(|m| m.id).collect::<Vec<_>>()
                } else {
                    force
                        .iter()
                        .cloned()
                        .chain(changed)
                        .chain(selected)
                        .collect::<BTreeSet<_>>()
                        .into_iter()
                        .collect()
                };
                let mut portraits = Vec::new();
                for id in members {
                    if gate.lock().map_or(true, |active| !active.open) {
                        break;
                    }
                    let result = fetch(&client, &session, &id, &scope.remote);
                    let failure = result
                        .as_ref()
                        .err()
                        .is_some_and(|e| e.message.contains("limiting requests"));
                    if let Ok(active) = gate.lock() {
                        if !active.open {
                            break;
                        }
                        // Keep the check and both saves together. A correction
                        // arriving during this write publishes after it.
                        let forced = force.contains(&id);
                        if active.superseded_read(&id, forced, &tx) {
                            continue;
                        }
                        if let Ok(record) = &result {
                            let read = if forced {
                                SheetRead::Replace
                            } else if by_hand {
                                SheetRead::Refresh
                            } else {
                                SheetRead::Automatic
                            };
                            let report = scope.publish(record, read, &mut None);
                            let _ = tx.send(Event::Published(id.clone(), report));
                        }
                    }
                    if let Ok(record) = &result
                        && record.portrait_url().is_some()
                    {
                        portraits.push(record.clone());
                    }
                    if tx.send(Event::Sheet(id, Box::new(result))).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                    if failure {
                        break;
                    } // Do not hammer an unavailable or rate-limited service.
                }
                // After the sheets, so that a slow image never holds a sheet back.
                for record in portraits {
                    if gate.lock().map_or(true, |active| !active.open) {
                        break;
                    }
                    let stored = store_portrait(&client, &gate, &failures, scope.local, &record);
                    if let Some(result) =
                        stored.map_or_else(|e| Some(Err(e)), |done| done.then_some(Ok(())))
                    {
                        let what = Stored::Portrait(record.source.character_id.clone());
                        let _ = tx.send(Event::Stored(what, result));
                    }
                    ctx.request_repaint();
                }
                Ok(())
            };
            if let Err(e) = run() {
                let _ = tx.send(Event::Roster(Err(e)));
                ctx.request_repaint();
            }
        });
    }
    // The batch owns membership and order. A sheet read since the batch
    // started owns its row, even if the roster itself arrived late.
    fn install_members(&mut self, mut members: Vec<Member>) {
        if let Ok(gate) = self.gate.lock() {
            for row in &mut members {
                if gate.superseded.contains(&row.id)
                    && let Some(sheet) = self.sheet(&row.id)
                {
                    *row = member(sheet);
                }
            }
        }
        self.members = members;
        self.select_available();
    }

    fn poll(&mut self) {
        while let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(Event::Cache(result)) => {
                    self.glances_changed();
                    self.cache_loaded = true;
                    self.refresh_requested = true;
                    self.next = None;
                    match result {
                        Ok(records) => {
                            let mut members = Vec::with_capacity(records.len());
                            for sheet in records {
                                let row = member(&sheet);
                                self.sheets
                                    .entry(row.id.clone())
                                    .or_insert_with(|| Arc::new(sheet));
                                members.push(row);
                            }
                            self.install_members(members);
                        }
                        Err(e) => self.stored(Stored::SavedSheets, Err(e)),
                    }
                }
                Ok(Event::Roster(Ok(members))) => {
                    self.error = None;
                    self.glances_changed();
                    self.sheets
                        .retain(|id, _| members.iter().any(|m| &m.id == id));
                    self.errors
                        .retain(|id, _| members.iter().any(|m| &m.id == id));
                    self.online_ids
                        .retain(|id| members.iter().any(|m| &m.id == id));
                    self.conflicts
                        .retain(|id, _| members.iter().any(|m| &m.id == id));
                    self.warnings.retain(|what, _| match what {
                        Stored::Sheet(id) | Stored::CampaignCopy(id) | Stored::Portrait(id) => {
                            members.iter().any(|m| &m.id == id)
                        }
                        Stored::SavedSheets | Stored::Roster | Stored::Writer => true,
                    });
                    self.install_members(members);
                    self.preferred = None;
                    self.loaded = true;
                    self.last_roster = Some(Instant::now());
                }
                Ok(Event::Roster(Err(e))) => {
                    self.next = Some(
                        Instant::now()
                            + e.retry_after
                                .max(Duration::from_secs(15 * 2u64.pow(self.backoff.min(5)))),
                    );
                    self.backoff = self.backoff.saturating_add(1);
                    self.cooldown = self.next;
                    self.error = Some(e.message);
                    self.loaded = true;
                }
                Ok(Event::RetryReplacement(id)) => self.force_read_character(&id),
                Ok(Event::Sheet(id, _)) if self.superseded(&id) => {}
                Ok(Event::Sheet(id, result)) => match *result {
                    Ok(record) => {
                        self.accept_live(Arc::new(record));
                        self.backoff = 0;
                    }
                    Err(e) => {
                        self.next = Some(
                            Instant::now()
                                + e.retry_after
                                    .max(Duration::from_secs(15 * 2u64.pow(self.backoff.min(5)))),
                        );
                        self.backoff = self.backoff.saturating_add(1);
                        self.cooldown = self.next;
                        self.errors.insert(id, e.message);
                    }
                },
                Ok(Event::Published(id, report)) => self.published(id, report),
                Ok(Event::Stored(what, result)) => {
                    // A portrait saved now shows in what is worked out from the sheets.
                    if matches!(what, Stored::Portrait(_)) && result.is_ok() {
                        self.glances_changed();
                    }
                    self.stored(what, result)
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending = None;
                    if let Ok(mut gate) = self.gate.lock() {
                        gate.superseded.clear();
                    }
                    self.forcing.clear();
                    if !self.refresh_requested && self.next.is_none_or(|t| t < Instant::now()) {
                        self.next = Some(Instant::now() + INTERVAL);
                    }
                }
            }
        }
    }
    /// The members or a sheet changed: what is worked out from them is old.
    pub fn glances_changed(&mut self) {
        self.revision.revise(|changes| {
            *changes += 1;
            crate::design::memo::Changed::Yes
        });
    }

    pub fn stored(&mut self, what: Stored, result: Result<(), String>) {
        match result {
            Ok(()) => {
                self.warnings.remove(&what);
            }
            Err(message) => {
                self.warnings.insert(what, message);
            }
        }
    }
    /// The DM asked to read the party now. This read saves the sheets on this computer, even when
    /// another computer saves the automatic reads.
    pub fn refresh_by_hand(&mut self, session: Session, ctx: &StateContext) {
        if self.refresh_wait().is_some() {
            return;
        }
        self.inventory.invalidate();
        self.read_sheets(session, ctx, ReadSheets::ByHand);
    }
    /// A confirmed read outside the roster worker supersedes this character
    /// in its batch. If the worker already wrote, restore both copies too.
    pub(crate) fn take_read(&mut self, record: Arc<EntitySnapshot>) {
        let id = &record.source.character_id;
        if self
            .remote_campaign()
            .is_some_and(|remote| remote != record.source.campaign_id)
        {
            return;
        }
        // A dialog can delay a combat reply while another live read finishes.
        // Two reads within one second can still carry different corrections.
        if self.online_ids.contains(id)
            && self
                .sheet(id)
                .is_some_and(|current| current.source.raw_fetched_at > record.source.raw_fetched_at)
        {
            return;
        }
        let raced = self.supersede(id);
        if (raced
            || self
                .sheet(id)
                .is_none_or(|before| !before.same_sheet(&record)))
            && let Some(scope) = &self.scope
        {
            let report = scope.publish(&record, SheetRead::Automatic, &mut None);
            self.published(id.clone(), report);
        }
        self.accept_live(record);
    }

    fn published(&mut self, id: String, report: Publication) {
        if let Some(saved) = report.cache {
            self.stored(Stored::Sheet(id.clone()), saved);
        }
        if let Some(turn) = report.turn {
            if turn == crate::sheet_writer::Turn::Settling {
                self.cache_saves_at.get_or_insert_with(|| {
                    Instant::now() + Duration::from_secs(crate::sheet_writer::SETTLE + 1)
                });
            }
            self.note_turn(turn);
        }
        if let Some(copy) = report.copy {
            self.campaign_copy_saved(id, copy);
        }
    }
    /// Shows who saves the sheets, and a warning when the note stops every automatic save.
    fn note_turn(&mut self, turn: crate::sheet_writer::Turn) {
        use crate::sheet_writer::Turn;
        self.writer_elsewhere = match &turn {
            Turn::Elsewhere(name) => Some(name.clone()),
            Turn::Mine | Turn::Settling | Turn::Unavailable(_) => None,
        };
        match turn {
            Turn::Unavailable(message) => self.stored(Stored::Writer, Err(message)),
            _ => self.stored(Stored::Writer, Ok(())),
        }
    }
    /// A saved note clears its character's warnings, so moving a note aside clears them too.
    fn campaign_copy_saved(&mut self, id: String, result: Result<Vec<PathBuf>, CampaignCopyError>) {
        let what = Stored::CampaignCopy(id.clone());
        match result {
            Ok(archived) => {
                self.conflicts.remove(&id);
                for path in archived {
                    self.archived.record(Archived {
                        path: std::sync::Arc::from(path),
                        owner: id.clone(),
                    });
                }
                self.stored(what, Ok(()));
            }
            Err(CampaignCopyError::Conflict(path)) => {
                self.conflicts.entry(id).or_default().set(path);
                self.stored(what, Ok(()));
            }
            Err(CampaignCopyError::Failed(message)) => self.stored(what, Err(message)),
        }
    }
    /// A replacement belongs to this reader and the exact conflict it showed.
    /// A campaign or account change replaces the reader and all its conflicts.
    pub fn replace_conflict(&mut self, id: &str, shown: crate::design::memo::Revision) {
        if !self.force_waiting()
            && self
                .conflicts
                .get(id)
                .is_some_and(|path| path.revision() == shown)
        {
            self.force_read_character(id);
        }
    }
    /// Replace only the named character's edited notes, keeping the other drafts intact.
    fn force_read_character(&mut self, id: &str) {
        if self.conflicts.contains_key(id) {
            self.force.insert(id.to_owned());
            self.refresh_requested = true;
            self.next = None;
        }
    }
    /// For tests: the characters whose next read replaces their local edits.
    #[cfg(any(test, feature = "test-support"))]
    pub fn forced(&self) -> Vec<&str> {
        self.force.iter().map(String::as_str).collect()
    }
    /// For tests: the forced read has finished.
    #[cfg(any(test, feature = "test-support"))]
    pub fn end_forced_read(&mut self) {
        self.force.clear();
        self.forcing.clear();
    }
    pub fn force_waiting(&self) -> bool {
        !self.force.is_empty() || !self.forcing.is_empty()
    }
    pub fn member_name<'a>(&'a self, id: &'a str) -> &'a str {
        self.members
            .iter()
            .find(|m| m.id == id)
            .map_or(id, |m| m.name.as_str())
    }
    fn select_available(&mut self) {
        let contains = |id: &str| self.members.iter().any(|m| m.id == id);
        if self.preferred.as_deref().is_some_and(contains) {
            self.selected = self.preferred.take();
        } else if !self.selected.as_deref().is_some_and(contains) {
            self.selected = self.members.first().map(|m| m.id.clone());
        }
    }
    pub fn select(&mut self, id: String) {
        self.preferred = None;
        if self.selected.as_ref() != Some(&id) {
            self.selected = Some(id);
            self.next = None;
            self.refresh_requested = true;
        }
    }
}
fn member(record: &EntitySnapshot) -> Member {
    Member {
        id: record.source.character_id.clone(),
        name: record.definition.splat_name.clone(),
        level: Some(record.character.level),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portraits_come_only_from_dnd_beyond_over_https() {
        assert_eq!(
            portrait_request("https://www.dndbeyond.com/avatars/1/2/a.jpeg?width=150&height=150")
                .as_deref(),
            Some(
                "https://www.dndbeyond.com/avatars/1/2/a.jpeg?width=512&height=512&fit=crop&quality=90"
            )
        );
        for url in [
            "http://www.dndbeyond.com/avatars/a.jpeg",
            "https://www.dndbeyond.com.evil.example/a.jpeg",
            "https://example.com/a.jpeg",
            "file:///etc/passwd",
            "not a url",
        ] {
            assert_eq!(portrait_request(url), None, "{url}");
        }
    }
    #[test]
    fn roster_rejects_duplicate_and_invalid_ids() {
        assert!(
            roster(br#"{"status":"success","data":[]}"#)
                .unwrap()
                .is_empty()
        );
        assert!(
            roster(br#"{"status":"success","data":[{"id":1,"name":"A"},{"id":"1","name":"B"}]}"#)
                .is_err()
        );
        assert!(roster(br#"{"status":"success","data":[{"id":"../x","name":"A"}]}"#).is_err());
    }
    #[test]
    fn queued_and_missing_computed_sheets_are_errors_not_empty_characters() {
        assert!(
            computed(br#"{"foundCharacters":[],"queuedIds":[12]}"#, "12")
                .unwrap_err()
                .message
                .contains("preparing")
        );
        assert!(computed(br#"{"foundCharacters":[],"notFoundIds":[12]}"#, "12").is_err());
        assert!(computed(br#"{"foundCharacters":[{"characterId":13}]}"#, "12").is_err());
    }
    #[test]
    fn switching_campaign_closes_workers_and_discards_late_replies() {
        let mut reader = Reader::default();
        let ctx = StateContext::new();
        let id = Uuid::new_v4();
        reader.scope = Some(Scope {
            epoch: Some(1),
            local: id,
            remote: "12".into(),
            path: "/unused".into(),
        });
        reader.gate = Arc::new(Mutex::new(Gate::opened()));
        let gate = reader.gate.clone();
        let (tx, rx) = mpsc::channel();
        reader.pending = Some(rx);
        reader.sync(
            &ctx,
            Some(&Login::new(
                1,
                crate::auth::Credentials::for_test(INTERVAL, SAFETY_READ),
            )),
            Some((id, "13".into(), "/unused".into())),
            None,
            true,
        );
        assert!(!gate.lock().unwrap().open);
        assert!(
            tx.send(Event::Stored(Stored::Roster, Err("late".into())))
                .is_err()
        );
    }
    #[test]
    fn a_delayed_roll_cannot_cross_sign_ins_on_the_same_campaign() {
        use crate::auth::Credentials;
        use crate::party_stream::{Event, Roll};
        let mut reader = Reader::default();
        let ctx = StateContext::new();
        let local = Uuid::new_v4();
        let sync = |reader: &mut Reader, login: &Login| {
            reader.sync(
                &ctx,
                Some(login),
                Some((local, "12".into(), "/unused".into())),
                None,
                true,
            );
        };
        let open = |reader: &mut Reader, epoch| {
            let login = Login::new(epoch, Credentials::for_test(INTERVAL, SAFETY_READ));
            sync(reader, &login);
            reader.wait_for_load();
            sync(reader, &login);
            let (tx, rx) = mpsc::channel();
            reader.stream.as_mut().unwrap().rx = rx;
            (login, tx)
        };
        let roll = |who: &str| {
            Event::Roll(
                None,
                Roll {
                    private: false,
                    who: who.into(),
                    label: "Check".into(),
                    total: 12,
                    detail: String::new(),
                },
            )
        };
        let (mut a, old) = open(&mut reader, 1);
        let _ = old.send(roll("A"));
        sync(&mut reader, &a);
        let mut pinned = live_rolls::Reading::default();
        pinned.rows(&reader.rolls, false);

        reader.inventory.simulate(&["Rope"]);
        reader.inventory.visit(crate::inventory::Visit::Resume);
        sync(&mut reader, &a);
        sync(&mut reader, &a);
        let Some(crate::inventory::Change::Remove(rope, _)) = reader.inventory.row(0) else {
            panic!("expected a rope stack");
        };
        reader.inventory.review_stack(rope.clone(), &Ok(7));
        a.renew(Credentials::for_test(Duration::ZERO, Duration::ZERO));
        assert!(a.session().is_none());
        sync(&mut reader, &a);
        a.renew(Credentials::for_test(INTERVAL, SAFETY_READ));
        sync(&mut reader, &a);
        assert_eq!(
            reader.inventory.adjustment(),
            Some((&rope, 7)),
            "renewing the same login keeps the inventory visit"
        );
        drop(a);
        let (b, current) = open(&mut reader, 2);
        current.send(roll("B")).unwrap();
        sync(&mut reader, &b);
        let _ = old.send(roll("Late A"));
        sync(&mut reader, &b);
        let shown = pinned
            .rows(&reader.rolls, false)
            .iter()
            .map(|entry| &entry.report)
            .collect::<Vec<_>>();
        assert!(
            matches!(shown.as_slice(), [live_rolls::Report::Roll(r)] if r.who == "B"),
            "only B is on screen after A answers late: {shown:?}"
        );
    }

    #[test]
    fn an_older_roster_batch_cannot_replace_a_corrected_sheet() {
        use crate::test_support::sheets::HEROES;
        let mut party = crate::party::Party::default();
        let (tx, rx) = mpsc::channel();
        party.reader.pending = Some(rx);
        let a = HEROES[0].snapshot().unwrap();
        let b = HEROES[1].snapshot().unwrap();
        let other = b.definition.splat_name.clone();
        party.reader.members = vec![member(&a), member(&b)];
        let mut corrected = a.clone();
        corrected.definition.splat_name = "Corrected".into();
        party
            .reader
            .sheets
            .insert(a.source.character_id.clone(), Arc::new(a.clone()));
        party.take_read(corrected.clone());
        let old = member(&a);
        let cached = a.clone();
        for sheet in [a, b] {
            tx.send(Event::Sheet(
                sheet.source.character_id.clone(),
                Box::new(Ok(sheet)),
            ))
            .unwrap();
        }
        party.reader.poll();
        assert_eq!(
            [HEROES[0].id, HEROES[1].id].map(|id| (
                party.reader.member_name(id),
                party.sheet(id).unwrap().definition.splat_name.as_str()
            )),
            [("Corrected", "Corrected"), (other.as_str(), other.as_str())],
            "a delayed batch updates only the other sheet"
        );
        assert!(
            party.reader.online_ids.contains(HEROES[0].id),
            "a live correction counts for inventory access"
        );

        drop(tx);
        party.reader.poll();
        let (tx, rx) = mpsc::channel();
        party.reader.pending = Some(rx);
        party.take_read(corrected.clone());
        tx.send(Event::Roster(Ok(vec![old]))).unwrap();
        party.reader.poll();
        assert_eq!(
            (
                party.reader.member_name(HEROES[0].id),
                party.sheet(HEROES[1].id).is_some()
            ),
            ("Corrected", false),
            "a late roster updates membership but keeps the corrected row"
        );

        let mut loading = crate::party::Party::default();
        let (tx, rx) = mpsc::channel();
        loading.reader.pending = Some(rx);
        loading.take_read(corrected);
        tx.send(Event::Cache(Ok(vec![cached]))).unwrap();
        loading.reader.poll();
        assert_eq!(
            (
                loading.reader.member_name(HEROES[0].id),
                loading
                    .sheet(HEROES[0].id)
                    .unwrap()
                    .definition
                    .splat_name
                    .as_str()
            ),
            ("Corrected", "Corrected"),
            "a late cache keeps the corrected row and sheet"
        );
    }

    #[test]
    fn only_the_computer_with_the_turn_saves_automatic_reads() {
        let campaign = tempfile::tempdir().unwrap();
        let mut reader = Reader::default();
        let record = Arc::new(crate::test_support::sheets::sample_sheet());
        reader.scope = Some(Scope {
            epoch: Some(1),
            local: Uuid::new_v4(),
            remote: record.source.campaign_id.clone(),
            path: campaign.path().into(),
        });
        let saved = |root: &std::path::Path| {
            std::fs::read_dir(root.join("Characters/D&D Beyond")).map_or(0, |files| {
                files
                    .flatten()
                    .filter(|e| e.path().extension().is_some_and(|x| x == "md"))
                    .count()
            })
        };
        let id = record.source.character_id.clone();
        let now = crate::hermetic::now();
        let turn = |device: u128, name: &str| crate::sheet_writer::Holder {
            device: Uuid::from_u128(device),
            name: name.into(),
            since: now - 120,
            until: now + 300,
        };
        // Another computer holds the turn. An out-of-date answer that says this computer
        // saves does not count: the save asks the note.
        crate::sheet_writer::hold(campaign.path(), &turn(7, "Desk"));
        reader.writer_elsewhere = None;
        reader.take_read(record.clone());
        assert_eq!(saved(campaign.path()), 0);
        assert_eq!(reader.writer_elsewhere.as_deref(), Some("Desk"));
        assert!(reader.sheet(&id).unwrap().same_sheet(&record));
        // A manual refresh may publish even while Desk holds the turn.
        let scope = reader.scope.clone().unwrap();
        let report = scope.publish(&record, SheetRead::Refresh, &mut None);
        reader.published(id.clone(), report);
        assert_eq!(saved(campaign.path()), 1);
        let path = record.campaign_path(campaign.path());
        let first = std::fs::read_to_string(&path).unwrap();
        // With our turn, a new confirmation publishes. Never treat a local
        // edit as consent to replace, even on a manual refresh.
        let (device, _) = crate::hermetic::device();
        crate::sheet_writer::hold(campaign.path(), &turn(device.as_u128(), "This computer"));
        let mut source = record.source.clone();
        source.raw["removedHitPoints"] = 1.into();
        source.raw["temporaryHitPoints"] = 3.into();
        let confirmed = EntitySnapshot::from_beyond(
            source.raw,
            source.computed,
            &scope.remote,
            &id,
            source.raw_fetched_at + 1,
            source.fetched_at + 1,
        )
        .unwrap();
        reader.take_read(Arc::new(confirmed));
        let published = std::fs::read_to_string(&path).unwrap();
        assert_ne!(
            first, published,
            "the confirmed change must reach the campaign"
        );
        reader.take_read(record.clone());
        assert_eq!(
            reader.sheet(&id).unwrap().initial.temporary_hp,
            3,
            "a delayed reply cannot roll back the store"
        );
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            published,
            "or its published file"
        );
        let edited = format!("my own text\n{published}");
        assert!(matches!(
            splat_campaign::file_batch::write(&path, Some(published.as_bytes()), edited.as_bytes()),
            splat_campaign::file_batch::Written::Done(())
        ));
        reader.published(
            id.clone(),
            scope.publish(&record, SheetRead::Refresh, &mut None),
        );
        assert!(reader.conflicts.contains_key(&id));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), edited);
        assert_eq!(saved(campaign.path()), 1);
        assert_eq!(reader.writer_elsewhere, None);
    }
    #[test]
    fn cached_sheets_wait_for_a_new_claim_and_ask_to_be_saved_after_it() {
        let campaign = tempfile::tempdir().unwrap();
        let record = crate::test_support::sheets::sample_sheet();
        let gate = Arc::new(Mutex::new(Gate::opened()));
        let (tx, rx) = mpsc::channel();
        // No note yet: this computer claims the turn, and the claim has not settled.
        let scope = Scope {
            epoch: None,
            local: Uuid::new_v4(),
            remote: record.source.campaign_id.clone(),
            path: campaign.path().into(),
        };
        save_cached(std::slice::from_ref(&record), &scope, &gate, &tx);
        drop(tx);
        let mut reader = Reader::default();
        reader.pending = Some(rx);
        reader.poll();
        assert!(reader.cache_saves_at.is_some());
        assert!(!campaign.path().join("Characters/D&D Beyond").exists());
        assert!(campaign.path().join(crate::sheet_writer::FILE).exists());
        // The turn settles with no disk cache. The accepted sheet still publishes.
        let now = crate::hermetic::now();
        crate::sheet_writer::hold(
            campaign.path(),
            &crate::sheet_writer::Holder {
                device: crate::hermetic::device().0,
                name: "Here".into(),
                since: now - 120,
                until: now + 300,
            },
        );
        let path = record.campaign_path(campaign.path());
        reader.scope = Some(scope);
        reader.gate = gate;
        reader.accept_live(Arc::new(record));
        reader.cache_saves_at = Some(Instant::now());
        reader.tick(None, &StateContext::new());
        reader.wait_for_load();
        reader.poll();
        assert!(path.is_file());
    }
    #[test]
    fn a_closed_gate_stops_cached_saves_before_they_claim_or_write() {
        let campaign = tempfile::tempdir().unwrap();
        let record = crate::test_support::sheets::sample_sheet();
        let gate = Arc::new(Mutex::new(Gate::default()));
        let (tx, rx) = mpsc::channel();
        let scope = Scope {
            epoch: None,
            local: Uuid::new_v4(),
            remote: record.source.campaign_id.clone(),
            path: campaign.path().into(),
        };
        save_cached(std::slice::from_ref(&record), &scope, &gate, &tx);
        drop(tx);
        assert_eq!(rx.try_iter().count(), 0);
        assert!(!campaign.path().join(crate::sheet_writer::FILE).exists());
    }
    #[test]
    fn a_change_to_any_member_is_read_twice_whichever_is_selected() {
        let mut reader = Reader::default();
        let member = |id: &str| Member {
            id: id.into(),
            name: id.into(),
            level: None,
        };
        reader.members = vec![member("12"), member("13"), member("14")];
        reader.selected = Some("12".into());
        reader.note_change("13");
        assert!(reader.refresh_requested);
        assert_eq!(reader.take_changed(), ["13"]);
        assert_eq!(reader.take_changed(), ["13"]);
        assert!(reader.take_changed().is_empty());
        let ctx = StateContext::new();
        let session = Session::for_test(INTERVAL, SAFETY_READ);
        reader.scope = Some(Scope {
            epoch: Some(1),
            local: Uuid::new_v4(),
            remote: "12".into(),
            path: "/unused".into(),
        });
        reader.on_page = true;
        reader.inventory.simulate(&["Rope"]);
        reader.inventory.visit(crate::inventory::Visit::Resume);
        reader.tick_inventory(&session, &ctx);
        reader.tick_inventory(&session, &ctx);
        assert_eq!(reader.inventory.count(), Some(1));
        reader.inventory.simulate(&["Rope", "Chalk"]);
        reader.note_change("*");
        reader.tick_inventory(&session, &ctx);
        reader.tick_inventory(&session, &ctx);
        assert_eq!(
            reader.inventory.count(),
            Some(2),
            "item sharing refreshes the open inventory"
        );
        assert_eq!(reader.take_changed(), ["12", "13", "14"]);
        // Someone new: the roster is read, and no sheet is owed yet.
        reader.take_changed();
        reader.note_change("99");
        assert!(reader.take_changed().is_empty());
    }
    #[test]
    fn replacing_one_characters_sheet_keeps_the_other_characters_edits() {
        let mut reader = Reader::default();
        reader
            .conflicts
            .entry("12".into())
            .or_default()
            .set("/campaign/12.md".into());
        reader
            .conflicts
            .entry("13".into())
            .or_default()
            .set("/campaign/13.md".into());
        reader.force_read_character("12");
        reader.force_read_character("missing");
        assert_eq!(
            reader.force.iter().map(String::as_str).collect::<Vec<_>>(),
            ["12"]
        );
        assert!(reader.conflicts.contains_key("13"));

        reader.forcing = std::mem::take(&mut reader.force);
        reader.refresh_requested = false;
        let (tx, rx) = mpsc::channel();
        reader.pending = Some(rx);
        for id in ["12", "13"] {
            reader.supersede(id);
            reader
                .gate
                .lock()
                .unwrap()
                .superseded_read(id, reader.forcing.contains(id), &tx);
        }
        drop(tx);
        reader.poll();
        assert_eq!(
            reader.forced(),
            ["12"],
            "only the interrupted replacement needs a fresh read"
        );
        assert!(reader.wants_refresh(Instant::now()));
    }

    #[test]
    fn a_warning_stays_until_the_same_thing_saves_and_force_reads_at_once() {
        let mut reader = Reader::default();
        reader.connection = live_rolls::Connection::Live;
        reader.last_check = Some(Instant::now());
        let path = PathBuf::from("/campaign/note.md");
        reader.campaign_copy_saved("12".into(), Err(CampaignCopyError::Conflict(path.clone())));
        reader.campaign_copy_saved(
            "13".into(),
            Err(CampaignCopyError::Failed("Disk full".into())),
        );
        reader.stored(Stored::Roster, Err("Roster unsaved".into()));
        assert_eq!(reader.conflicts.keys().collect::<Vec<_>>(), ["12"]);
        assert_eq!(reader.warnings.len(), 2);

        reader.next = Some(Instant::now() + Duration::from_secs(600));
        assert!(!reader.wants_refresh(Instant::now()));
        reader.force_read_character("12");
        assert!(reader.force_waiting());
        assert!(reader.wants_refresh(Instant::now()));
        assert_eq!(reader.force.iter().collect::<Vec<_>>(), ["12"]);

        reader.campaign_copy_saved("12".into(), Ok(vec![path.clone()]));
        reader.campaign_copy_saved("13".into(), Ok(Vec::new()));
        assert!(reader.conflicts.is_empty());
        let archived: Vec<_> = reader
            .archived
            .newest_first(&())
            .map(|shown| shown.value().path.to_path_buf())
            .collect();
        assert_eq!(archived, std::slice::from_ref(&path));
        assert_eq!(
            reader.warnings.keys().collect::<Vec<_>>(),
            [&Stored::Roster]
        );
        reader.stored(Stored::Roster, Ok(()));
        assert!(reader.warnings.is_empty());
    }
    #[test]
    fn stream_driven_refresh_obeys_debounce_and_rate_limits() {
        let now = Instant::now();
        let mut reader = Reader::default();
        let session = Session::for_test(INTERVAL, SAFETY_READ);
        reader.scope = Some(Scope {
            epoch: Some(session.epoch()),
            local: Uuid::new_v4(),
            remote: "12".into(),
            path: "/unused".into(),
        });
        reader.connection = live_rolls::Connection::Live;
        reader.last_check = Some(now);
        assert!(!reader.wants_refresh(now + Duration::from_secs(15)));
        assert!(reader.wants_refresh(now + SAFETY_READ));
        reader.select("12".into());
        assert!(reader.wants_refresh(now));
        reader.next = Some(now + Duration::from_millis(750));
        assert!(!reader.wants_refresh(now));
        assert!(reader.wants_refresh(now + Duration::from_secs(1)));
        reader.cooldown = Some(now + Duration::from_secs(120));
        reader.next = None;
        assert!(!reader.wants_refresh(now + Duration::from_secs(60)));
        assert!(reader.wants_refresh(now + Duration::from_secs(120)));
        assert!(reader.refresh_wait().unwrap().starts_with("Retry in "));
        reader.refresh_by_hand(session.clone(), &StateContext::new());
        assert_eq!(
            reader.last_check,
            Some(now),
            "the retry delay also blocks manual reads"
        );
        reader.cooldown = None;
        assert_eq!(reader.refresh_wait(), None);
        reader.refresh_by_hand(
            Session::for_test_epoch(2, INTERVAL, SAFETY_READ),
            &StateContext::new(),
        );
        assert!(
            reader.refresh_requested,
            "another sign-in cannot take the read"
        );
        reader.refresh_by_hand(session, &StateContext::new());
        assert!(!reader.refresh_requested, "a new press starts the read");
        reader.connection = live_rolls::Connection::Interrupted;
        // The stream is down. Away from the page, a sheet waits for the safety read.
        reader.next = Some(now);
        reader.last_check = Some(now);
        assert!(!reader.wants_refresh(now + INTERVAL));
        assert!(reader.wants_refresh(now + SAFETY_READ));
        reader.on_page = true;
        assert!(reader.wants_refresh(now + INTERVAL));
    }
}
