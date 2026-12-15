//! The one checked write of `DM screen.json` ([`write_checked`]), what a written act leaves
//! (its result with Undo, [`DmScreen::wrote`]), its Undo ([`DmScreen::undo`]) and the shared footer
//! that shows them. Every act reaches the write through one commit (`screen::hold`).
//!
//! - **Only over the bytes Splat read.** The file is replaced whole (the shared batch write: a
//!   temporary file, then a rename) and only while it still holds the bytes expected. When it
//!   holds others, Splat writes nothing, reads them, and says `DM screen.json changed outside
//!   Splat. Your last change was not saved.` A file Splat cannot read is never replaced.
//! - **Undo.** The last act on each tile has its own result. A split or swap belongs to both
//!   tiles together. A change from outside ends all tickets for this file.
//! - **Exact bytes.** Keep the original bytes until a later action replaces an Undo. When
//!   independent actions remain, only the named tiles go back into the current file.
mod history;
use super::{DmScreen, GridId, ScreenFile};
use crate::design::outcome::{
    Done, FaultMessage, KeptOutcome, Messages, PaneFrame, Sentence, Severity, Verb,
};
use crate::design::results::{
    DiskChanged, Ends, FailedAct, File, Kept, Limit, OwnerChanged, Press, Refusal, Ticket,
};
pub(super) use history::History;
use std::path::Path;

/// Why an act does not apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The grid's own rule (`grid::Refused`): a taken cell, a span under the least.
    Grid(super::grid::Refused),
    /// A place past the 12 columns or the last row.
    Outside,
    /// `A DM screen has at least one grid.`
    LastGrid,
    BlankName,
    /// The act would leave the file as it is.
    NoChange,
}

/// What a written act says in its footer, typed: `Removed “NPCs”.` with `Undo remove “NPCs”`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told {
    pub verb: Verb,
    /// The object as the line names it, quotes and all: `“NPCs”`.
    pub object: String,
    pub(super) selection: Option<super::TabSelection>,
}

impl Told {
    /// `verb` on the thing named `name`, in quotes.
    pub fn of(verb: Verb, name: &str) -> Self {
        Self {
            verb,
            object: format!("“{name}”"),
            selection: None,
        }
    }
    pub(super) fn named(verb: Verb, kind: &str, name: &str) -> Self {
        Self {
            verb,
            object: format!("{kind} “{name}”"),
            selection: None,
        }
    }

    pub(super) fn select(mut self, tile: super::TileKey, preferred: Option<super::TabId>) -> Self {
        self.selection = Some(super::TabSelection { tile, preferred });
        self
    }
}

/// The press of a footer line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FooterAct {
    Undo,
}

/// The answer to an act that did not land, said in the shared footer
/// until the next write lands. It holds no ticket: nothing in it can be pressed again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub(super) said: Said,
}

/// What an answer says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Said {
    /// `DM screen.json changed outside Splat. Your last change was not saved.`
    ChangedOutside,
    /// The system refused the write.
    NotSaved(String),
    /// The system refused an Undo's write: its Undo stays, to press again.
    NotPutBack(String),
    /// An Undo found other bytes than its act wrote: `Nothing was put back. DM screen.json
    /// changed since.` Its ticket is used up.
    NothingPutBack,
    /// The file could not be read to check it (a sync tool between its two steps): nothing was
    /// written, and the Undo or the hold stays, to try again.
    NotRead(String),
    Occupied,
    OtherLookup,
    LastGrid,
}

/// A tile's act that its data's owner refused (a plan whose fights cannot start now, a run that
/// could not take a group), in the owner's words. Its owner is the tile that was pressed: it is
/// shown in the shared footer while the originating tab is active. It ends by
/// [`DmScreen::end_refusal`] alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TileRefusal {
    tab: super::TabKey,
    said: TileAnswer,
}

