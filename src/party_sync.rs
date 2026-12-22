//! The background reads that keep every party sheet current while Splat is connected to
//! D&D Beyond.
#[path = "party_support/live_rolls.rs"]
pub mod live_rolls;
use crate::auth::{Login, Session};
use crate::hermetic;
use crate::sheet_writer::{self, Turn};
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
    path::{Path, PathBuf},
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
/// D&D Beyond can announce a change before its computed sheet has it.
const READS_OF_A_CHANGE: u8 = 2;
const PORTRAIT_HOSTS: &[&str] = &["www.dndbeyond.com", "media.dndbeyond.com"];
const PORTRAIT_RETRY: Duration = Duration::from_secs(60 * 60);
const LIMITED: &str = "D&D Beyond is limiting requests. Updates will retry after a delay.";

#[derive(Clone, Deserialize)]
pub struct Member {
    #[serde(deserialize_with = "crate::dndbeyond::campaign_id")]
    pub id: String,
    pub name: String,
    pub level: Option<u64>,
}

impl From<&EntitySnapshot> for Member {
    fn from(record: &EntitySnapshot) -> Self {
        Self {
            id: record.source.character_id.clone(),
            name: record.definition.splat_name.clone(),
            level: Some(record.character.level),
        }
    }
}

#[derive(Debug)]
pub struct Failure {
    pub message: String,
    pub retry_after: Duration,
}

impl<S: Into<String>> From<S> for Failure {
    fn from(message: S) -> Self {
        Self {
            message: message.into(),
            retry_after: Duration::from_secs(60),
        }
    }
}

fn response(response: Response) -> Result<Vec<u8>, Failure> {
    let retry = response.headers().get("Retry-After");
    let retry = retry.and_then(|value| value.to_str().ok()?.parse::<u64>().ok());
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
                message: LIMITED.into(),
                retry_after: Duration::from_secs(retry.unwrap_or(60).max(15)),
            });
        }
        _ => {
            return Err(
                "D&D Beyond could not complete the request. The local copy was kept.".into(),
            );
        }
    }
    let mut bytes = Vec::new();
    let read = response.take(MAX_RESPONSE + 1).read_to_end(&mut bytes);
    read.map_err(|_| "Could not read the D&D Beyond response.")?;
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

fn send(request: reqwest::blocking::RequestBuilder) -> Result<Vec<u8>, Failure> {
    let reply = request.send();
    response(reply.map_err(|_| "Could not reach D&D Beyond. The local copy was kept.")?)
}

/// Sheet data names the address of its portrait, so only D&D Beyond's own hosts count.
fn portrait_request(url: &str) -> Option<String> {
    let mut url = reqwest::Url::parse(url).ok()?;
    let host = url.host_str()?;
    if url.scheme() != "https" || !PORTRAIT_HOSTS.contains(&host) {
        return None;
    }
    url.set_query(Some("width=512&height=512&fit=crop&quality=90"));
    Some(url.into())
}

/// Download a portrait that the cache does not have, with no session. False while a failed
/// address waits for its next try.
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
    let cache = hermetic::character_cache()?;
    if cache.portrait_path(local, remote, id, url)?.exists() {
        return Ok(true);
    }
    let failures = &mut *failures.lock().map_err(|_| "The portraits stopped.")?;
    if (failures.get(url)).is_some_and(|failed| failed.elapsed() < PORTRAIT_RETRY) {
        return Ok(false);
    }
    let bytes = portrait_request(url).and_then(|url| send(client.get(url)).ok());
    let saved = bytes.is_some_and(|bytes| {
        // A slow download must not write into a campaign the DM has left.
        let save = |_: &Gate| cache.save_portrait(local, remote, id, url, &bytes).is_ok();
        while_open(gate, save).unwrap_or(true)
    });
    if !saved {
        failures.insert(url.to_owned(), Instant::now());
        let name = &record.definition.splat_name;
        return Err(format!(
            "No portrait saved for {name}. The download failed."
        ));
    }
    Ok(true)
}

/// Where the cached portrait of a character is, with no file-system call.
pub fn portrait_path(local: Uuid, record: &EntitySnapshot) -> Option<PathBuf> {
    let source = &record.source;
    let (remote, id) = (&source.campaign_id, &source.character_id);
    let cache = hermetic::character_cache().ok()?;
    let path = cache.portrait_path(local, remote, id, record.portrait_url()?);
    path.ok()
}

