//! The local draft files: one for the campaign, one for Settings and a Library with no campaign.
use crate::design::{Status, colors, icons};
use crate::{SettingsForm, StateContext, ui_state::Store};
use splat_campaign::{campaign::Campaign, file_batch};
use splat_content::recovery::{Drafts, key};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use uuid::Uuid;

#[derive(Default)]
pub(crate) struct Recovery {
    pub global: Option<File>,
    pub campaign: Option<File>,
    owner: Option<(Uuid, PathBuf)>,
    pub next: f64,
    pub ready: (bool, bool),
    pub at_risk: crate::unsaved::Lines,
}

struct Written {
    bytes: Option<Vec<u8>>,
    error: Option<String>,
    held: Held,
}

type Held = (usize, Option<String>);

fn held(drafts: &Drafts) -> Held {
    const SHARED: [&str; 5] = [
        key::ENTRY_NAMES,
        key::SLASH_NPCS,
        key::WORLD_THREADS,
        key::WORLD_TEXT,
        key::SCREEN_SETTINGS,
    ];
    match &*drafts.keys("") {
        [key] if !SHARED.contains(&key.as_str()) || !drafts.multiple_owners(key) => {
            (1, Some(key.clone()))
        }
        [_] => (2, None),
        keys => (keys.len(), None),
    }
}

pub(crate) const NOT_SAVED: &str = "Draft not saved";
pub(crate) const NOT_READ: &str = "Draft not read";

pub(crate) struct File {
    pub path: PathBuf,
    before: Option<Vec<u8>>,
    pub drafts: Drafts,
    /// The write that runs now, and whether it outlasted a check.
    writing: Option<(Receiver<Written>, bool)>,
    held: Held,
    read_error: Option<String>,
    write_error: Option<String>,
    /// The forms whose old drafts could not be read. New drafts are saved as usual.
    pub unread: Option<String>,
}

impl File {
    pub(crate) fn saved(&self) -> bool {
        self.failure().is_none() && self.writing.is_none() && !self.drafts.changed()
    }

    pub(crate) fn at_risk(&self) -> bool {
        self.failure().is_some() && self.drafts.changed()
    }

    pub(crate) fn failure(&self) -> Option<(&str, bool)> {
        let error = self.write_error.as_ref().or(self.read_error.as_ref())?;
        Some((error, self.writing.is_some()))
    }