/// What a tile's refusal says: a typed `Refusal` (the thing, the cause and a next step), or the
/// words of a source that has no typed cause yet ([`FreeWords`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TileAnswer {
    Typed(crate::design::results::Refusal),
    Free(FreeWords),
}

impl From<crate::design::results::Refusal> for TileAnswer {
    fn from(refusal: crate::design::results::Refusal) -> Self {
        Self::Typed(refusal)
    }
}

impl From<FreeWords> for TileAnswer {
    fn from(words: FreeWords) -> Self {
        Self::Free(words)
    }
}

/// The words of a tile's refused act whose owner has no typed cause for it yet (a plan's
/// blocked reason, the run's refusal of an add): its owner's words, said as they are. Only
/// [`FreeWords::of`] makes one, at the place the words come from, so each such source is one
/// call that `design::results::STAGED` counts: a new source fails that count, and the count
/// shrinks as a source gets a typed `Refusal`. A plain string never reaches
/// [`DmScreen::refused`]: it takes a typed `Refusal` or these words ([`TileAnswer`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FreeWords(String);

impl FreeWords {
    /// The words of one source that has no typed cause yet.
    pub fn of(words: impl Into<String>) -> Self {
        Self(words.into())
    }
}

/// A refusal's words, as a fault of the act: a typed one in the tone of its diagnosis.
struct RefusalFault<'a>(&'a TileAnswer);

impl crate::design::outcome::Fault for RefusalFault<'_> {
    fn severity(&self) -> Severity {
        match self.0 {
            TileAnswer::Typed(refusal) if refusal.tone() == crate::design::Tone::Error => {
                Severity::CannotRead
            }
            TileAnswer::Typed(_) | TileAnswer::Free(_) => Severity::NeedsFixing,
        }
    }
    fn cause(&self) -> Sentence {
        match self.0 {
            TileAnswer::Typed(refusal) => refusal.words(),
            TileAnswer::Free(words) => crate::timeline::page::as_sentence(&words.0),
        }
    }
}

/// The Undo of one written act, shared by all its affected tiles.
struct ScreenUndo {
    owner: history::Owner,
    location: String,
    restore: history::Restore,
    told: Told,
    shows: Shows,
}

impl Kept for ScreenUndo {
    type Owner = history::Owner;
    const ENDS: Ends = Ends {
        // Another action on either tile ends it.
        owner_changed: OwnerChanged::Ends,
        disk_changed: DiskChanged::Ends,
        press: Press::Undo,
    };
    fn owner(&self) -> history::Owner {
        self.owner.clone()
    }
}

/// An answer's words, as a fault of the act: a write that did not land is an error; an Undo
/// that found other bytes is a warning (R41: a changed file).
struct WriteFault<'a>(&'a Said);

impl crate::design::outcome::Fault for WriteFault<'_> {
    fn severity(&self) -> Severity {
        match self.0 {
            Said::ChangedOutside | Said::NotSaved(_) | Said::NotPutBack(_) | Said::NotRead(_) => {
                Severity::NotSaved
            }
            Said::NothingPutBack | Said::Occupied | Said::OtherLookup | Said::LastGrid => {
                Severity::NeedsFixing
            }
        }
    }
    fn cause(&self) -> Sentence {
        match self.0 {
            Said::Occupied => {
                crate::sentence!("Another tile uses this space. Move it and try Undo again.")
            }
            Said::OtherLookup => crate::sentence!(
                "This grid already has Lookup. Remove that tab and try Undo again."
            ),
            Said::LastGrid => {
                crate::sentence!("The DM screen needs one grid. Add a grid and try Undo again.")
            }
            Said::ChangedOutside => crate::sentence!(
                "DM screen.json changed outside Splat. Your last change was not saved."
            ),
            // Each fault's words name the file and the cause (`file_fault`): no lead repeats them.
            Said::NotSaved(error) => crate::timeline::page::as_sentence(error),
            Said::NotPutBack(error) => crate::timeline::page::as_sentence(&format!(
                "Splat could not put DM screen.json back. {error}"
            )),
            Said::NotRead(cause) => crate::timeline::page::as_sentence(&format!(
                "Splat could not read DM screen.json, so it changed nothing. {cause} Try again."
            )),
            Said::NothingPutBack => Refusal::at_limit(
                FailedAct::NothingPutBack,
                Limit::ChangedSince(File::DmScreen),
            )
            .words(),
        }
    }
}