fn roster(bytes: &[u8]) -> Result<Vec<Member>, Failure> {
    #[derive(Deserialize)]
    struct Envelope {
        status: String,
        data: Vec<Member>,
    }
    let reply = serde_json::from_slice::<Envelope>(bytes);
    let reply = reply.map_err(|_| "Unexpected D&D Beyond party response.")?;
    let mut ids = BTreeSet::new();
    let mut valid = |m: &Member| !m.name.trim().is_empty() && ids.insert(m.id.clone());
    if reply.status != "success" || reply.data.len() > 100 || !reply.data.iter().all(&mut valid) {
        return Err("Invalid D&D Beyond party list.".into());
    }
    Ok(reply.data)
}

fn computed(bytes: &[u8], id: u64) -> Result<Value, Failure> {
    let reply: Value =
        serde_json::from_slice(bytes).map_err(|_| "Unexpected computed-character response.")?;
    let found = splat::character::list(&reply["foundCharacters"]);
    if let Some(sheet) = found.iter().find(|sheet| sheet["characterId"] == id) {
        return Ok(sheet.clone());
    }
    if splat::character::list(&reply["queuedIds"]).contains(&id.into()) {
        return Err(Failure {
            message:
                "D&D Beyond is preparing the computed sheet. Keeping the local copy and retrying."
                    .into(),
            retry_after: INTERVAL,
        });
    }
    Err("D&D Beyond did not return this computed character. Check access and refresh.".into())
}

fn fetch_roster(
    client: &Client,
    session: &Session,
    campaign: &str,
) -> Result<Vec<Member>, Failure> {
    let url = format!("https://www.dndbeyond.com/api/campaign/characters/{campaign}");
    let request = client.get(url).header("Accept", "application/json");
    roster(&send(crate::auth::website_request(session, request)?)?)
}

pub fn fetch(
    client: &Client,
    session: &Session,
    id: &str,
    campaign: &str,
) -> Result<EntitySnapshot, Failure> {
    let number = id.parse::<u64>().ok().filter(|n| *n > 0);
    let number = number.ok_or("Invalid character ID.")?;
    let url = format!("https://character-service.dndbeyond.com/character/v5/character/{number}");
    let request = client.get(url).header("Accept", "application/json");
    let reply = send(session.authorize(request)?)?;
    let mut raw: Value =
        serde_json::from_slice(&reply).map_err(|_| "Unexpected character response.")?;
    if raw["success"] != true {
        return Err("D&D Beyond could not read this character.".into());
    }
    let raw_time = now();
    // This POST only reads.
    let request = client.post("https://character-service-scds.dndbeyond.com/v2/characters");
    let query = serde_json::json!({"characterIds": [number]});
    let sheet = computed(&send(session.authorize(request)?.json(&query))?, number)?;
    let raw = raw["data"].take();
    let record = EntitySnapshot::from_beyond(raw, sheet, campaign, id, raw_time, now());
    Ok(record?)
}

/// What a local storage warning is about. The next success for the same thing clears it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stored {
    SavedSheets,
    Roster,
    Sheet(String),
    CampaignCopy(String),
    Portrait(String),
    /// The note that says which computer saves the sheets.
    Writer,
}