    fn read(store: &Store, campaign: Option<Uuid>) -> Option<Self> {
        let mut file = Self {
            path: store.draft_path(campaign)?,
            before: None,
            drafts: Drafts::new(campaign),
            writing: None,
            held: (0, None),
            read_error: None,
            write_error: None,
            unread: None,
        };
        match std::fs::read(&file.path) {
            Ok(bytes) => match serde_json::from_slice::<Drafts>(&bytes) {
                Ok(drafts) if drafts.campaign() == campaign => {
                    file.held = held(&drafts);
                    file.drafts = drafts;
                    file.before = Some(bytes);
                }
                _ => {
                    file.read_error =
                        Some(format!("Could not read drafts in {}.", file.path.display()));
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                file.read_error = Some(splat_content::file_fault::on_read(&file.path)(error));
            }
        }
        Some(file)
    }

    fn accept(&mut self, written: Written) {
        self.writing = None;
        self.before = written.bytes;
        self.write_error = written.error;
        if self.write_error.is_some() {
            self.drafts.retry();
        } else {
            // The write takes the place of nothing: someone moved the unreadable file away.
            self.read_error = None;
            self.held = written.held;
        }
    }

    pub fn finish_write(&mut self, wait: bool) {
        let Some((result, _)) = &self.writing else {
            return;
        };
        let written = match result.try_recv() {
            Err(TryRecvError::Empty) if !wait => return,
            Err(TryRecvError::Empty) => result.recv().ok(),
            result => result.ok(),
        };
        let lost = || Written {
            bytes: None,
            error: Some(format!("Could not save drafts in {}.", self.path.display())),
            held: (0, None),
        };
        let written = written.unwrap_or_else(lost);
        self.accept(written);
    }

    /// Before a close or a switch: a copy that is gone or replaced is a failed write.
    pub fn confirm_copy(&mut self) {
        if self.failure().is_none()
            && !self.drafts.is_empty()
            && let Err(why) = file_batch::holds(&self.path, self.before.as_deref())
        {
            self.write_error = Some(why.words(&self.path));
            self.drafts.retry();
        }
    }

    pub fn save(&mut self, background: Option<&StateContext>) {
        self.finish_write(background.is_none());
        self.drafts.finish();
        let forms = self.drafts.unread_forms().join(", ");
        self.unread = (!forms.is_empty()).then(|| {
            let path = self.path.display();
            format!("Splat cannot read the last draft of: {forms}. Its text is kept in {path}.")
        });
        if let Some((_, slow)) = &mut self.writing {
            *slow = true;
            return;
        }
        if !self.drafts.changed() {
            return;
        }
        if self.before.is_none() && self.drafts.is_empty() {
            self.drafts.saved();
            self.held = (0, None);
            self.write_error = None;
            return;
        }
        let (encode, path) = (self.drafts.writer(), self.path.clone());
        let (held, before) = (held(&self.drafts), self.before.take());
        let write = move || {
            let not_saved = |why| format!("Could not save drafts in {}. {why}", path.display());
            let (bytes, fault) = encode();
            let result = bytes
                .map_err(|error| not_saved(error.to_string()))
                .and_then(|bytes| {
                    file_batch::write(&path, before.as_deref(), &bytes)
                        .map(|_| bytes)
                        .map_err(|why| why.words(&path))
                });
            let (bytes, error) = match result {
                Ok(bytes) => (Some(bytes), fault.map(not_saved)),
                Err(error) => (before, Some(error)),
            };
            Written { bytes, error, held }
        };
        self.drafts.saved();
        match background {
            Some(ctx) => self.writing = Some((ctx.background(write), false)),
            None => self.accept(write()),
        }
    }
}

impl Recovery {
    pub fn open(&mut self, store: &Store, campaign: Option<&Campaign>) {
        self.global = File::read(store, None);
        self.follow(store, campaign);
    }

    /// Read the open campaign's file. A folder that moved opens its editors again, so it also
    /// offers them their drafts again.
    pub fn follow(&mut self, store: &Store, campaign: Option<&Campaign>) -> bool {
        let owner = self.owner.as_ref().map(|(id, root)| (*id, root));
        let changed = owner != campaign.map(|campaign| (campaign.id, &campaign.path));
        self.finish_writes(changed);
        if changed {
            self.owner = campaign.map(|campaign| (campaign.id, campaign.path.clone()));
            self.campaign = campaign.and_then(|campaign| File::read(store, Some(campaign.id)));
        }
        changed
    }

    /// The Library's drafts: with the campaign, or with Settings while none is open.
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
        let file = self.campaign.as_ref();
        file.is_some_and(|file| file.drafts.changed())
    }

    pub(crate) fn files(&self) -> impl Iterator<Item = &File> {
        self.global.iter().chain(&self.campaign)
    }

    pub(crate) fn files_mut(&mut self) -> impl Iterator<Item = &mut File> {
        self.global.iter_mut().chain(&mut self.campaign)
    }

    pub fn finish_writes(&mut self, wait: bool) {
        self.files_mut().for_each(|file| file.finish_write(wait));
    }

    pub fn errors(&self) -> impl Iterator<Item = &str> {
        self.files()
            .flat_map(|file| [&file.write_error, &file.read_error, &file.unread])
            .flatten()
            .map(String::as_str)
    }

    pub fn failed(&self) -> bool {
        self.files().any(|file| file.failure().is_some())
    }

    fn write_failed(&self) -> bool {
        self.files().any(|file| file.write_error.is_some())
    }

