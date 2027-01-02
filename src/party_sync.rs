//! The background reads that keep every party sheet current while Splat is connected to
//! D&D Beyond.
#[path = "party_support/live_rolls.rs"]
pub mod live_rolls;
use crate::auth::{Login, Session};
use crate::design::memo::{Memo, Revision};
use crate::dndbeyond::client;
use crate::hermetic;
use crate::sheet_writer::{self, Turn};
use crate::state_context::StateContext;
use reqwest::blocking::{Client, Response};
use serde::Deserialize;
use serde_json::Value;
use splat::character::{
    CampaignCopyError, Edited, EntitySnapshot, campaign_package::Destinations, now,
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, HashMap},
    io::Read,
    path::{Path, PathBuf},
    sync::{
        Arc, Weak,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

const INTERVAL: Duration = Duration::from_secs(15);
const SAFETY_READ: Duration = Duration::from_secs(60);
const PORTRAIT_HOSTS: &[&str] = &["www.dndbeyond.com", "media.dndbeyond.com"];
const LIMITED: &str = "D&D Beyond is limiting requests. Updates will retry after a delay.";

// Sheet reads do not count the roster entries passed over to find one linked member.
#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static MEMBERS_ASKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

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

fn response(mut response: Response) -> Result<Vec<u8>, Failure> {
    let retry = response.headers().get("Retry-After");
    let retry = retry.and_then(|value| value.to_str().ok()?.parse::<u64>().ok());
    match response.status().as_u16() {
        200..=299 => {}
        401 | 403 => {
            return Err(
                "D&D Beyond denied access. Reconnect in Settings and check your permissions there."
                    .into(),
            );
        }
        404 => return Err("D&D Beyond no longer has this character or campaign.".into()),
        429 => {
            return Err(Failure {
                message: LIMITED.into(),
                retry_after: Duration::from_secs(retry.unwrap_or(60).max(15)),
            });
        }
        _ => return Err("D&D Beyond could not complete the request.".into()),
    }
    let mut bytes = Vec::new();
    let read = response.read_to_end(&mut bytes);
    read.map_err(|_| "Could not read the D&D Beyond response.")?;
    Ok(bytes)
}

pub fn send(request: reqwest::blocking::RequestBuilder) -> Result<Vec<u8>, Failure> {
    response(request.send().map_err(|_| "No reply from D&D Beyond.")?)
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

fn store_portrait(
    client: &Client,
    local: Uuid,
    record: &EntitySnapshot,
    url: &str,
) -> Result<(), String> {
    let (remote, id) = (&record.source.campaign_id, &record.source.character_id);
    let cache = hermetic::character_cache()?;
    if cache.portrait_path(local, remote, id, url)?.exists() {
        return Ok(());
    }
    let bytes = portrait_request(url).and_then(|url| send(client.get(url)).ok());
    let saved = bytes.and_then(|bytes| cache.save_portrait(local, remote, id, url, &bytes).ok());
    saved.map(drop).ok_or_else(|| {
        let name = &record.definition.splat_name;
        format!("No portrait saved for {name}. The download failed.")
    })
}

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
    let request = client.post("https://character-service-scds.dndbeyond.com/v2/characters");
    let query = serde_json::json!({"characterIds": [number]});
    let sheet = computed(&send(session.authorize(request)?.json(&query))?, number)?;
    let raw = raw["data"].take();
    let record = EntitySnapshot::from_beyond(raw, sheet, campaign, id, raw_time, now());
    Ok(record?)
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stored {
    SavedSheets,
    Roster,
    Sheet(String),
    CampaignCopy(String),
    Portrait(String),
    Writer,
}

enum Event {
    Cache(Result<Vec<EntitySnapshot>, String>),
    Roster(Result<Vec<Member>, Failure>),
    Sheet(String, Box<Result<EntitySnapshot, Failure>>),
    Turn(Turn),
    Copy(String, Result<Vec<PathBuf>, CampaignCopyError>),
    Stored(Stored, Result<(), String>),
    Saved,
}

#[derive(PartialEq, Eq)]
enum SheetRead {
    Cached,
    Automatic,
    Refresh,
    /// The DM agreed to replace these files at these versions.
    Replace(Vec<Edited>),
}

enum Job {
    Sheet(Arc<EntitySnapshot>, SheetRead),
    Roster(Vec<String>),
}

/// The DM's own edits hold files of a sheet.
pub struct Conflict {
    /// Every edited file, at the version that the message shows.
    pub files: Vec<Edited>,
    pub choice: Choice,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Ask,
    /// The next read of the sheet replaces these versions of the files.
    Replace,
    /// An edit came after the DM chose Replace, so nothing was replaced.
    AskAgain,
}

impl Conflict {
    /// A save found these edits. What the DM chose holds only for the versions in that message.
    fn found(files: Vec<Edited>, before: Option<Self>) -> Self {
        let choice = before.map_or(Choice::Ask, |before| match before.choice {
            Choice::Replace if !Edited::all_shown(&files, &before.files) => Choice::AskAgain,
            choice => choice,
        });
        Self { files, choice }
    }

    fn replace(&mut self, shown: &[Edited]) -> bool {
        let same = self.files == shown;
        if same {
            self.choice = Choice::Replace;
        }
        same
    }

    /// The read or the save failed, so the DM has to choose again.
    fn failed(&mut self) {
        if self.choice == Choice::Replace {
            self.choice = Choice::Ask;
        }
    }

    fn agreed(&self) -> Option<&[Edited]> {
        (self.choice == Choice::Replace).then_some(&*self.files)
    }
}

#[derive(Clone, PartialEq)]
struct Scope {
    epoch: Option<u64>,
    local: Uuid,
    remote: String,
    path: PathBuf,
}

impl Scope {
    fn publish(
        &self,
        record: &EntitySnapshot,
        read: SheetRead,
        routes: &mut Option<Result<Destinations, String>>,
        tell: &dyn Fn(Event),
    ) {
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
                return;
            }
        }
        let routes = routes.get_or_insert_with(|| {
            let settings = crate::persistence::Store::user().and_then(|mut store| store.load());
            let modules = settings.map(|settings| settings.modules);
            let modules = modules.unwrap_or_default();
            crate::content_workspace::destinations(&self.path, self.local, &modules)
        });
        let saved = match (routes, read) {
            (Err(why), _) => Err(CampaignCopyError::Failed(why.clone())),
            (Ok(routes), SheetRead::Replace(shown)) => {
                record.overwrite_campaign_copy_to(&self.path, routes, &shown)
            }
            (Ok(routes), _) => {
                let saved = record.save_campaign_copy_to(&self.path, routes);
                saved.map(|_| Vec::new())
            }
        };
        if automatic && matches!(saved, Err(CampaignCopyError::Failed(_))) {
            sheet_writer::release(&self.path, device, hermetic::now());
        }
        tell(Event::Copy(id.clone(), saved));
    }
}