enum Event {
    Cache(Result<Vec<EntitySnapshot>, String>),
    Roster(Result<Vec<Member>, Failure>),
    Sheet(String, Box<Result<EntitySnapshot, Failure>>),
    /// A newer sheet arrived before the requested replacement had written anything.
    RetryReplacement(String),
    Turn(Turn),
    /// The character's note is saved, with the edited notes that moved aside.
    Copy(String, Result<Vec<PathBuf>, CampaignCopyError>),
    Stored(Stored, Result<(), String>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SheetRead {
    /// The cached sheet again. Like [`SheetRead::Automatic`], it saves only in this
    /// computer's turn.
    Cached,
    Automatic,
    /// The DM asked for it, so it saves on any computer.
    Refresh,
    /// The DM chose it over the note's own edits.
    Replace,
}

#[derive(Clone, PartialEq)]
struct Scope {
    epoch: Option<u64>,
    local: Uuid,
    remote: String,
    path: PathBuf,
}

impl Scope {
    /// Save the sheet and its campaign note. False while another computer saves the notes.
    fn publish(
        &self,
        record: &EntitySnapshot,
        read: SheetRead,
        routes: &mut Option<Destinations>,
        mut tell: impl FnMut(Event),
    ) -> bool {
        let id = &record.source.character_id;
        if read != SheetRead::Cached {
            let cache = hermetic::character_cache();
            let saved = cache.and_then(|cache| cache.save(self.local, record));
            tell(Event::Stored(Stored::Sheet(id.clone()), saved.map(drop)));
        }
        let automatic = matches!(read, SheetRead::Automatic | SheetRead::Cached);
        let (device, name) = hermetic::device();
        if automatic {
            let turn = sheet_writer::take(&self.path, device, &name, hermetic::now());
            let mine = turn == Turn::Mine;
            tell(Event::Turn(turn));
            if !mine {
                return false;
            }
        }
        let routes = routes.get_or_insert_with(|| {
            let settings = crate::persistence::Store::user().and_then(|mut store| store.load());
            let modules = settings
                .map(|settings| settings.modules)
                .unwrap_or_default();
            crate::content_workspace::destinations(&self.path, &modules)
        });
        let saved = if read == SheetRead::Replace {
            record.overwrite_campaign_copy_to(&self.path, routes)
        } else {
            let saved = record.save_campaign_copy_to(&self.path, routes);
            saved.map(|_| Vec::new())
        };
        // A failed write lets another computer take over.
        if automatic && matches!(saved, Err(CampaignCopyError::Failed(_))) {
            sheet_writer::release(&self.path, device, hermetic::now());
        }
        tell(Event::Copy(id.clone(), saved));
        true
    }
}

/// Save the campaign notes of cached sheets while this computer has the turn.
fn save_cached<'a>(
    records: impl IntoIterator<Item = &'a EntitySnapshot>,
    scope: &Scope,
    gate: &Mutex<Gate>,
    send: &dyn Fn(Event) -> bool,
) {
    let mut routes = None;
    for record in records {
        // The gate stays locked through the save.
        let saved = while_open(gate, |gate| {
            gate.superseded.contains(&record.source.character_id)
                || scope.publish(record, SheetRead::Cached, &mut routes, |event| {
                    send(event);
                })
        });
        if saved != Some(true) {
            break;
        }
    }
}

/// Locked through each save. Closing it retires the whole campaign. A newer sheet read
/// retires only that character from the running batch.
#[derive(Default)]
pub(crate) struct Gate {
    pub(crate) open: bool,
    superseded: BTreeSet<String>,
}

impl Gate {
    pub(crate) fn opened() -> Self {
        Self {
            open: true,
            ..Self::default()
        }
    }
}

fn while_open<R>(gate: &Mutex<Gate>, act: impl FnOnce(&Gate) -> R) -> Option<R> {
    let gate = gate.lock().ok()?;
    gate.open.then(|| act(&gate))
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
    /// The note with local edits that stopped a character's save.
    pub conflicts: BTreeMap<String, PathBuf>,
    /// The edited note that moved aside when the DM replaced a character's sheet.
    pub archived: BTreeMap<String, PathBuf>,
    /// The characters whose next read replaces those edits.
    force: BTreeSet<String>,
    /// The characters that the running read replaces edits for.
    forcing: BTreeSet<String>,
    pub selected: Option<String>,
    /// The campaign's saved choice, until the roster has it.
    preferred: Option<String>,
    /// Advances at each change of the members or their sheets.
    pub revision: crate::design::memo::Revised<u64>,
    pub loaded: bool,
    pub online_ids: BTreeSet<String>,
    stream: Option<crate::party_stream::Stream>,
    pub connection: live_rolls::Connection,
    pub rolls: live_rolls::History,
    reconnect_at: Option<Instant>,
    stream_failures: u32,
    refresh_requested: bool,
    /// The Party page shows: with no stream, it reads each 15 seconds.
    pub on_page: bool,
    /// The members that changed on D&D Beyond, each with the reads still owed.
    changed: BTreeMap<String, u8>,
    followup: Option<Instant>,
    last_check: Option<Instant>,
    cooldown: Option<Instant>,
    next: Option<Instant>,
    last_roster: Option<Instant>,
    backoff: u32,
    cache_loaded: bool,
    /// The other computer that saves the sheets from automatic reads.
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
        campaign: Option<(Uuid, String, PathBuf)>,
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
            // The assignment drops the old reader, which closes its gate.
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

    pub fn local_scope(&self) -> Option<Uuid> {
        self.scope.as_ref().map(|scope| scope.local)
    }

    pub fn sheet(&self, id: &str) -> Option<&EntitySnapshot> {
        self.sheets.get(id).map(|sheet| &**sheet)
    }

    pub(crate) fn remote_campaign(&self) -> Option<&str> {
        self.scope.as_ref().map(|scope| scope.remote.as_str())
    }

    pub fn campaign_path(&self) -> Option<&Path> {
        self.scope.as_ref().map(|scope| scope.path.as_path())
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
        let left = self.cooldown?.checked_duration_since(Instant::now())?;
        let seconds = left.as_millis().div_ceil(1000).max(1);
        Some(format!("Retry in {seconds}\u{a0}s."))
    }

    /// Run `work` on a thread that sends events to [`Reader::poll`].
    fn background(
        &mut self,
        ctx: &StateContext,
        work: impl FnOnce(&dyn Fn(Event) -> bool) + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let wake = ctx.waker();
        thread::spawn(move || {
            work(&|event| {
                let sent = tx.send(event).is_ok();
                wake.request_repaint();
                sent
            });
            drop(tx);
            wake.request_repaint();
        });
    }

    fn load_cache(&mut self, ctx: &StateContext) {
        let Some(scope) = self.scope.clone() else {
            return;
        };
        let gate = self.gate.clone();
        self.background(ctx, move |send| {
            let records = hermetic::character_cache().and_then(|cache| {
                cache.load_with(scope.local, &scope.remote, |id, error| {
                    send(Event::Stored(Stored::Sheet(id.to_owned()), Err(error)));
                    Ok(())
                })
            });
            save_cached(records.iter().flatten(), &scope, &gate, send);
            send(Event::Cache(records));
        });
    }

    fn tick(&mut self, session: Option<Session>, ctx: &StateContext) {
        self.poll();
        // An idle app draws no frames, so ask for one when the cached saves are due.
        if let Some(due) = self.cache_saves_at {
            let left = due.saturating_duration_since(Instant::now());
            ctx.request_repaint_after(left.max(Duration::from_millis(250)));
            if left.is_zero()
                && self.pending.is_none()
                && let Some(scope) = self.scope.clone()
            {
                // The accepted sheets, not the disk cache: a save of that can have failed.
                self.cache_saves_at = None;
                let (sheets, gate) = (self.sheets.clone(), self.gate.clone());
                return self.background(ctx, move |send| {
                    save_cached(sheets.values().map(Arc::as_ref), &scope, &gate, send);
                });
            }
        }
        if !self.cache_loaded && self.pending.is_none() {
            return self.load_cache(ctx);
        }
        if let Some(session) = &session {
            if self.stream.is_none()
                && !session.needs_refresh()
                && self.reconnect_at.is_none_or(|t| t <= Instant::now())
                && let Some(scope) = &self.scope
            {
                let campaign = scope.remote.clone();
                let stream = crate::party_stream::Stream::start(session.clone(), campaign, ctx);
                self.stream = Some(stream);
            }
            let events = self.stream.iter().flat_map(|stream| stream.rx.try_iter());
            for event in events.collect::<Vec<_>>() {
                self.receive(event);
            }
            self.tick_inventory(session, ctx);
        }
        if self.followup.is_some_and(|t| t <= Instant::now()) {
            self.followup = None;
            self.refresh_requested = true;
            self.next = None;
        }
        if let Some(session) = session
            && self.wants_refresh(Instant::now())
        {
            // A check can come an interval late, and the roster still has a read each minute.
            let roster = |t: Instant| t.elapsed() + INTERVAL >= SAFETY_READ;
            self.refresh(session, ctx, self.last_roster.is_none_or(roster));
        }
    }

    /// The stream says that a sheet changed. `*` means any of them.
    fn note_change(&mut self, id: &str) {
        if id == "*" {
            self.inventory.invalidate();
        }
        let changed = self.members.iter().filter(|m| id == "*" || m.id == id);
        let owed: Vec<_> = changed.map(|m| (m.id.clone(), READS_OF_A_CHANGE)).collect();
        self.refresh_requested = true;
        self.next = None;
        if owed.is_empty() && id != "*" {
            self.last_roster = None;
        } else {
            self.next = Some(Instant::now() + Duration::from_millis(750));
            self.followup = Some(Instant::now() + Duration::from_secs(5));
        }
        self.changed.extend(owed);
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
        let safety = |t: Instant| now.duration_since(t) >= SAFETY_READ;
        self.pending.is_none()
            && self.cooldown.is_none_or(|t| t <= now)
            && self.next.is_none_or(|t| t <= now)
            && (self.refresh_requested
                || (!self.stream_open() && self.on_page)
                || self.last_check.is_none_or(safety))
    }

    pub fn refresh(&mut self, session: Session, ctx: &StateContext, full: bool) {
        self.read_sheets(session, ctx, full, SheetRead::Automatic);
    }

    /// The DM asked to read the party now. It saves the sheets on this computer.
    pub fn refresh_by_hand(&mut self, session: Session, ctx: &StateContext) {
        if self.refresh_wait().is_none() {
            self.inventory.invalidate();
            self.read_sheets(session, ctx, true, SheetRead::Refresh);
        }
    }

    fn read_sheets(&mut self, session: Session, ctx: &StateContext, full: bool, read: SheetRead) {
        let current = self.connection().map(|(epoch, _)| epoch) == Some(session.epoch());
        let Some(scope) = self.scope.clone().filter(|_| current) else {
            return;
        };
        if self.refresh_wait().is_some() {
            return;
        }
        self.refresh_requested = false;
        self.last_check = Some(Instant::now());
        self.next = Some(Instant::now() + INTERVAL);
        let force = std::mem::take(&mut self.force);
        // Test builds have no route to D&D Beyond.
        if cfg!(any(test, feature = "test-support")) {
            for id in force {
                if let Some(record) = self.sheets.get(&id).cloned() {
                    self.publish(&record, SheetRead::Replace);
                }
            }
            return;
        }
        let mut ids: BTreeSet<_> = force.iter().cloned().collect();
        ids.extend(self.take_changed());
        ids.extend(self.selected.clone());
        let full = full || self.selected.is_none();
        self.forcing.clone_from(&force);
        let (gate, failures) = (self.gate.clone(), self.portrait_failures.clone());
        self.background(ctx, move |send| {
            let mut ids: Vec<_> = ids.into_iter().collect();
            let started = client().and_then(|client| {
                if full {
                    let members = fetch_roster(&client, &session, &scope.remote)?;
                    ids = members.iter().map(|member| member.id.clone()).collect();
                    send(Event::Roster(Ok(members)));
                    // The saved roster keeps removed members from returning offline.
                    while_open(&gate, |_| {
                        let cache = hermetic::character_cache();
                        let saved = cache
                            .and_then(|cache| cache.save_roster(scope.local, &scope.remote, &ids));
                        send(Event::Stored(Stored::Roster, saved));
                    });
                }
                Ok(client)
            });
            let client = match started {
                Ok(client) => client,
                Err(error) => {
                    send(Event::Roster(Err(error)));
                    return;
                }
            };
            let mut portraits = Vec::new();
            for id in ids {
                if while_open(&gate, |_| ()).is_none() {
                    return;
                }
                let result = fetch(&client, &session, &id, &scope.remote);
                let limited = result.as_ref().is_err_and(|error| error.message == LIMITED);
                // One lock for the check and the saves: a correction that arrives during
                // them publishes after them.
                let kept = while_open(&gate, |gate| {
                    let forced = force.contains(&id);
                    if gate.superseded.contains(&id) {
                        if forced {
                            send(Event::RetryReplacement(id.clone()));
                        }
                        return false;
                    }
                    if let Ok(record) = &result {
                        let read = if forced { SheetRead::Replace } else { read };
                        scope.publish(record, read, &mut None, |event| {
                            send(event);
                        });
                    }
                    true
                });
                match kept {
                    None => return,
                    Some(false) => continue,
                    Some(true) => {}
                }
                portraits.extend(result.as_ref().ok().cloned());
                if !send(Event::Sheet(id, Box::new(result))) || limited {
                    break;
                }
            }
            // After the sheets, so that a slow image never holds a sheet back.
            for record in portraits {
                let stored = store_portrait(&client, &gate, &failures, scope.local, &record);
                if stored != Ok(false) {
                    let what = Stored::Portrait(record.source.character_id.clone());
                    send(Event::Stored(what, stored.map(drop)));
                }
            }
        });
    }

    /// The batch owns membership and order. A sheet read since it started owns its row.
    fn install_members(&mut self, mut members: Vec<Member>) {
        for row in &mut members {
            if self.superseded(&row.id)
                && let Some(sheet) = self.sheet(&row.id)
            {
                *row = sheet.into();
            }
        }
        self.members = members;
        let contains = |id: &String| self.members.iter().any(|m| m.id == *id);
        if self.preferred.as_ref().is_some_and(contains) {
            self.selected = self.preferred.take();
        } else if !self.selected.as_ref().is_some_and(contains) {
            self.selected = self.members.first().map(|m| m.id.clone());
        }
    }

    fn superseded(&self, id: &str) -> bool {
        let gate = self.gate.lock();
        gate.is_ok_and(|gate| gate.superseded.contains(id))
    }

    fn retry_after(&mut self, delay: Duration) {
        let backoff = INTERVAL * 2u32.pow(self.backoff.min(5));
        self.next = Some(Instant::now() + delay.max(backoff));
        self.cooldown = self.next;
        self.backoff = self.backoff.saturating_add(1);
    }

    fn poll(&mut self) {
        while let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(event) => self.take(event),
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

    fn take(&mut self, event: Event) {
        match event {
            Event::Cache(result) => {
                self.glances_changed();
                self.cache_loaded = true;
                self.refresh_requested = true;
                self.next = None;
                match result {
                    Ok(records) => {
                        self.install_members(records.iter().map(Member::from).collect());
                        for sheet in records {
                            let id = sheet.source.character_id.clone();
                            self.sheets.entry(id).or_insert_with(|| Arc::new(sheet));
                        }
                    }
                    Err(error) => self.stored(Stored::SavedSheets, Err(error)),
                }
            }
            Event::Roster(Ok(members)) => {
                self.error = None;
                self.glances_changed();
                let has = |id: &String| members.iter().any(|m| m.id == *id);
                self.sheets.retain(|id, _| has(id));
                self.errors.retain(|id, _| has(id));
                self.online_ids.retain(has);
                self.conflicts.retain(|id, _| has(id));
                self.warnings.retain(|what, _| match what {
                    Stored::Sheet(id) | Stored::CampaignCopy(id) | Stored::Portrait(id) => has(id),
                    _ => true,
                });
                self.install_members(members);
                self.preferred = None;
                self.loaded = true;
                self.last_roster = Some(Instant::now());
            }
            Event::Roster(Err(error)) => {
                self.retry_after(error.retry_after);
                self.error = Some(error.message);
                self.loaded = true;
            }
            Event::RetryReplacement(id) => self.force_read_character(&id),
            Event::Sheet(id, _) if self.superseded(&id) => {}
            Event::Sheet(id, result) => match *result {
                Ok(record) => {
                    self.accept_live(Arc::new(record));
                    self.backoff = 0;
                }
                Err(error) => {
                    self.retry_after(error.retry_after);
                    self.errors.insert(id, error.message);
                }
            },
            Event::Turn(turn) => {
                if turn == Turn::Settling {
                    let settled = Duration::from_secs(sheet_writer::SETTLE + 1);
                    let at = || Instant::now() + settled;
                    self.cache_saves_at.get_or_insert_with(at);
                }
                let (elsewhere, saved) = match turn {
                    Turn::Elsewhere(name) => (Some(name), Ok(())),
                    Turn::Unavailable(message) => (None, Err(message)),
                    Turn::Mine | Turn::Settling => (None, Ok(())),
                };
                self.writer_elsewhere = elsewhere;
                self.stored(Stored::Writer, saved);
            }
            Event::Copy(id, result) => {
                let what = Stored::CampaignCopy(id.clone());
                let failed = match result {
                    Ok(archived) => {
                        self.conflicts.remove(&id);
                        let archived = archived.into_iter().map(|path| (id.clone(), path));
                        self.archived.extend(archived);
                        Ok(())
                    }
                    Err(CampaignCopyError::Conflict(path)) => {
                        self.conflicts.insert(id, path);
                        Ok(())
                    }
                    Err(CampaignCopyError::Failed(message)) => Err(message),
                };
                self.stored(what, failed);
            }
            Event::Stored(what, result) => {
                // A new portrait shows wherever the sheets do.
                if matches!(what, Stored::Portrait(_)) && result.is_ok() {
                    self.glances_changed();
                }
                self.stored(what, result);
            }
        }
    }

    fn stored(&mut self, what: Stored, result: Result<(), String>) {
        match result {
            Ok(()) => self.warnings.remove(&what),
            Err(message) => self.warnings.insert(what, message),
        };
    }

    pub fn glances_changed(&mut self) {
        self.revision.revise(|changes| {
            *changes += 1;
            crate::design::memo::Changed::Yes
        });
    }

    fn accept_live(&mut self, record: Arc<EntitySnapshot>) {
        let id = record.source.character_id.clone();
        self.errors.remove(&id);
        if let Some(row) = self.members.iter_mut().find(|m| m.id == id) {
            *row = Member::from(&*record);
        }
        self.online_ids.insert(id.clone());
        self.sheets.insert(id, record);
        self.glances_changed();
    }

    /// Save a sheet on this thread.
    fn publish(&mut self, record: &EntitySnapshot, read: SheetRead) {
        let mut events = Vec::new();
        if let Some(scope) = &self.scope {
            scope.publish(record, read, &mut None, |event| events.push(event));
        }
        for event in events {
            self.take(event);
        }
    }

    /// A confirmed read outside the batch replaces this character in it. If the batch
    /// already wrote, both copies are written again.
    pub(crate) fn take_read(&mut self, record: Arc<EntitySnapshot>) {
        let source = &record.source;
        let id = &source.character_id;
        let elsewhere = |remote: &str| remote != source.campaign_id;
        let now = self.sheet(id);
        // Another live read can finish while this one waits.
        let late = self.online_ids.contains(id)
            && now.is_some_and(|now| now.source.raw_fetched_at > source.raw_fetched_at);
        if late || self.remote_campaign().is_some_and(elsewhere) {
            return;
        }
        let changed = now.is_none_or(|now| !now.same_sheet(&record));
        let raced = self.pending.is_some()
            && (self.gate.lock()).is_ok_and(|mut gate| gate.superseded.insert(id.clone()));
        if raced || changed {
            self.publish(&record, SheetRead::Automatic);
        }
        self.accept_live(record);
    }

    /// Replace the edits in the note `shown`, if it still is the one that stops the save.
    pub fn replace_conflict(&mut self, id: &str, shown: &Path) {
        let same = self.conflicts.get(id).is_some_and(|path| path == shown);
        if same && !self.force_waiting() {
            self.force_read_character(id);
        }
    }

    fn force_read_character(&mut self, id: &str) {
        if self.conflicts.contains_key(id) {
            self.force.insert(id.to_owned());
            self.refresh_requested = true;
            self.next = None;
        }
    }

    pub fn force_waiting(&self) -> bool {
        !self.force.is_empty() || !self.forcing.is_empty()
    }

    pub fn member_name<'a>(&'a self, id: &'a str) -> &'a str {
        let member = self.members.iter().find(|m| m.id == id);
        member.map_or(id, |member| member.name.as_str())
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

#[cfg(any(test, feature = "test-support"))]
impl Reader {
    /// Block until the read in flight has sent all it has. The next poll takes its events.
    pub fn wait_for_load(&mut self) {
        if let Some(rx) = self.pending.take() {
            let (tx, ready) = mpsc::channel();
            rx.iter().for_each(|event| drop(tx.send(event)));
            self.pending = Some(ready);
        }
    }

    pub fn simulate_roster(&mut self, members: Vec<Member>) {
        self.hold_roster()(Ok(members));
    }

    /// Hold a refresh until the test delivers the roster reply.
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

    /// The harness must not wait for a reply that the test still holds.
    pub fn loading_in_background(&self) -> bool {
        self.loading() && self.held_roster.strong_count() == 0
    }

    pub fn forced(&self) -> Vec<&str> {
        self.force.iter().map(String::as_str).collect()
    }

    pub fn end_forced_read(&mut self) {
        self.force.clear();
        self.forcing.clear();
    }
}

#[cfg(test)]
#[path = "party_support/party_sync_tests.rs"]
mod tests;
