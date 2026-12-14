//! The two local files a window can change. Editors own the values and their
//! baselines. The window owns the timer, the checked writes and the close decision.
use crate::StateContext;
use crate::{
    design::{Status, colors, icons},
    ui_state::Store,
};
use splat_campaign::campaign::Campaign;
use splat_campaign::file_batch::{self, Written};
use splat_content::recovery::{Drafts, key};
use std::{
    fs,
    path::PathBuf,
    sync::mpsc::{Receiver, TryRecvError},
};
use uuid::Uuid;

#[derive(Default)]
pub(crate) struct Recovery {
    pub global: Option<File>,
    pub campaign: Option<File>,
    owner: Option<(Uuid, PathBuf)>,
    pub next: f64,
    pub ready: (bool, bool),
}

struct Write {
    baseline: Option<Vec<u8>>,
    error: Option<String>,
    receipt: Receipt,
}

/// What the last successful write covered. A new edit can belong to a different
/// form even when the number of drafts stays the same.
#[derive(Clone, Copy)]
enum Receipt {
    Empty,
    One(Option<SettingsForm>),
    Several,
}

impl Receipt {
    fn for_drafts(drafts: &Drafts) -> Self {
        match drafts.len() {
            0 => Self::Empty,
            1 => Self::One(drafts.keys("").first().and_then(|key| {
                SettingsForm::ALL
                    .into_iter()
                    .find(|form| CloseWork::Settings(*form).owns(key))
            })),
            _ => Self::Several,
        }
    }
}

struct PendingWrite {
    result: Receiver<Write>,
    /// The last write was still running at the next one-second poll.
    slow: bool,
}

pub(crate) const NOT_SAVED: &str = "Draft not saved";
pub(crate) const NOT_READ: &str = "Draft not read";

enum Problem {
    Read(String),
    Write(String),
}

impl Problem {
    fn words(&self) -> &str {
        match self {
            Self::Read(reason) | Self::Write(reason) => reason,
        }
    }
}

pub(crate) struct DraftFault<'a> {
    pub campaign: bool,
    pub writing: bool,
    pub path: &'a std::path::Path,
    pub reason: &'a str,
}

pub(crate) struct File {
    path: PathBuf,
    before: Option<Vec<u8>>,
    pub drafts: Drafts,
    writing: Option<PendingWrite>,
    receipt: Receipt,
    error: Option<Problem>,
}

