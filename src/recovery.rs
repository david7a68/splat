//! The local draft files: one for the campaign, one for Settings and a Library with no campaign.
use crate::{StateContext, ui_state::Store};
use splat_campaign::{campaign::Campaign, file_batch, history::History};
use splat_content::recovery::{Drafts, key};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use uuid::Uuid;

#[derive(Default)]
pub(crate) struct Recovery {
    pub global: Option<File>,
    pub campaign: Option<File>,
    /// What Splat replaced or removed in the last 30 days, in any campaign.
    pub history: Option<History>,
    owner: Option<(Uuid, PathBuf)>,
    pub next: f64,
    pub ready: (bool, bool),
}

struct Written {
    bytes: Option<Vec<u8>>,
    error: Option<String>,
}

pub(crate) const NOT_SAVED: &str = "Draft not saved";
pub(crate) const NOT_READ: &str = "Draft not read";

pub(crate) struct File {
    pub path: PathBuf,
    before: Option<Vec<u8>>,
    pub drafts: Drafts,
    writing: Option<Receiver<Written>>,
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
        self.failure().is_some() && (self.drafts.changed() || self.writing.is_some())
    }

    pub(crate) fn failure(&self) -> Option<&str> {
        let error = self.write_error.as_ref().or(self.read_error.as_ref());
        error.map(String::as_str)
    }

    fn read(store: &Store, campaign: Option<Uuid>) -> Option<Self> {
        let mut file = Self {
            path: store.draft_path(campaign)?,
            before: None,
            drafts: Drafts::new(campaign),
            writing: None,
            read_error: None,
            write_error: None,
            unread: None,
        };
        match std::fs::read(&file.path) {
            Ok(bytes) => match serde_json::from_slice::<Drafts>(&bytes) {
                Ok(mut drafts) if drafts.campaign() == campaign => {
                    drafts.set_aside_unknown();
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
        }
    }

    pub fn finish_write(&mut self, wait: bool) {
        let Some(result) = &self.writing else {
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
        };
        let written = written.unwrap_or_else(lost);
        self.accept(written);
    }

    /// Before a close or a switch: a copy that is gone or replaced is a failed write.
    pub fn confirm_copy(&mut self) {
        if self.failure().is_none()
            && self.drafts.needs_copy()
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
            format!("Splat cannot read the last draft of: {forms}. Check {path}.")
        });
        if self.writing.is_some() || !self.drafts.changed() {
            return;
        }
        // One press can check the copy twice. Leave the first refusal in
        // place until the timer retries or the last visible edit ends.
        // The write checks again that nothing has taken the file's place.
        let retry = background.is_some() && self.write_error.is_some();
        if self.drafts.is_empty() || retry {
            let clear = !self.drafts.needs_copy();
            if let Some(before) = &self.before {
                match file_batch::holds(&self.path, Some(before)) {
                    Err(why) if why.missing() => self.before = None,
                    Err(why @ file_batch::Refusal::Changed) if clear => {
                        self.read_error = Some(why.words(&self.path));
                        self.before = None;
                    }
                    _ => {}
                }
            }
            if clear && self.before.is_none() {
                self.drafts.saved();
                self.write_error = None;
                return;
            }
        }
        let (encode, path) = (self.drafts.writer(), self.path.clone());
        let before = self.before.take();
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
            Written { bytes, error }
        };
        self.drafts.saved();
        match background {
            Some(ctx) => self.writing = Some(ctx.background(write)),
            None => self.accept(write()),
        }
    }
}