/// A changed file ends its ticket. A read failure keeps the ticket for another try.
fn on_disk(path: &Path, expected: Option<&[u8]>) -> Result<(), Checked> {
    use splat_campaign::file_batch::FileState;
    match FileState::read(path, expected) {
        FileState::Holds => Ok(()),
        FileState::Changed(_, reason) => Err(Checked::ChangedSince(reason)),
        FileState::Unknown(_, reason) => Err(Checked::Unread(
            reason
                .error()
                .map(splat_content::file_fault::cause)
                .unwrap_or_else(|| reason.words(path)),
        )),
    }
}

/// What the checked write found.
pub(super) enum Checked {
    Written(Option<String>),
    /// The file held other bytes than expected: nothing was written.
    ChangedSince(splat_campaign::file_batch::Refusal),
    /// The file could not be read: nothing was written, and whether it changed is not known.
    Unread(String),
    /// The system refused the write.
    NotSaved(String),
}

/// The one write of `DM screen.json`: `bytes` (or no file) in place of `expected`, only while
/// the file still holds them (the shared batch write's one check). A write that did not land
/// says why from what the file holds now ([`on_disk`]).
pub(super) fn write_checked(
    path: &Path,
    expected: Option<Vec<u8>>,
    bytes: Option<Vec<u8>>,
) -> Checked {
    use splat_campaign::file_batch::{OwnFile, Written, remove_read, write};
    let written = match (bytes.as_deref(), expected.as_deref()) {
        (Some(bytes), expected) => write(path, expected, bytes),
        // Only an Undo removes the file: it takes back the file its act made, while the file
        // holds the bytes that act wrote.
        (None, Some(expected)) => remove_read(path, expected).forget_own(OwnFile::Undone),
        (None, None) => Written::Done(()),
    };
    let error = match written {
        Written::Done(()) | Written::Unsynced((), _) => {
            return Checked::Written(written.words(path));
        }
        // Splat's bytes are at the path and the outside file is kept beside: both paths, and
        // the screen keeps its old baseline, so its next write asks again.
        outcome @ Written::NotRestored { .. } => {
            return Checked::NotSaved(outcome.words(path).unwrap_or_default());
        }
        outcome => outcome.words(path).unwrap_or_default(),
    };
    on_disk(path, expected.as_deref())
        .err()
        .unwrap_or(Checked::NotSaved(error))
}

/// What the screen shows again when an act's Undo puts its bytes back: the act names it when
/// it is written (`Target::shows_after_undo`), so the words on screen go back with the data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shows {
    /// Nothing more than the file's bytes.
    Nothing,
    /// The tile shows the tab put back by Undo.
    Tab(super::TabSelection),
    /// If Undo removes the selected tab, the tile shows its earlier selection.
    TabAdded(super::TabSelection),
}

/// What an Undo did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Undone {
    /// The bytes from before its act are back, and what the screen shows with them.
    PutBack(Shows),
    /// The file held other bytes than its act wrote: nothing went back, and the ticket is used
    /// up.
    NothingPutBack,
    /// The system refused the write: the Undo stays, to press again.
    NotSaved,
    /// The file could not be read to check it: nothing went back, and the Undo stays, to press
    /// again.
    NotRead,
    /// Another tile occupies the place or owns Lookup. The ticket can be tried again.
    Blocked,
    /// The ticket names no Undo now.
    Gone,
}

