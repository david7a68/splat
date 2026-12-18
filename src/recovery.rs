//! The two local files a window can change. Editors own the values and their
//! baselines. The window owns the timer, the checked writes and the close decision.
use crate::{SettingsForm, StateContext};
use crate::{
    design::{Status, colors, icons},
    ui_state::Store,
};
use splat_campaign::campaign::Campaign;
use splat_campaign::file_batch::{self, Written};
use splat_content::recovery::Drafts;
#[cfg(test)]
use splat_content::recovery::{Editor, Kind, key};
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
    pub at_risk: Vec<(String, crate::unsaved::CloseWork)>,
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
    Session,
    World,
    Several,
}

impl Receipt {
    fn for_drafts(drafts: &Drafts) -> Self {
        use splat_content::recovery::key;
        match drafts.len() {
            0 => Self::Empty,
            1 => match drafts.keys("").first().map(String::as_str) {
                Some(
                    kind @ (key::ENTRY_NAMES
                    | key::SLASH_NPCS
                    | key::WORLD_THREADS
                    | key::WORLD_TEXT
                    | key::SCREEN_SETTINGS),
                ) if drafts.multiple_owners(kind) => Self::Several,
                Some(key::SESSION_NOTE) => Self::Session,
                Some(splat_content::recovery::key::WORLD_TEXT) => Self::World,
                key => Self::One(key.and_then(SettingsForm::for_key)),
            },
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
    read_error: Option<String>,
    write_error: Option<String>,
}

impl File {
    pub(crate) fn saved(&self) -> bool {
        self.failure().is_none() && self.writing.is_none() && !self.drafts.changed()
    }

    pub(crate) fn at_risk(&self) -> bool {
        self.failure().is_some() && self.drafts.changed()
    }

    pub(crate) fn failure(&self) -> Option<(&str, bool)> {
        self.write_error
            .as_deref()
            .or(self.read_error.as_deref())
            .map(|error| (error, self.writing.is_some()))
    }

    fn read(store: &Store, campaign: Option<Uuid>) -> Option<Self> {
        let path = store.draft_path(campaign)?;
        let mut file = Self {
            path,
            before: None,
            drafts: Drafts::new(campaign),
            writing: None,
            receipt: Receipt::Empty,
            read_error: None,
            write_error: None,
        };
        match fs::read(&file.path) {
            Ok(bytes) => match serde_json::from_slice::<Drafts>(&bytes) {
                Ok(drafts) if drafts.campaign() == campaign => {
                    file.receipt = Receipt::for_drafts(&drafts);
                    file.drafts = drafts;
                    file.before = Some(bytes);
                }
                _ => {
                    file.read_error =
                        Some(format!("Could not read drafts in {}.", file.path.display()))
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => file.read_error = Some(splat_content::file_fault::on_read(&file.path)(e)),
        }
        Some(file)
    }

    fn accept(&mut self, result: Write) {
        self.before = result.baseline;
        self.write_error = result.error;
        if self.write_error.is_some() {
            self.drafts.retry();
        } else {
            // A checked create succeeds only after an unreadable file was moved aside.
            self.read_error = None;
            self.receipt = result.receipt;
        }
        self.writing = None;
        self.check_entries();
    }

    fn check_entries(&mut self) {
        if self.drafts.invalid() && self.read_error.is_none() {
            self.read_error = Some(format!("Check the drafts in {}.", self.path.display()));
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
            self.write_error = Some(format!("Could not save drafts in {}.", self.path.display()));
        }
    }

    /// Only a decision to leave needs to recheck a successful local save.
    /// A missing or replaced copy follows the same path as a failed write.
    pub fn confirm_copy(&mut self) {
        if self.failure().is_none()
            && !self.drafts.is_empty()
            && let Err(error) = file_batch::FileState::read(&self.path, self.before.as_deref())
                .verify(file_batch::Action::Write)
        {
            self.write_error = Some(error);
            self.drafts.retry();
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
            self.write_error = None;
            return;
        }
        let encode = self.drafts.writer();
        let path = self.path.clone();
        let receipt = Receipt::for_drafts(&self.drafts);
        let before = self.before.take();
        let write = move || {
            let bytes = match encode() {
                Ok(bytes) => bytes,
                Err(e) => {
                    return Write {
                        receipt,
                        baseline: before,
                        error: Some(format!("Could not save drafts in {}. {e}", path.display())),
                    };
                }
            };
            let result = file_batch::write(&path, before.as_deref(), &bytes);
            Write {
                receipt,
                baseline: match result {
                    Written::Done(_) => Some(bytes),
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

    /// Library drafts follow the selected campaign. Without one they live in Settings.
    pub(crate) fn active_or_global(&self) -> Option<&File> {
        self.campaign.as_ref().or(self.global.as_ref())
    }

    pub(crate) fn active_or_global_mut(&mut self) -> Option<&mut File> {
        self.campaign.as_mut().or(self.global.as_mut())
    }

    pub fn drafts_mut(&mut self) -> Option<&mut Drafts> {
        self.campaign.as_mut().map(|file| &mut file.drafts)
    }

    pub fn campaign_saved(&self) -> bool {
        self.campaign.as_ref().is_some_and(File::saved)
    }

    pub fn would_lose_campaign(&self) -> bool {
        self.campaign
            .as_ref()
            .is_some_and(|f| f.drafts.changed() || f.drafts.invalid())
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
        self.files().flat_map(|file| {
            file.write_error
                .iter()
                .chain(&file.read_error)
                .map(String::as_str)
        })
    }

    pub fn faults(&self) -> impl Iterator<Item = DraftFault<'_>> {
        self.files().filter_map(|file| {
            let (error, _) = file.failure()?;
            Some(DraftFault {
                campaign: file.drafts.campaign().is_some(),
                writing: file.write_error.is_some(),
                path: &file.path,
                reason: error,
            })
        })
    }

    fn write_failed(&self) -> bool {
        self.files().any(|file| file.write_error.is_some())
    }

    pub fn advice(&self) -> &'static str {
        if !self.write_failed() {
            "Save your open edits. Keep a copy of the draft file, check its contents and permissions, then reopen Splat."
        } else if self.files().any(|file| file.read_error.is_some()) {
            "Keep Splat open. Save your edits or copy them elsewhere while Splat retries. Keep a copy of the unreadable file and check its contents and permissions."
        } else {
            "Keep Splat open. Save your edits or copy them elsewhere. Splat retries the local draft automatically."
        }
    }

    pub(crate) fn files(&self) -> impl Iterator<Item = &File> {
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

    pub(crate) fn slow_write(&self) -> bool {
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
                    Receipt::Session => "Session draft saved locally",
                    Receipt::World => "World draft saved locally",
                    Receipt::One(_) => "Draft saved locally",
                },
                color: c.muted,
            })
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
        let editor = Editor::default();
        let edit = |file: &mut File, words: &str| {
            file.drafts
                .claim::<String>(&editor, Kind::RECORDING)
                .0
                .update(&mut file.drafts, words)
        };
        edit(file, "my prompt");
        file.save(Some(&ctx));
        assert!(recovery.status().is_none());
        recovery.finish_writes(true);
        assert_eq!(recovery.sole_saved_form(), Some(SettingsForm::Recording));
        let file = recovery.global.as_mut().unwrap();
        let writer = std::sync::Arc::new(std::sync::OnceLock::new());
        let observed = writer.clone();
        file.drafts
            .claim::<String>(&editor, Kind::RECORDING)
            .0
            .defer(&mut file.drafts, move || {
                observed.get_or_init(|| std::thread::current().id());
                "new prompt"
            });
        file.save(Some(&ctx));
        assert_eq!(recovery.status().unwrap().word, "Draft saved locally");
        // Hold a result over the next poll while a third edit arrives.
        let file = recovery.global.as_mut().unwrap();
        let pending = file.writing.as_mut().unwrap();
        let (send, receive) = std::sync::mpsc::channel();
        let result = std::mem::replace(&mut pending.result, receive)
            .recv()
            .unwrap();
        assert_ne!(
            writer.get().copied().unwrap(),
            std::thread::current().id(),
            "draft encoding runs on the writer"
        );
        edit(file, "third prompt");
        file.save(Some(&ctx));
        assert_eq!(recovery.status().unwrap().word, "Saving draft");
        assert_eq!(recovery.sole_saved_form(), None);
        send.send(result).unwrap();
        recovery.global.as_mut().unwrap().save(None);
        let mut reopened = File::read(&store, None).unwrap();
        assert_eq!(
            reopened
                .drafts
                .claim::<String>(&editor, Kind::RECORDING)
                .1
                .as_deref(),
            Some("third prompt")
        );
        // Saving the World file should leave a receipt for the unrelated Session draft.
        let mut recovery = Recovery {
            campaign: File::read(&store, Some(Uuid::from_u128(1))),
            ..Default::default()
        };
        let file = recovery.campaign.as_mut().unwrap();
        file.drafts
            .claim::<String>(&editor, Kind::WORLD_TEXT)
            .0
            .update(&mut file.drafts, "Local text");
        file.save(None);
        assert_eq!(recovery.status().unwrap().word, "World draft saved locally");
        let file = recovery.campaign.as_mut().unwrap();
        file.drafts
            .open(&editor, Kind::WORLD_TEXT)
            .unwrap()
            .unchanged(&mut file.drafts);
        file.drafts
            .claim::<String>(&editor, Kind::SESSION_NOTE)
            .0
            .update(&mut file.drafts, "The party waits");
        file.save(None);
        assert_eq!(recovery.status().unwrap().word, "Drafts saved locally");
        let file = recovery.campaign.as_mut().unwrap();
        file.drafts
            .open(&editor, Kind::WORLD_TEXT)
            .unwrap()
            .resolved(&mut file.drafts);
        file.drafts
            .open(&editor, Kind::SESSION_NOTE)
            .unwrap()
            .unchanged(&mut file.drafts);
        file.save(None);
        assert_eq!(
            recovery.status().unwrap().word,
            "Session draft saved locally"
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
        let editor = Editor::default();
        let first = |drafts: &mut Drafts| drafts.claim::<String>(&editor, Kind::SESSION_SCENES);
        let other = |drafts: &mut Drafts| drafts.claim::<u32>(&editor, Kind::WORLD_NPC);
        let incomplete = serde_json::json!([Uuid::from_u128(3), "Note.md", {
            "source": "original", "displaced": false, "words": "keep these words"
        }]);
        file.drafts
            .claim::<serde_json::Value>(&editor, Kind::SESSION_NOTE)
            .0
            .update(&mut file.drafts, &incomplete);
        first(&mut file.drafts)
            .0
            .update(&mut file.drafts, "first draft");
        other(&mut file.drafts).0.update(&mut file.drafts, 42);
        file.save(Some(&StateContext::new()));
        other(&mut file.drafts).0.resolved(&mut file.drafts);
        file.save(None);
        assert!(file.failure().is_none());
        assert!(File::read(&store, b).unwrap().drafts.is_empty());
        let mut window = Recovery::default();
        window.open(&store, Some(&campaign));
        let drafts = window.drafts_mut().unwrap();
        first(drafts).0.unchanged(drafts);
        drafts.finish();
        assert!(!window.follow(&store, Some(&campaign)));
        assert!(window.drafts_mut().unwrap().is_open(key::SESSION_SCENES));
        campaign.path = dir.path().join("moved");
        assert!(window.follow(&store, Some(&campaign)));
        let mut reopened = window.campaign.unwrap();
        assert_eq!(
            first(&mut reopened.drafts).1.as_deref(),
            Some("first draft")
        );
        assert_eq!(other(&mut reopened.drafts).1, None);
        // A bad entry must survive another editor's successful write. That
        // success cannot clear the warning or turn the bad entry into a default.
        let mut mixed = File::read(&store, a).unwrap();
        let (note, work) = mixed
            .drafts
            .claim::<(Uuid, PathBuf, splat_content_ui::note_draft::Backup)>(
                &editor,
                Kind::SESSION_NOTE,
            );
        assert!(work.is_none());
        note.resolved(&mut mixed.drafts);
        mixed
            .drafts
            .claim::<String>(&editor, Kind::WORLD_NPC)
            .0
            .update(&mut mixed.drafts, "more words");
        mixed.save(None);
        assert!(mixed.failure().is_some());
        let mut intact = File::read(&store, a).unwrap();
        assert_eq!(
            intact
                .drafts
                .claim::<serde_json::Value>(&editor, Kind::SESSION_NOTE)
                .1,
            Some(incomplete)
        );
        assert_eq!(
            intact
                .drafts
                .claim::<String>(&editor, Kind::WORLD_NPC)
                .1
                .as_deref(),
            Some("more words")
        );
        assert_eq!(first(&mut intact.drafts).1.as_deref(), Some("first draft"));
        fs::write(&file.path, "outside").unwrap();
        first(&mut reopened.drafts)
            .0
            .update(&mut reopened.drafts, "new words");
        reopened.save(None);
        assert!(reopened.failure().is_some() && reopened.drafts.changed());
        let mut unread = File::read(&store, a).unwrap();
        first(&mut unread.drafts)
            .0
            .update(&mut unread.drafts, "local edit");
        unread.save(None);
        window.campaign = Some(unread);
        assert!(window.advice().contains("unreadable file"));
        let unread = window.campaign.as_mut().unwrap();
        first(&mut unread.drafts).0.resolved(&mut unread.drafts);
        unread.save(None);
        assert_eq!(window.status().unwrap().word, NOT_READ);
        assert_eq!(fs::read_to_string(&file.path).unwrap(), "outside");
    }
}