struct Saver {
    jobs: Sender<Job>,
    events: Receiver<Event>,
    left: usize,
}

impl Saver {
    fn start(scope: Scope, alive: Weak<()>, ctx: &StateContext) -> Self {
        let (jobs, queue) = mpsc::channel::<Job>();
        let (tx, events) = mpsc::channel();
        let wake = ctx.waker();
        thread::spawn(move || {
            while let Ok(first) = queue.recv() {
                let mut routes = None;
                for job in std::iter::once(first).chain(queue.try_iter()) {
                    if alive.strong_count() == 0 {
                        return;
                    }
                    let tell = |event| drop(tx.send(event));
                    match job {
                        Job::Sheet(record, read) => {
                            scope.publish(&record, read, &mut routes, &tell);
                        }
                        Job::Roster(ids) => {
                            let saved = hermetic::character_cache().and_then(|cache| {
                                cache.save_roster(scope.local, &scope.remote, &ids)
                            });
                            tell(Event::Stored(Stored::Roster, saved));
                        }
                    }
                    tell(Event::Saved);
                }
                wake.request_repaint();
            }
        });
        Self {
            jobs,
            events,
            left: 0,
        }
    }
}

#[derive(Default)]
pub struct Reader {
    pub inventory: crate::inventory::Inventory,
    scope: Option<Scope>,
    pub(crate) alive: Arc<()>,
    saver: Option<Saver>,
    pending: Option<Receiver<Event>>,
    #[cfg(any(test, feature = "test-support"))]
    held_roster: Weak<()>,
    pub members: Vec<Member>,
    by_id: RefCell<Memo<Revision, HashMap<String, usize>>>,
    pub sheets: BTreeMap<String, Arc<EntitySnapshot>>,
    pub errors: BTreeMap<String, String>,
    pub error: Option<String>,
    pub warnings: BTreeMap<Stored, String>,
    pub conflicts: BTreeMap<String, Conflict>,
    /// The copies of the files that a Replace took, until the DM puts the message away.
    pub archived: BTreeMap<String, Vec<PathBuf>>,
    /// The notes of the sheets that the campaign has a copy of, until the index was asked for them.
    pub copied: BTreeSet<Uuid>,
    /// The sheets that came from combat sync or a rest since the pending read of the party
    /// started. What that read says about them is older.
    newer: BTreeSet<String>,
    /// The sheet that every read brings and whose combat sync goes on: the current member's, and
    /// beside a member made by hand the last one.
    fresh: Option<String>,
    pub revision: crate::design::memo::Revised<u64>,
    pub loaded: bool,
    pub online_ids: BTreeSet<String>,
    stream: Option<crate::party_stream::Stream>,
    pub connection: live_rolls::Connection,
    pub rolls: live_rolls::History,
    reconnect_at: Option<Instant>,
    /// The reads that something asked for.
    due: Vec<Instant>,
    by_hand: bool,
    pub on_page: bool,
    /// The members that changed on D&D Beyond. Its computed sheet can come later than the news,
    /// so they stay until the last read that is due.
    changed: BTreeSet<String>,
    last_check: Option<Instant>,
    cooldown: Option<Instant>,
    last_roster: Option<Instant>,
    backoff: u32,
    pub writer_elsewhere: Option<String>,
    cache_saves_at: Option<Instant>,
}

