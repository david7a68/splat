//! What a draft's save row shows: one state word, and why Save waits.
use super::{Status, Tone, colors, icons};
use std::borrow::Cow;

/// Why Save waits while the file changed on disk.
pub const CHANGED_ON_DISK: &str = "Choose what to do with the changed file first.";
/// Said in Save's hover text only, never on the row.
pub const NO_CHANGES: &str = "No changes to save.";

/// The one set of words for a save state, wherever work saves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveWord {
    ChangedOnDisk,
    CannotSave,
    NotSaved,
    /// The draft saves itself in a moment.
    Edited,
    Unsaved,
    Saved,
    NoChanges,
}

impl SaveWord {
    pub fn words(self) -> &'static str {
        match self {
            Self::ChangedOnDisk => "Changed on disk",
            Self::CannotSave => "Cannot save yet",
            Self::NotSaved => "Not saved",
            Self::Edited => "Edited",
            Self::Unsaved => "Unsaved",
            Self::Saved => "Saved",
            Self::NoChanges => "No changes",
        }
    }

    pub fn status(self) -> Status<'static> {
        let d = colors().document;
        let (icon, color) = match self {
            Self::ChangedOnDisk => (icons::WARN, d.external),
            Self::CannotSave => Tone::Warning.parts(),
            Self::NotSaved => (icons::ERROR, d.invalid),
            Self::Edited => (icons::DRAFT, colors().muted),
            Self::Unsaved => (icons::DRAFT, d.unsaved),
            Self::Saved => (icons::OK, d.saved),
            Self::NoChanges => (icons::OK, d.clean),
        };
        Status {
            icon,
            word: self.words(),
            color,
        }
    }
}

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
    /// What Save would repair in the file although the draft has no changes.
    pub repair: Option<Cow<'a, str>>,
}

impl Save<'_> {
    pub fn blocked(&self) -> Option<&str> {
        if self.conflict {
            Some(CHANGED_ON_DISK)
        } else if let Some(waits) = &self.waits {
            Some(waits)
        } else if !self.changed && self.repair.is_none() {
            Some(NO_CHANGES)
        } else {
            self.wrong.as_deref()
        }
    }

    pub fn can_save(&self) -> bool {
        self.blocked().is_none()
    }

    pub fn word(&self) -> SaveWord {
        if self.conflict {
            SaveWord::ChangedOnDisk
        } else if self.changed && self.wrong.is_some() {
            SaveWord::CannotSave
        } else if self.failed {
            SaveWord::NotSaved
        } else if self.changed {
            SaveWord::Unsaved
        } else if self.saved {
            SaveWord::Saved
        } else {
            SaveWord::NoChanges
        }
    }

    pub fn status(&self) -> Status<'_> {
        match (&self.repair, self.word()) {
            (Some(repair), SaveWord::NoChanges | SaveWord::Saved) => {
                let (icon, color) = Tone::Warning.parts();
                Status {
                    icon,
                    word: repair,
                    color,
                }
            }
            (_, word) => word.status(),
        }
    }
}

/// The result of a discard. Its Undo is `Undo discard of {name}`.
pub fn discarded_draft(name: &str) -> String {
    format!("Discarded the draft of “{name}”.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draft_says_one_word_and_why_save_waits() {
        type Set = fn(&mut Save<'static>);
        let wrong: Set = |save| save.wrong = Some("Enter a name.".into());
        let changed: Set = |save| save.changed = true;
        let cases: [(&[Set], &str, Option<&str>); 9] = [
            (&[], "No changes", Some(NO_CHANGES)),
            (&[|save| save.saved = true], "Saved", Some(NO_CHANGES)),
            (&[changed], "Unsaved", None),
            (&[changed, wrong], "Cannot save yet", Some("Enter a name.")),
            (&[wrong], "No changes", Some(NO_CHANGES)),
            (&[changed, |save| save.failed = true], "Not saved", None),
            (
                &[changed, wrong, |save| save.conflict = true],
                "Changed on disk",
                Some(CHANGED_ON_DISK),
            ),
            (
                &[changed, |save| save.waits = Some("Close the run.".into())],
                "Unsaved",
                Some("Close the run."),
            ),
            (
                &[|save| save.repair = Some("Save replaces line 3".into())],
                "Save replaces line 3",
                None,
            ),
        ];
        for (sets, word, blocked) in cases {
            let mut save = Save::default();
            sets.iter().for_each(|set| set(&mut save));
            assert_eq!((save.status().word, save.blocked()), (word, blocked));
            assert_eq!(save.can_save(), blocked.is_none());
        }
    }
}