    pub fn advice(&self) -> &'static str {
        if self.write_failed() {
            "Keep Splat open. Save your edits or copy them elsewhere. Splat retries the draft files automatically."
        } else if !self.failed() {
            "Splat saves your new drafts as usual. Open the draft file to copy the old text."
        } else {
            "Save your open edits. Keep a copy of the draft file, check its contents and permissions, then reopen Splat."
        }
    }

    pub(crate) fn slow_write(&self) -> bool {
        self.files()
            .any(|file| matches!(file.writing, Some((_, true))))
    }

    pub fn sole_saved_form(&self) -> Option<SettingsForm> {
        let mut held = self
            .files()
            .map(|file| &file.held)
            .filter(|held| held.0 > 0);
        let sole = held.next().filter(|_| held.next().is_none())?;
        SettingsForm::for_key(sole.1.as_ref()?).filter(|_| !self.failed() && !self.slow_write())
    }

    pub fn status(&self) -> Option<Status<'static>> {
        let c = colors();
        let status = |icon, word, color| Some(Status { icon, word, color });
        if self.errors().next().is_some() {
            let word = if self.write_failed() {
                NOT_SAVED
            } else {
                NOT_READ
            };
            return status(icons::ERROR, word, c.document.invalid);
        }
        if self.slow_write() {
            return status(icons::BUSY, "Saving draft", c.muted);
        }
        match self.files().map(|file| file.held.0).sum() {
            0usize => None,
            1 => status(icons::DRAFT, "Draft saved locally", c.muted),
            _ => status(icons::DRAFT, "Drafts saved locally", c.muted),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use splat_content::recovery::{Editor, Kind};
    use std::fs;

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
        let result = std::mem::replace(&mut pending.0, receive).recv().unwrap();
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
        assert_eq!(recovery.status().unwrap().word, "Draft saved locally");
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
        assert_eq!(recovery.status().unwrap().word, "Draft saved locally");
        // Words that cannot be encoded: the file keeps its last copy, and the DM hears of it.
        let file = recovery.campaign.as_mut().unwrap();
        file.drafts
            .open(&editor, Kind::SESSION_NOTE)
            .unwrap()
            .update(
                &mut file.drafts,
                std::collections::BTreeMap::from([((), "")]),
            );
        file.save(None);
        assert!(file.at_risk());
        assert_eq!(recovery.status().unwrap().word, NOT_SAVED);
        let mut reopened = File::read(&store, Some(Uuid::from_u128(1))).unwrap();
        let kept = reopened.drafts.claim::<String>(&editor, Kind::SESSION_NOTE);
        assert_eq!(kept.1.as_deref(), Some("The party waits"));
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
        // An entry in an older form moves aside. Its editor saves new words, and the DM hears
        // where the old ones are.
        let mut mixed = File::read(&store, a).unwrap();
        let (note, work) = mixed
            .drafts
            .claim::<(Uuid, PathBuf, splat_content_ui::note_draft::Backup)>(
                &editor,
                Kind::SESSION_NOTE,
            );
        assert!(work.is_none());
        note.update(&mut mixed.drafts, "new note");
        mixed
            .drafts
            .claim::<String>(&editor, Kind::WORLD_NPC)
            .0
            .update(&mut mixed.drafts, "more words");
        mixed.save(None);
        let mut intact = File::read(&store, a).unwrap();
        let note = intact.drafts.claim::<String>(&editor, Kind::SESSION_NOTE);
        assert_eq!(note.1.as_deref(), Some("new note"));
        let words = fs::read_to_string(&file.path).unwrap();
        assert!(words.contains(&incomplete.to_string()), "{words}");
        window.campaign = Some(mixed);
        let said: Vec<_> = window.errors().collect();
        let path = file.path.display().to_string();
        assert!(said.len() == 1 && said[0].contains("session note") && said[0].contains(&path));
        assert!(window.campaign_saved() && !window.would_lose_campaign());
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
        assert!(window.advice().contains("Keep Splat open"));
        let unread = window.campaign.as_mut().unwrap();
        first(&mut unread.drafts).0.resolved(&mut unread.drafts);
        unread.save(None);
        assert_eq!(window.status().unwrap().word, NOT_READ);
        assert_eq!(fs::read_to_string(&file.path).unwrap(), "outside");
    }
}