impl File {
    fn read(store: &Store, campaign: Option<Uuid>) -> Option<Self> {
        let path = store.draft_path(campaign)?;
        let mut file = Self {
            path,
            before: None,
            drafts: Drafts::new(campaign),
            writing: None,
            receipt: Receipt::Empty,
            error: None,
        };
        match fs::read(&file.path) {
            Ok(bytes) => match serde_json::from_slice::<Drafts>(&bytes) {
                Ok(drafts) if drafts.campaign() == campaign => {
                    file.receipt = Receipt::for_drafts(&drafts);
                    file.drafts = drafts;
                    file.before = Some(bytes);
                }
                _ => {
                    file.error = Some(Problem::Read(format!(
                        "Could not read drafts in {}.",
                        file.path.display()
                    )))
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                file.error = Some(Problem::Read(splat_content::file_fault::on_read(
                    &file.path,
                )(e)))
            }
        }
        Some(file)
    }

    fn accept(&mut self, result: Write) {
        self.before = result.baseline;
        self.error = result.error.map(Problem::Write);
        if self.error.is_some() {
            self.drafts.retry();
        } else {
            self.receipt = result.receipt;
        }
        self.writing = None;
        self.check_entries();
    }

    fn check_entries(&mut self) {
        if self.drafts.invalid() && self.error.is_none() {
            self.error = Some(Problem::Read(format!(
                "Check the drafts in {}.",
                self.path.display()
            )));
        }
    }

    /// A timer write runs off the UI thread. A checkpoint, campaign switch
    /// or close waits for that one result before using its file baseline.
    pub fn finish_write(&mut self, wait: bool) {
        let Some(pending) = &self.writing else { return };
        let rx = &pending.result;
        let result = match rx.try_recv() {
            Err(TryRecvError::Empty) if !wait => return,
            Ok(result) => Some(result),
            Err(_) => rx.recv().ok(),
        };
        if let Some(result) = result {
            self.accept(result);
        } else {
            self.writing = None;
            self.drafts.retry();
            self.error = Some(Problem::Write(format!(
                "Could not save drafts in {}.",
                self.path.display()
            )));
        }
    }

    pub fn save(&mut self, background: Option<&StateContext>) {
        self.finish_write(background.is_none());
        self.drafts.finish();
        self.check_entries();
        if let Some(pending) = &mut self.writing {
            // Keep collecting the latest edits without blocking the UI on a slow disk.
            pending.slow = true;
            return;
        }
        if !self.drafts.changed() {
            return;
        }
        if self.before.is_none() && self.drafts.is_empty() {
            // The editor saved its file after the first local write failed.
            self.drafts.saved();
            self.receipt = Receipt::Empty;
            self.error = None;
            return;
        }
        let bytes = match serde_json::to_vec(&self.drafts) {
            Ok(bytes) => bytes,
            Err(e) => {
                self.error = Some(Problem::Write(format!(
                    "Could not save drafts in {}. {e}",
                    self.path.display()
                )));
                return;
            }
        };
        let path = self.path.clone();
        let receipt = Receipt::for_drafts(&self.drafts);
        let before = self.before.take();
        let write = move || {
            let result = file_batch::write(&path, before.as_deref(), &bytes);
            Write {
                receipt,
                baseline: match result {
                    Written::Done(_) | Written::Unsynced(..) => Some(bytes),
                    _ => before,
                },
                error: result.words(&path),
            }
        };
        self.drafts.saved();
        if let Some(ctx) = background {
            self.writing = Some(PendingWrite {
                result: ctx.background(write),
                slow: false,
            });
        } else {
            self.accept(write());
        }
    }
}

impl Recovery {
    pub fn open(&mut self, store: &Store, campaign: Option<&Campaign>) {
        self.global = File::read(store, None);
        self.follow(store, campaign);
    }

    /// A move keeps the campaign id but reopens its editors. Offer those editors
    /// their drafts again, just as after a restart.
    pub fn follow(&mut self, store: &Store, campaign: Option<&Campaign>) -> bool {
        let changed =
            self.owner.as_ref().map(|(id, root)| (*id, root)) != campaign.map(|c| (c.id, &c.path));
        self.finish_writes(changed);
        if changed {
            self.owner = campaign.map(|c| (c.id, c.path.clone()));
            self.campaign = campaign.and_then(|c| File::read(store, Some(c.id)));
        }
        changed
    }

    pub fn drafts_mut(&mut self) -> Option<&mut Drafts> {
        self.campaign.as_mut().map(|file| &mut file.drafts)
    }

    pub fn campaign_saved(&self) -> bool {
        self.campaign.as_ref().is_some_and(|file| {
            file.error.is_none() && file.writing.is_none() && !file.drafts.changed()
        })
    }

    pub fn would_lose_campaign(&self) -> bool {
        self.campaign
            .as_ref()
            .is_some_and(|f| f.drafts.changed() || f.drafts.invalid())
    }

    /// The close prompt lists direct writes still awaiting a decision. End
    /// only their fallback copies. Successfully kept forms stay recoverable.
    fn discard_failed_writes(&mut self, items: &[(String, CloseWork)]) {
        let Some(file) = &mut self.campaign else {
            return;
        };
        for (_, work) in items {
            let Some(key) = work.fallback() else { continue };
            if file.drafts.is_open(key) {
                file.drafts.keep::<()>(key, None);
            }
        }
        file.save(None);
    }