impl Reader {
    pub(crate) fn sync(
        &mut self,
        ctx: &StateContext,
        login: Option<&Login>,
        campaign: Option<(Uuid, String, PathBuf)>,
        current: Option<&str>,
        visible: bool,
    ) {
        let scope = campaign.map(|(local, remote, path)| Scope {
            epoch: login.map(Login::epoch),
            local,
            remote,
            path,
        });
        if scope != self.scope {
            let acts = std::mem::take(&mut self.inventory.acts);
            *self = Self {
                scope,
                fresh: current.map(str::to_owned),
                ..Self::default()
            };
            self.inventory.acts = acts;
            self.inventory.acts.campaign(self.local_scope());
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

    pub fn remote_campaign(&self) -> Option<&str> {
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

    pub(crate) fn has_roster(&self) -> bool {
        self.last_roster.is_some()
    }

    pub fn refresh_wait(&self) -> Option<String> {
        if self.loading() {
            return Some("Already refreshing.".into());
        }
        let left = self.cooldown?.checked_duration_since(Instant::now())?;
        let seconds = left.as_millis().div_ceil(1000).max(1);
        Some(format!("Retry in {seconds}\u{a0}s."))
    }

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
        self.saver = Some(Saver::start(
            scope.clone(),
            Arc::downgrade(&self.alive),
            ctx,
        ));
        self.background(ctx, move |send| {
            let records = hermetic::character_cache().and_then(|cache| {
                cache.load_with(scope.local, &scope.remote, |id, error| {
                    send(Event::Stored(Stored::Sheet(id.to_owned()), Err(error)));
                    Ok(())
                })
            });
            send(Event::Cache(records));
        });
    }

    fn save(&mut self, job: Job) {
        if let Some(saver) = &mut self.saver
            && saver.jobs.send(job).is_ok()
        {
            saver.left += 1;
        }
    }

    fn save_cached(&mut self) {
        for sheet in self.sheets.values().cloned().collect::<Vec<_>>() {
            self.save(Job::Sheet(sheet, SheetRead::Cached));
        }
    }

    fn tick(&mut self, session: Option<Session>, ctx: &StateContext) {
        self.poll();
        if let Some(due) = self.cache_saves_at {
            let left = due.saturating_duration_since(Instant::now());
            ctx.request_repaint_after(left.max(Duration::from_millis(250)));
            if left.is_zero() {
                self.cache_saves_at = None;
                self.save_cached();
            }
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
        if let Some(session) = session
            && self.wants_refresh(Instant::now())
        {
            let roster = |t: Instant| t.elapsed() + INTERVAL >= SAFETY_READ;
            self.read_sheets(session, ctx, self.last_roster.is_none_or(roster), false);
        }
    }

    fn note_change(&mut self, id: &str) {
        if id == "*" {
            self.inventory.invalidate();
        }
        let changed = self.members.iter().filter(|m| id == "*" || m.id == id);
        let owed: Vec<_> = changed.map(|m| m.id.clone()).collect();
        if owed.is_empty() && id != "*" {
            self.last_roster = None;
            self.due = vec![Instant::now()];
        } else {
            let after = |wait| Instant::now() + Duration::from_millis(wait);
            self.due = vec![after(750), after(5000)];
        }
        self.changed.extend(owed);
    }

    fn take_changed(&mut self) -> BTreeSet<String> {
        let now = Instant::now();
        self.due.retain(|due| *due > now);
        if self.due.is_empty() {
            return std::mem::take(&mut self.changed);
        }
        self.changed.clone()
    }

    fn wants_refresh(&self, now: Instant) -> bool {
        let watched = !self.stream_open() && self.on_page;
        let every = if watched { INTERVAL } else { SAFETY_READ };
        self.pending.is_none()
            && self.cooldown.is_none_or(|t| t <= now)
            && (self.due.iter().any(|t| *t <= now)
                || self
                    .last_check
                    .is_none_or(|t| now.duration_since(t) >= every))
    }

    pub fn refresh_by_hand(&mut self, session: Session, ctx: &StateContext) {
        if self.refresh_wait().is_none() {
            self.inventory.invalidate();
            self.read_sheets(session, ctx, true, true);
        }
    }

    fn read_sheets(&mut self, session: Session, ctx: &StateContext, full: bool, by_hand: bool) {
        let current = self.connection().map(|(epoch, _)| epoch) == Some(session.epoch());
        let Some(scope) = self.scope.clone().filter(|_| current) else {
            return;
        };
        let changed = self.take_changed();
        self.last_check = Some(Instant::now());
        if cfg!(any(test, feature = "test-support")) {
            let agreed = self.replacing().filter_map(|(id, files)| {
                let record = self.sheets.get(id)?.clone();
                Some(Job::Sheet(record, SheetRead::Replace(files.to_owned())))
            });
            for job in agreed.collect::<Vec<_>>() {
                self.save(job);
            }
            return;
        }
        self.newer.clear();
        let mut ids: BTreeSet<_> = self.replacing().map(|(id, _)| id.clone()).collect();
        ids.extend(changed);
        ids.extend(self.fresh.clone());
        let full = full || self.fresh.is_none();
        self.by_hand = by_hand;
        let failed = self.warnings.clone();
        self.background(ctx, move |send| {
            let mut ids: Vec<_> = ids.into_iter().collect();
            let started = client().map_err(Failure::from).and_then(|client| {
                if full {
                    let members = fetch_roster(&client, &session, &scope.remote)?;
                    ids = members.iter().map(|member| member.id.clone()).collect();
                    send(Event::Roster(Ok(members)));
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
                let result = fetch(&client, &session, &id, &scope.remote);
                let limited = result.as_ref().is_err_and(|error| error.message == LIMITED);
                portraits.extend(result.as_ref().ok().cloned());
                if !send(Event::Sheet(id, Box::new(result))) || limited {
                    break;
                }
            }
            for record in portraits {
                let what = Stored::Portrait(record.source.character_id.clone());
                let url = record
                    .portrait_url()
                    .filter(|_| by_hand || !failed.contains_key(&what));
                let Some(url) = url else { continue };
                let stored = store_portrait(&client, scope.local, &record, url);
                if !send(Event::Stored(what, stored)) {
                    return;
                }
            }
        });
    }

    fn install_members(&mut self, members: Vec<Member>) {
        self.members = members;
        let contains = |id: &String| self.members.iter().any(|m| m.id == *id);
        if !self.fresh.as_ref().is_some_and(contains) {
            self.fresh = self.members.first().map(|m| m.id.clone());
        }
    }

    fn retry_after(&mut self, delay: Duration) {
        let backoff = INTERVAL * 2u32.pow(self.backoff.min(5));
        self.cooldown = Some(Instant::now() + delay.max(backoff));
        self.backoff = self.backoff.saturating_add(1);
    }

    fn poll(&mut self) {
        let saved = self.saver.iter().flat_map(|saver| saver.events.try_iter());
        for event in saved.collect::<Vec<_>>() {
            self.take(event);
        }
        while let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(event) => self.take(event),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => self.pending = None,
            }
        }
    }

    fn take(&mut self, event: Event) {
        match event {
            Event::Cache(result) => {
                self.glances_changed();
                self.due.push(Instant::now());
                match result {
                    Ok(records) => {
                        for sheet in &records {
                            let id = sheet.source.character_id.clone();
                            self.sheets
                                .entry(id)
                                .or_insert_with(|| Arc::new(sheet.clone()));
                        }
                        let row = |sheet: &EntitySnapshot| {
                            Member::from(&*self.sheets[&sheet.source.character_id])
                        };
                        self.install_members(records.iter().map(row).collect());
                        self.save_cached();
                    }
                    Err(error) => self.stored(Stored::SavedSheets, Err(error)),
                }
            }
            Event::Roster(Ok(mut members)) => {
                self.save(Job::Roster(members.iter().map(|m| m.id.clone()).collect()));
                for member in members.iter_mut().filter(|m| self.newer.contains(&m.id)) {
                    if let Some(sheet) = self.sheets.get(&member.id) {
                        *member = Member::from(&**sheet);
                    }
                }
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
                self.loaded = true;
                self.last_roster = Some(Instant::now());
            }
            Event::Roster(Err(error)) => {
                self.retry_after(error.retry_after);
                self.error = Some(error.message);
                self.loaded = true;
            }
            Event::Sheet(id, result) => {
                let conflict = self.conflicts.get_mut(&id);
                let read = match (conflict.as_ref().and_then(|c| c.agreed()), self.by_hand) {
                    (Some(files), _) => SheetRead::Replace(files.to_owned()),
                    (_, true) => SheetRead::Refresh,
                    _ => SheetRead::Automatic,
                };
                match *result {
                    Ok(record) => {
                        self.accept(record.into(), Some(read));
                        self.backoff = 0;
                    }
                    Err(error) => {
                        conflict.into_iter().for_each(Conflict::failed);
                        self.retry_after(error.retry_after);
                        self.errors.insert(id, error.message);
                    }
                }
            }
            Event::Saved => {
                if let Some(saver) = &mut self.saver {
                    saver.left -= 1;
                }
            }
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
                        let sheet = self.sheets.get(&id);
                        self.copied.extend(sheet.map(|it| it.definition.splat_id));
                        if !archived.is_empty() {
                            let kept = self.archived.entry(id).or_default();
                            kept.retain(|path| !archived.contains(path));
                            kept.extend(archived);
                        }
                        Ok(())
                    }
                    Err(CampaignCopyError::Conflict(files)) => {
                        let conflict = Conflict::found(files, self.conflicts.remove(&id));
                        self.conflicts.insert(id, conflict);
                        Ok(())
                    }
                    Err(CampaignCopyError::Failed(message)) => {
                        let conflict = self.conflicts.get_mut(&id);
                        conflict.into_iter().for_each(Conflict::failed);
                        Err(message)
                    }
                };
                self.stored(what, failed);
            }
            Event::Stored(what, result) => {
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

    /// The one way in for a sheet (`None`: combat sync or a rest). An older one changes nothing.
    fn accept(&mut self, record: Arc<EntitySnapshot>, read: Option<SheetRead>) {
        let id = record.source.character_id.clone();
        let now = self.sheets.get(&id);
        let older = now.filter(|now| {
            let later = now.source.raw_fetched_at > record.source.raw_fetched_at;
            (later && self.online_ids.contains(&id)) || (read.is_some() && self.newer.contains(&id))
        });
        if let Some(now) = older.cloned() {
            // The DM asked for the file, which gets the newer sheet.
            if let Some(read @ (SheetRead::Refresh | SheetRead::Replace(_))) = read {
                self.save(Job::Sheet(now, read));
            }
            return;
        }
        // A save reads the campaign's folder, so an equal sheet needs none.
        let changed = now.is_none_or(|now| !now.same_sheet(&record));
        if read.is_none() {
            self.newer.insert(id.clone());
        }
        let save = read.or(changed.then_some(SheetRead::Automatic));
        self.errors.remove(&id);
        if let Some(row) = self.members.iter_mut().find(|m| m.id == id) {
            *row = Member::from(&*record);
        }
        self.online_ids.insert(id.clone());
        self.sheets.insert(id, record.clone());
        if let Some(read) = save {
            self.save(Job::Sheet(record, read));
        }
        self.glances_changed();
    }

    pub(crate) fn take_read(&mut self, record: Arc<EntitySnapshot>) {
        let campaign = self.remote_campaign();
        if campaign.is_none_or(|campaign| campaign == record.source.campaign_id) {
            self.accept(record, None);
        }
    }

    pub fn replace_conflict(&mut self, id: &str, shown: &[Edited]) {
        let conflict = self.conflicts.get_mut(id);
        if conflict.is_some_and(|conflict| conflict.replace(shown)) {
            self.due.push(Instant::now());
        }
    }

    fn replacing(&self) -> impl Iterator<Item = (&String, &[Edited])> {
        let conflicts = self.conflicts.iter();
        conflicts.filter_map(|(id, conflict)| Some((id, conflict.agreed()?)))
    }

    /// The roster includes members whose sheets have yet to arrive.
    pub fn member(&self, id: &str) -> Option<&Member> {
        let mut by_id = self.by_id.borrow_mut();
        let positions = by_id.get_or(self.revision.revision(), || {
            #[cfg(any(test, feature = "test-support"))]
            MEMBERS_ASKED.set(MEMBERS_ASKED.get() + self.members.len());
            let rows = self.members.iter().enumerate();
            rows.map(|(at, member)| (member.id.clone(), at)).collect()
        });
        #[cfg(any(test, feature = "test-support"))]
        MEMBERS_ASKED.set(MEMBERS_ASKED.get() + 1);
        self.members.get(*positions.get(id)?)
    }

    pub fn member_name<'a>(&'a self, id: &'a str) -> &'a str {
        self.member(id).map_or(id, |member| member.name.as_str())
    }

    pub(crate) fn fresh(&self) -> Option<&str> {
        self.fresh.as_deref()
    }

    pub(crate) fn keep_fresh(&mut self, id: String) {
        if self.fresh.as_ref() != Some(&id) {
            self.fresh = Some(id);
            self.due.push(Instant::now());
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Reader {
    pub fn wait_for_load(&mut self) {
        while let Some(saver) = self.saver.as_ref().filter(|saver| saver.left > 0) {
            let event = saver.events.recv().expect("the saver ends each save");
            self.take(event);
        }
        if let Some(rx) = self.pending.take() {
            let (tx, ready) = mpsc::channel();
            rx.iter().for_each(|event| drop(tx.send(event)));
            self.pending = Some(ready);
        }
    }

    /// The time of the last read that Splat or the DM asked for.
    pub fn last_check(&self) -> Option<Instant> {
        self.last_check
    }

    pub fn simulate_roster(&mut self, members: Vec<Member>) {
        self.hold_roster()(Ok(members));
    }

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

    pub fn loading_in_background(&self) -> bool {
        let saving = self.saver.as_ref().is_some_and(|saver| saver.left > 0);
        saving || (self.loading() && self.held_roster.strong_count() == 0)
    }
}

#[cfg(test)]
#[path = "party_support/party_sync_tests.rs"]
mod tests;