impl DmScreen {
    /// A written act replaces only the results of the objects it changed.
    pub(super) fn wrote(
        &mut self,
        file: ScreenFile,
        told: Told,
        shows: Shows,
        next: &super::Screen,
        after: Vec<u8>,
        warning: Option<String>,
    ) {
        let before = self.read.as_ref().expect("a commit has read the file");
        let (grid, restore) = history::Restore::between(before, next);
        self.history.record(
            ScreenUndo {
                location: restore.location(&grid, before, next),
                owner: restore.owner(file, grid),
                restore,
                told,
                shows,
            },
            before,
            self.bytes.take().expect("a checked write"),
            next,
        );
        self.history.expected = after.clone();
        self.write_warning = warning;
        self.answer = None;
        self.take(Some(after));
    }

    /// The owner's refusal of the act pressed in tile `key`, typed or in its words: said in
    /// the shared footer while the tab is shown, until it ends (`end_refusal`).
    pub fn refused(&mut self, key: &super::TabKey, said: impl Into<TileAnswer>) {
        self.refusal = Some(TileRefusal {
            tab: key.clone(),
            said: said.into(),
        });
    }

    /// Opening an editor answers the previous attempt, even in another section.
    /// Leave other tiles’ messages and the saved results alone.
    pub fn section_editor_opened(&mut self) {
        if let Some(TileAnswer::Typed(why)) = self.refusal.as_ref().map(|held| &held.said)
            && why.failed_act() == &FailedAct::SectionEditorNotOpened
        {
            self.end_refusal();
        }
    }

    /// The next act of the same kind, hiding the tab, a different grid, Arrange
    /// or a campaign switch ends the refusal.
    pub fn end_refusal(&mut self) {
        self.refusal = None;
    }

    pub fn end_tab_refusal(&mut self, key: &super::TabKey) {
        if self
            .refusal
            .as_ref()
            .is_some_and(|refusal| refusal.tab == *key)
        {
            self.end_refusal();
        }
    }

    /// Once a frame, before the page draws: a refusal stands only in Play on the grid it was
    /// said in (`shown`).
    pub fn refusal_stands(&mut self, shown: Option<&GridId>, arranging: bool) {
        if self
            .refusal
            .as_ref()
            .is_some_and(|refusal| arranging || shown != Some(refusal.tab.grid()))
        {
            self.end_refusal();
        }
    }

    /// A tile's own act, for a test of where its result shows: `bytes` written by the checked
    /// write, and its result with Undo kept.
    #[cfg(test)]
    pub(crate) fn test_tile_act(&mut self, name: &str, bytes: Vec<u8>) {
        let file = self.file().expect("a campaign is open");
        let read = self.bytes.clone().expect("the file was read");
        assert!(matches!(
            write_checked(file.path(), read.clone(), Some(bytes.clone())),
            Checked::Written(_)
        ));
        let next = super::file::read(&bytes).expect("a valid test layout");
        self.wrote(
            file,
            Told::of(Verb::Change, name),
            Shows::Nothing,
            &next,
            bytes,
            None,
        );
    }

    pub fn undo_tab(&self, ticket: &Ticket) -> Option<&super::TabSelection> {
        match &self.history.results.get_by(ticket)?.value().shows {
            Shows::Tab(key) | Shows::TabAdded(key) => Some(key),
            Shows::Nothing => None,
        }
    }