    pub fn finish_writes(&mut self, wait: bool) {
        for file in self.global.iter_mut().chain(&mut self.campaign) {
            file.finish_write(wait);
        }
    }

    pub fn error(&self) -> Option<&str> {
        self.errors().next()
    }

    pub fn errors(&self) -> impl Iterator<Item = &str> {
        self.files()
            .filter_map(|file| file.error.as_ref().map(Problem::words))
    }

    pub fn faults(&self) -> impl Iterator<Item = DraftFault<'_>> {
        self.files().filter_map(|file| {
            let error = file.error.as_ref()?;
            Some(DraftFault {
                campaign: file.drafts.campaign().is_some(),
                writing: matches!(error, Problem::Write(_)),
                path: &file.path,
                reason: error.words(),
            })
        })
    }

    fn write_failed(&self) -> bool {
        self.files()
            .any(|file| matches!(file.error, Some(Problem::Write(_))))
    }

    pub fn advice(&self) -> &'static str {
        if !self.write_failed() {
            "Save your open edits. Keep a copy of the draft file, check its contents and permissions, then reopen Splat."
        } else if self
            .files()
            .any(|file| matches!(file.error, Some(Problem::Read(_))))
        {
            "Keep Splat open. Save your edits or copy them elsewhere while Splat retries. Keep a copy of the unreadable file and check its contents and permissions."
        } else {
            "Keep Splat open. Save your edits or copy them elsewhere. Splat retries the local draft automatically."
        }
    }

    fn files(&self) -> impl Iterator<Item = &File> {
        self.global.iter().chain(&self.campaign)
    }

    fn receipt(&self) -> Receipt {
        self.files()
            .fold(Receipt::Empty, |prior, file| match (prior, file.receipt) {
                (Receipt::Empty, current) => current,
                (_, Receipt::Empty) => prior,
                _ => Receipt::Several,
            })
    }

    fn slow_write(&self) -> bool {
        self.files()
            .any(|file| file.writing.as_ref().is_some_and(|pending| pending.slow))
    }

    /// Only combine a draft link with its own local save receipt.
    pub fn sole_saved_form(&self) -> Option<SettingsForm> {
        match self.receipt() {
            Receipt::One(form) if self.error().is_none() && !self.slow_write() => form,
            _ => None,
        }
    }

    pub fn status(&self) -> Option<Status<'static>> {
        let c = colors();
        if self.error().is_some() {
            Some(Status {
                icon: icons::ERROR,
                word: if self.write_failed() {
                    NOT_SAVED
                } else {
                    NOT_READ
                },
                color: c.document.invalid,
            })
        } else if self.slow_write() {
            Some(Status {
                icon: icons::BUSY,
                word: "Saving draft",
                color: c.muted,
            })
        } else {
            Some(Status {
                icon: icons::DRAFT,
                word: match self.receipt() {
                    Receipt::Empty => return None,
                    Receipt::Several => "Drafts saved locally",
                    Receipt::One(_) => "Draft saved locally",
                },
                color: c.muted,
            })
        }
    }
}

use crate::{CloseState, CloseWork, SettingsForm, Splat, sessions::page::CloseWork as Session};

/// Only a decision on the current prompt can retire fallback copies. No
/// approval follows a campaign switch or a change of warnings during Apply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CloseReview {
    opening: crate::design::memo::Revision,
    campaign: Option<Uuid>,
    items: Vec<(String, CloseWork)>,
    saved_party: bool,
}

impl CloseReview {
    pub fn read(app: &Splat) -> Option<Self> {
        let CloseState::Prompt(opening) = app.close_state else {
            return None;
        };
        let items = app.unsaved_items();
        let saved_party = app.recovery.campaign_saved()
            && items
                .iter()
                .any(|(_, work)| matches!(work, CloseWork::PartySync));
        Some(Self {
            opening,
            campaign: app.campaigns.active_id(),
            items,
            saved_party,
        })
    }

