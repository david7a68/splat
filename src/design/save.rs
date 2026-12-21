//! What a draft's save row shows: one state word, and why Save waits.
use super::{CHANGED_ON_DISK, NO_CHANGES, Tone};
use std::borrow::Cow;

#[derive(Clone, Debug, Default)]
pub struct Save<'a> {
    /// The draft differs from its file (always true for a draft with no file yet).
    pub changed: bool,
    /// What the DM must enter or correct before Save can run.
    pub wrong: Option<Cow<'a, str>>,
    /// Something outside the draft holds Save: a run, another draft.
    pub waits: Option<Cow<'a, str>>,
    /// The file changed under the draft: the DM chooses a version first.
    pub conflict: bool,
    /// The last Save failed.
    pub failed: bool,
    /// The last Save wrote this draft.
    pub saved: bool,
}

impl Save<'_> {
    pub fn blocked(&self) -> Option<&str> {
        if self.conflict {
            Some(CHANGED_ON_DISK)
        } else if let Some(waits) = &self.waits {
            Some(waits)
        } else if !self.changed {
            Some(NO_CHANGES)
        } else {
            self.wrong.as_deref()
        }
    }

    pub fn can_save(&self) -> bool {
        self.blocked().is_none()
    }

    pub fn word(&self) -> (Tone, &'static str) {
        if self.conflict {
            (Tone::Warning, "Changed on disk")
        } else if self.changed && self.wrong.is_some() {
            (Tone::Warning, "Cannot save yet")
        } else if self.failed {
            (Tone::Error, "Not saved")
        } else if self.changed {
            (Tone::Warning, "Unsaved")
        } else if self.saved {
            (Tone::Success, "Saved")
        } else {
            (Tone::Info, "No changes")
        }
    }
}