impl Recovery {
    pub fn open(&mut self, store: &Store, campaign: Option<&Campaign>) {
        self.history = store.history();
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

    /// The file that takes a copy of this work: the one that its editor recovers from.
    pub(crate) fn file_of(&self, draft: &str) -> Option<&File> {
        match draft {
            key::RECORDING => self.global.as_ref(),
            key::LIBRARY_COPY | key::LIBRARY_FORMS | key::LIBRARY_SOURCE => self.active_or_global(),
            _ => self.campaign.as_ref(),
        }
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

    pub fn fault(&self) -> Option<&'static str> {
        let word = if self.write_failed() {
            NOT_SAVED
        } else {
            NOT_READ
        };
        self.errors().next().map(|_| word)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use splat_content::recovery::{Editor, Kind, key};
    use std::fs;

    #[test]
    fn a_draft_is_saved_after_its_own_write() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().join("ui.json"));
        let mut recovery = Recovery::default();
        recovery.open(&store, None);
        let ctx = StateContext::new();
        let editor = Editor::default();
        let edit = |file: &mut File, words: &str| {
            let (slot, _) = file.drafts.claim::<String>(&editor, Kind::RECORDING);
            slot.update(&mut file.drafts, words);
            file.save(Some(&ctx));
        };
        edit(recovery.global.as_mut().unwrap(), "my prompt");
        let saved = |recovery: &Recovery| recovery.global.as_ref().unwrap().saved();
        assert!(!saved(&recovery));
        recovery.finish_writes(true);
        assert!(saved(&recovery));
        // A third edit arrives while the second write is slow.
        let file = recovery.global.as_mut().unwrap();
        edit(file, "new prompt");
        let pending = file.writing.as_mut().unwrap();
        let (send, receive) = std::sync::mpsc::channel();
        let result = std::mem::replace(pending, receive).recv().unwrap();
        edit(file, "third prompt");
        assert!(!saved(&recovery));
        send.send(result).unwrap();
        recovery.global.as_mut().unwrap().save(None);
        assert!(saved(&recovery));
        let mut drafts = File::read(&store, None).unwrap().drafts;
        let saved = drafts.claim::<String>(&editor, Kind::RECORDING).1;
        assert_eq!(saved.as_deref(), Some("third prompt"));
        // Words that cannot be encoded: the file keeps its last copy, and the DM hears of it.
        let file = recovery.global.as_mut().unwrap();
        let slot = file.drafts.claim::<String>(&editor, Kind::RECORDING).0;
        let bad = std::collections::BTreeMap::from([((), "")]);
        slot.update(&mut file.drafts, bad);
        file.save(None);
        assert!(file.at_risk());
        assert_eq!(recovery.fault(), Some(NOT_SAVED));
        let mut drafts = File::read(&store, None).unwrap().drafts;
        let kept = drafts.claim::<String>(&editor, Kind::RECORDING).1;
        assert_eq!(kept.as_deref(), Some("third prompt"));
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
        // A background write can notice the removal before a switch does.
        let mut active = File::read(&store, b).unwrap();
        let ctx = StateContext::new();
        first(&mut active.drafts)
            .0
            .update(&mut active.drafts, "before");
        active.save(None);
        fs::remove_file(&active.path).unwrap();
        first(&mut active.drafts)
            .0
            .update(&mut active.drafts, "after");
        active.save(Some(&ctx));
        active.finish_write(true);
        assert!(active.at_risk() && !active.path.exists(), "first refusal");
        active.save(Some(&ctx));
        active.finish_write(true);
        assert!(active.saved(), "retry a removed copy with live edits");
        let mut read = File::read(&store, b).unwrap();
        assert_eq!(first(&mut read.drafts).1.as_deref(), Some("after"));
        fs::remove_file(&active.path).unwrap();

        let discard_last = |copy: &mut File, replaced: bool| {
            first(&mut copy.drafts).0.update(&mut copy.drafts, "draft");
            copy.save(None);
            assert!(copy.saved());
            let saved = fs::read(&copy.path).unwrap();
            if replaced {
                fs::write(&copy.path, "outside").unwrap();
            } else {
                fs::remove_file(&copy.path).unwrap();
            }
            copy.confirm_copy();
            assert!(copy.at_risk());
            first(&mut copy.drafts).0.resolved(&mut copy.drafts);
            copy.save(None);
            assert!(copy.drafts.is_empty());
            saved
        };
        // A missing file needs no cleanup. Never clear a replacement.
        for replaced in [false, true] {
            let mut copy = File::read(&store, b).unwrap();
            discard_last(&mut copy, replaced);
            assert!(!copy.at_risk(), "nothing remains to copy");
            assert_eq!(copy.failure().is_some(), replaced);
            first(&mut copy.drafts)
                .0
                .update(&mut copy.drafts, "a later edit");
            copy.save(None);
            if replaced {
                assert!(copy.at_risk());
                assert_eq!(fs::read_to_string(&copy.path).unwrap(), "outside");
            } else {
                assert!(copy.saved());
                let mut read = File::read(&store, b).unwrap();
                assert_eq!(first(&mut read.drafts).1.as_deref(), Some("a later edit"));
            }
            fs::remove_file(&copy.path).unwrap();
        }
        // The last visible edit can share its file with text from an older form.
        for replaced in [true, false] {
            let mut copy = File::read(&store, b).unwrap();
            copy.drafts
                .claim::<String>(&editor, "package-repairs")
                .0
                .update(&mut copy.drafts, "handwritten repair");
            copy.save(None);
            let mut copy = File::read(&store, b).unwrap();
            let saved = discard_last(&mut copy, replaced);
            if replaced {
                assert!(copy.at_risk(), "the old form still needs a copy");
                assert_eq!(fs::read_to_string(&copy.path).unwrap(), "outside");
                fs::write(&copy.path, saved).unwrap();
                copy.save(None);
            }
            assert!(copy.saved());
            let bytes = fs::read(&copy.path).expect("keep the old form after discard");
            let data: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(data["unread"]["package-repairs"], "handwritten repair");
            assert_eq!(data["entries"], serde_json::json!({}));
            fs::remove_file(&copy.path).unwrap();
        }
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
        let old = file.drafts.claim::<String>(&editor, "package-repairs").0;
        old.update(&mut file.drafts, "handwritten repair");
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
        // No form asks for the package repairs of an older Splat: the DM hears where they are.
        window.campaign.as_mut().unwrap().save(None);
        let said: Vec<_> = window.errors().collect();
        assert!(said.len() == 1 && said[0].contains("last draft of: package repairs."));
        let words = fs::read_to_string(&file.path).unwrap();
        assert!(words.contains("handwritten repair"), "{words}");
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
        assert_eq!(window.fault(), Some(NOT_READ));
        assert_eq!(fs::read_to_string(&file.path).unwrap(), "outside");
    }
}