    pub fn items(&self) -> &[(String, CloseWork)] {
        &self.items
    }

    pub fn saved_party(&self) -> bool {
        self.saved_party
    }

    pub fn resume(&self) -> Option<CloseWork> {
        self.items
            .iter()
            .map(|(_, work)| *work)
            .find(|work| work.loses_on_close(self.saved_party))
            .or_else(|| self.items.first().map(|(_, work)| *work))
    }

    pub fn current(&self, app: &Splat) -> bool {
        !self.items.is_empty() && Self::read(app).as_ref() == Some(self)
    }

    /// Only the wait itself can supply an approval. A cancelled wait and
    /// a stale button have no way to revive an earlier close decision.
    pub fn finish_wait(app: &mut Splat) -> bool {
        let CloseState::AfterApply(saved) = &mut app.close_state else {
            return false;
        };
        let Some(review) = saved.take() else {
            app.close_state = CloseState::Open;
            return false;
        };
        app.close_state = CloseState::Prompt(review.opening);
        review.discard(app)
    }

    pub fn discard(&self, app: &mut Splat) -> bool {
        if !self.current(app) {
            return false;
        }
        if app.campaign_content.applying() {
            app.close_state = CloseState::AfterApply(Some(Box::new(self.clone())));
            return false;
        }
        app.recovery.discard_failed_writes(&self.items);
        true
    }
}

impl CloseWork {
    pub(crate) fn loses_on_close(self, saved_party: bool) -> bool {
        match self {
            Self::Background | Self::PartyInventory | Self::PartyAction => false,
            Self::PartySync => !saved_party,
            Self::Sync { loses } => loses,
            _ => true,
        }
    }

    fn fallback(self) -> Option<&'static str> {
        match self {
            Self::Session(Session::Note) => Some(key::SESSION_NOTE),
            Self::Session(Session::Template) => Some(key::TEMPLATE_BODY),
            Self::Timeline => Some(key::TIMELINE_FAILED),
            Self::World(_) | Self::Lookup(_) => Some(key::WORLD_TEXT),
            _ => None,
        }
    }

    /// A failed direct write, a running operation or unconfirmed sync still needs a decision.
    fn owns(self, key: &str) -> bool {
        match self {
            Self::AddCampaign => key == key::CAMPAIGN_ADD,
            Self::Library => key.starts_with(key::LIBRARY_SOURCE),
            Self::Settings(form) => match form {
                SettingsForm::CampaignDetails => key.starts_with(key::CAMPAIGN_DETAILS),
                SettingsForm::Recording => key == key::RECORDING,
                SettingsForm::Packages => key == key::PACKAGE_CHOICES,
                SettingsForm::RunSettings | SettingsForm::CombatFolder(_) => {
                    key == key::RUN_SETTINGS
                }
                SettingsForm::SessionFolder => key == key::SESSION_FOLDER,
            },
            Self::Session(Session::Form) => key == key::SESSION_FORM,
            Self::Session(Session::NewTemplate) => key == key::SESSION_TEMPLATE,
            Self::Session(Session::Scene) => key == key::SESSION_SCENES,
            Self::WorldNpc => key == key::WORLD_NPC,
            Self::LookupNpc => key == key::LOOKUP_NPC,
            Self::World(_) => key == key::WORLD_READER,
            Self::Lookup(_) => key == key::LOOKUP_READER,
            Self::Character => key == key::PARTY_CHARACTER,
            Self::WorldRepair => key == key::WORLD_REPAIRS,
            Self::CampaignRepair => key == key::PACKAGE_REPAIRS,
            Self::EncounterDraft => key == key::ENCOUNTERS,
            Self::Session(Session::Note | Session::Template)
            | Self::SessionFiles
            | Self::Entry
            | Self::Packages
            | Self::RecordingKey
            | Self::Run
            | Self::Sync { .. }
            | Self::Timeline
            | Self::PartyAction
            | Self::PartyInventory
            | Self::PartySync
            | Self::Recovery
            | Self::Background => false,
        }
    }
}