    /// The Undo its line's press names, in this DM screen's file only (a campaign switch drops
    /// the store with the DM screen it belonged to). Check the latest expected bytes, even
    /// for an older ticket. Restore into a copy so a blocked action changes nothing.
    pub fn undo(&mut self, ticket: Ticket) -> Undone {
        let Some(shown) = self.history.results.get_by(&ticket) else {
            return Undone::Gone;
        };
        let undo = shown.value();
        let (file, shows) = (undo.owner.file.clone(), undo.shows.clone());
        if self.file().as_ref() != Some(&file) {
            return Undone::Gone;
        }
        let after = self.history.expected.clone();
        let current = self
            .read
            .clone()
            .unwrap_or_else(|_| super::file::read_said(&after).expect("a written layout").0);
        let (checked, before) = match self.history.put_back(undo, current) {
            Ok(bytes) => (
                write_checked(file.path(), Some(after), bytes.clone()),
                bytes,
            ),
            Err(said) => match on_disk(file.path(), Some(&after)) {
                Ok(()) => {
                    self.answer = Some(Answer { said });
                    return Undone::Blocked;
                }
                Err(checked) => (checked, None),
            },
        };
        // The one transition from the checked write's outcome: the ticket ends when the bytes
        // went back or the file holds others; a refused write or a file that could not be read
        // keeps it, with its own words.
        let (undone, said) = match checked {
            Checked::Written(warning) => {
                self.write_warning = warning;
                (Undone::PutBack(shows), None)
            }
            Checked::ChangedSince(reason) => {
                let said = match reason {
                    splat_campaign::file_batch::Refusal::Changed => Said::NothingPutBack,
                    _ => Said::NotPutBack(reason.words(file.path())),
                };
                (Undone::NothingPutBack, Some(said))
            }
            Checked::Unread(cause) => (Undone::NotRead, Some(Said::NotRead(cause))),
            Checked::NotSaved(error) => (Undone::NotSaved, Some(Said::NotPutBack(error))),
        };
        let _ = self.history.results.undo_by(ticket, |_| match undone {
            Undone::PutBack(_) | Undone::NothingPutBack => Ok(()),
            Undone::NotSaved | Undone::NotRead | Undone::Blocked | Undone::Gone => Err(()),
        });
        self.answer = said.map(|said| Answer { said });
        match undone {
            Undone::PutBack(_) => {
                if self.history.results.is_empty() {
                    self.history = History::default();
                } else {
                    self.history.expected = before.clone().expect("other changes remain");
                }
                self.take(before);
            }
            Undone::NothingPutBack => self.read_file(),
            Undone::NotSaved | Undone::NotRead | Undone::Blocked | Undone::Gone => {}
        }
        undone
    }

    /// The layout's results, newest first, and the latest refused write.
    pub fn footer<'f, A: Clone + 'static>(
        &self,
        frame: &'f PaneFrame,
        messages: &mut Messages<'f, A>,
        undo: A,
    ) {
        if let Some(words) = &self.write_warning {
            messages.outcome(crate::design::outcome::Notice::warning(
                crate::timeline::page::as_sentence(words),
            ));
        }
        if let Some(answer) = &self.answer {
            messages.outcome(FaultMessage::new(&WriteFault(&answer.said)));
        }
        if let Some(file) = self.file() {
            let results = &self.history.results;
            let rows = self.history.rows.get(results.revision(), file.clone(), || {
                let mut counts = std::collections::HashMap::new();
                let rows: Vec<_> = results
                    .positions(&file)
                    .map(|(at, shown)| {
                        let told = &shown.value().told;
                        let key = (told.verb.word(), &told.object);
                        *counts.entry(key).or_insert(0) += 1;
                        (at, key)
                    })
                    .collect();
                rows.into_iter()
                    .map(|(at, key)| (at, counts[&key] > 1))
                    .collect()
            });
            for &(at, repeated) in frame.visible(&rows) {
                let Some(shown) = results.at_position(at) else {
                    continue;
                };
                messages.kept(shown.outcome(frame, |kept| {
                    let told = &kept.told;
                    let mut done = Done::new(told.verb, told.object.clone());
                    if repeated {
                        done = done.within(kept.location.clone());
                    }
                    KeptOutcome::Done(done.undo(undo.clone()))
                }));
            }
        }
    }

    /// The domain refusal follows the active tab that owns it.
    pub fn tab_refusal<A: Clone + 'static>(
        &self,
        tab: &super::TabKey,
        messages: &mut Messages<'_, A>,
    ) {
        if let Some(refusal) = &self.refusal
            && refusal.tab == *tab
        {
            messages.outcome(FaultMessage::new(&RefusalFault(&refusal.said)));
        }
    }
}