impl Splat {
    pub(crate) fn check_recovery(&self, items: &mut Vec<(String, CloseWork)>) {
        for file in self.recovery.files() {
            if let Some(error) = &file.error {
                if file.drafts.changed() && file.drafts.is_open(key::CAMPAIGN_ADD) {
                    items.push((
                        "The new campaign name or folder is not saved.".to_owned(),
                        CloseWork::AddCampaign,
                    ));
                }
                if (file.drafts.changed() || file.writing.is_some())
                    && (file.drafts.open_keys().next().is_none()
                        || file
                            .drafts
                            .open_keys()
                            .any(|key| !items.iter().any(|(_, work)| work.owns(key))))
                    || file.drafts.invalid()
                {
                    items.push((error.words().to_owned(), CloseWork::Recovery));
                }
                continue;
            }
            items.retain(|(_, work)| {
                use crate::world::texts::Place;
                let direct = match work {
                    CloseWork::World(id) => {
                        self.world_page.reader.texts().unsaved_at(*id, Place::World)
                    }
                    CloseWork::Lookup(id) => {
                        self.lookup.reader.texts().unsaved_at(*id, Place::Lookup)
                    }
                    _ => false,
                };
                direct || !file.drafts.open_keys().any(|key| work.owns(key))
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draft_progress_waits_for_a_slow_write_and_never_promises_the_first_save() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().join("ui.json"));
        let mut recovery = Recovery::default();
        recovery.open(&store, None);
        let ctx = StateContext::new();
        let file = recovery.global.as_mut().unwrap();
        file.drafts.keep(key::RECORDING, Some("my prompt"));
        file.save(Some(&ctx));
        assert!(recovery.status().is_none());
        recovery.finish_writes(true);
        assert_eq!(recovery.sole_saved_form(), Some(SettingsForm::Recording));
        let file = recovery.global.as_mut().unwrap();
        file.drafts.keep(key::RECORDING, Some("new prompt"));
        file.save(Some(&ctx));
        assert_eq!(recovery.status().unwrap().word, "Draft saved locally");
        // Hold a result over the next poll while a third edit arrives.
        let file = recovery.global.as_mut().unwrap();
        let pending = file.writing.as_mut().unwrap();
        let (send, receive) = std::sync::mpsc::channel();
        let result = std::mem::replace(&mut pending.result, receive)
            .recv()
            .unwrap();
        file.drafts.keep(key::RECORDING, Some("third prompt"));
        file.save(Some(&ctx));
        assert_eq!(recovery.status().unwrap().word, "Saving draft");
        assert_eq!(recovery.sole_saved_form(), None);
        send.send(result).unwrap();
        recovery.global.as_mut().unwrap().save(None);
        let mut reopened = File::read(&store, None).unwrap();
        assert_eq!(
            reopened.drafts.restore::<String>(key::RECORDING).as_deref(),
            Some("third prompt")
        );
    }

    #[test]
    fn character_recovery_only_clears_its_own_close_warning() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().join("ui.json"));
        let campaign = Campaign::local(Uuid::from_u128(1), "First", dir.path().join("first"));
        let mut app = Splat::default();
        app.recovery.open(&store, Some(&campaign));
        let file = app.recovery.campaign.as_mut().unwrap();
        file.drafts.keep(key::PARTY_CHARACTER, Some("Ael"));
        file.save(None);
        assert!(app.recovery.campaign_saved());
        assert_eq!(app.recovery.status().unwrap().word, "Draft saved locally");
        let file = app.recovery.campaign.as_mut().unwrap();
        // Both editors are still open at the next checkpoint.
        file.drafts.unchanged(key::PARTY_CHARACTER);
        file.drafts.keep(key::WORLD_NPC, Some("Mae"));
        file.save(None);
        assert_eq!(app.recovery.status().unwrap().word, "Drafts saved locally");
        use CloseWork::{Background, Character, PartyAction, PartyInventory, PartySync};
        let mut items = vec![
            (String::new(), Character),
            (String::new(), PartyInventory),
            (String::new(), PartyAction),
            (String::new(), PartySync),
            (String::new(), Background),
        ];
        app.check_recovery(&mut items);
        assert!(matches!(
            items.as_slice(),
            [
                (_, PartyInventory),
                (_, PartyAction),
                (_, PartySync),
                (_, Background)
            ]
        ));
        assert!(!items.iter().any(|(_, work)| work.loses_on_close(true)));
        assert!(items.iter().any(|(_, work)| work.loses_on_close(false)));
        assert!(Character.loses_on_close(true));
        app.close_state = CloseState::Prompt(crate::design::memo::Revised::new(()).revision());
        let mut shown = CloseReview::read(&app).unwrap();
        shown.saved_party = true;
        shown.items = items;
        shown.items.push((String::new(), CloseWork::Timeline));
        assert!(
            matches!(shown.resume(), Some(CloseWork::Timeline)),
            "Keep editing leads to the draft at risk before a saved sheet"
        );
        assert!(
            !shown.current(&app),
            "a change in the warnings ends the decision"
        );
    }

    #[test]
    #[allow(
        clippy::disallowed_methods,
        reason = "the test makes an outside edit to a temporary draft file"
    )]
    fn local_writes_isolate_campaigns_and_preserve_outside_changes() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().join("ui.json"));
        let mut campaign = Campaign::local(Uuid::from_u128(1), "First", dir.path().join("first"));
        let a = Some(campaign.id);
        let b = Some(Uuid::from_u128(2));
        let mut file = File::read(&store, a).unwrap();
        file.drafts.keep("first", Some("first draft"));
        file.drafts.keep("other", Some(42));
        file.save(Some(&StateContext::new()));
        file.drafts.keep::<()>("other", None);
        file.save(None);
        assert!(file.error.is_none());
        assert!(File::read(&store, b).unwrap().drafts.is_empty());
        let mut window = Recovery::default();
        window.open(&store, Some(&campaign));
        let drafts = window.drafts_mut().unwrap();
        drafts.keep("first", Some("first draft"));
        drafts.finish();
        assert!(!window.follow(&store, Some(&campaign)));
        assert!(window.drafts_mut().unwrap().is_open("first"));
        campaign.path = dir.path().join("moved");
        assert!(window.follow(&store, Some(&campaign)));
        let mut reopened = window.campaign.unwrap();
        assert_eq!(
            reopened.drafts.restore::<String>("first").as_deref(),
            Some("first draft")
        );
        assert_eq!(reopened.drafts.restore::<u32>("other"), None);
        // A bad entry must survive another editor's successful write. That
        // success cannot clear the warning or turn the bad entry into a default.
        let mut mixed = File::read(&store, a).unwrap();
        assert!(mixed.drafts.restore::<u32>("first").is_none());
        mixed.drafts.keep("other", Some("more words"));
        mixed.save(None);
        assert!(mixed.error.is_some());
        let mut intact = File::read(&store, a).unwrap();
        assert_eq!(
            intact.drafts.restore::<String>("other").as_deref(),
            Some("more words")
        );
        assert_eq!(
            intact.drafts.restore::<String>("first").as_deref(),
            Some("first draft")
        );
        fs::write(&file.path, "outside").unwrap();
        reopened.drafts.keep("first", Some("new words"));
        reopened.save(None);
        assert!(reopened.error.is_some() && reopened.drafts.changed());
        assert_eq!(fs::read_to_string(&file.path).unwrap(), "outside");
    }
}
