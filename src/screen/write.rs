//! The one checked write of `DM screen.json` ([`write_checked`]), what a written act leaves
//! (its result with Undo, [`DmScreen::wrote`]), its Undo ([`DmScreen::undo`]) and the footers
//! that show them. Every act reaches the write through one commit (`screen::hold`).
//!
//! - **Only over the bytes Splat read.** The file is replaced whole (the shared batch write: a
//!   temporary file, then a rename) and only while it still holds the bytes expected. When it
//!   holds others, Splat writes nothing, reads them, and says `DM screen.json changed outside
//!   Splat. Your last change was not saved.` A file Splat cannot read is never replaced.
//! - **The Undo rule.** Every write by Splat ends the Undo over the file, whatever made the
//!   write, before it records its own: so the Undo of an older act can never put back bytes
//!   that would lose a later change. A change of the file from outside ends it too
//!   (`DmScreen::read_file`), as does the end of the session.
//! - **Exact bytes.** An Undo puts back the file's bytes from before its act (no file, when the
//!   act made it), only while the file holds the bytes the act wrote: the same checked write.
//! - **Answers at their place now.** A result or an answer names the footer of the place the DM
//!   acted in; where it shows is worked out from the view when it is drawn
//!   ([`DmScreen::footer`]), so a tile that is not drawn now hands its lines to the page.
use super::{DmScreen, GridId, TileId};
use crate::design::outcome::{
    Done, FaultMessage, KeptOutcome, Messages, PaneFrame, Sentence, Severity, Verb,
};
use crate::design::results::{
    DiskChanged, Ends, FailedAct, File, Kept, Limit, Owner, OwnerChanged, Press, Refusal, Ticket,
};
use std::path::{Path, PathBuf};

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
    pub(super) fn select(mut self, tile: super::TileKey, preferred: Option<super::TabId>) -> Self {
        self.selection = Some(super::TabSelection { tile, preferred });
        self
    }
}

/// Whose footer a result shows in: the page's (an arrange act) or one tile's (its own change).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Footer {
    Page,
    Tile { grid: GridId, tile: TileId },
}

/// The press of a footer line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FooterAct {
    Undo,
}

/// The answer to an act that did not land, said in the footer of the place the DM acted in
/// until the next write lands. It holds no ticket: nothing in it can be pressed again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// The footer of the place the DM acted in; where it shows is worked out when it is drawn
    /// (`DmScreen::place_of`).
    pub(super) footer: Footer,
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
}

/// A tile's act that its data's owner refused (a plan whose fights cannot start now, a run that
/// could not take a group), in the owner's words. Its owner is the tile that was pressed: it is
/// said in that tile's footer only, never in the page's, and it ends by
/// [`DmScreen::end_refusal`] alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TileRefusal {
    key: super::TabKey,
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

/// The file of one campaign's DM screen: the owner of its Undo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenFile(pub PathBuf);

impl Owner for ScreenFile {
    type Scope = Path;
    fn scope(&self) -> &Path {
        &self.0
    }
}

/// The Undo of one written act: the bytes before it and the bytes it wrote.
pub struct ScreenUndo {
    file: ScreenFile,
    footer: Footer,
    told: Told,
    shows: Shows,
    before: Option<Vec<u8>>,
    after: Vec<u8>,
}

impl ScreenUndo {
    /// Whether the file now holds what its act wrote.
    pub(super) fn holds(&self, path: &Path, bytes: Option<&[u8]>) -> bool {
        self.file.0 != path || bytes == Some(self.after.as_slice())
    }
}

impl Kept for ScreenUndo {
    type Owner = ScreenFile;
    const ENDS: Ends = Ends {
        // Every write by Splat ends it (`DmScreen::wrote`).
        owner_changed: OwnerChanged::Ends,
        // A change from outside ends it, unless the file still holds what the act wrote.
        disk_changed: DiskChanged::Checked,
        press: Press::Undo,
    };
    fn owner(&self) -> ScreenFile {
        self.file.clone()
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
            Said::NothingPutBack => Severity::NeedsFixing,
        }
    }
    fn cause(&self) -> Sentence {
        match self.0 {
            Said::ChangedOutside => crate::sentence!(
                "DM screen.json changed outside Splat. Your last change was not saved."
            ),
            Said::NotSaved(error) => crate::timeline::page::as_sentence(&format!(
                "Splat could not save DM screen.json: {error}"
            )),
            Said::NotPutBack(error) => crate::timeline::page::as_sentence(&format!(
                "Splat could not put DM screen.json back: {error}"
            )),
            Said::NotRead(error) => crate::timeline::page::as_sentence(&format!(
                "Splat could not read DM screen.json, so it changed nothing. Try again: {error}"
            )),
            Said::NothingPutBack => Refusal::at_limit(
                FailedAct::NothingPutBack,
                Limit::ChangedSince(File::DmScreen),
            )
            .words(),
        }
    }
}

/// What `DM screen.json` holds on disk, against the bytes expected (`None`: no file).
pub(super) enum OnDisk {
    /// The bytes expected.
    Same,
    /// Other bytes, no file where one was expected, or a file where none was.
    Other,
    /// The file could not be read, with the system's cause: what it holds is not known.
    Unread(String),
}

/// The one look at what the file holds, against `expected`.
pub(super) fn on_disk(path: &Path, expected: Option<&[u8]>) -> OnDisk {
    let now = match std::fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return OnDisk::Unread(error.to_string()),
    };
    if now.as_deref() == expected {
        OnDisk::Same
    } else {
        OnDisk::Other
    }
}

/// What the checked write found.
pub(super) enum Checked {
    Written,
    /// The file held other bytes than expected: nothing was written.
    ChangedSince,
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
    use splat_campaign::file_batch::{Written, write};
    let error = match write(path, expected.as_deref(), bytes.as_deref()) {
        // On disk: the screen moves on. A folder the system did not confirm is not shown here
        // (a gap the PR names); the next write meets the same folder.
        Written::Done(()) | Written::Unsynced((), _) => return Checked::Written,
        // Splat's bytes are at the path and the outside file is kept beside: both paths, and
        // the screen keeps its old baseline, so its next write asks again.
        outcome @ Written::NotRestored { .. } => {
            return Checked::NotSaved(outcome.words(path).unwrap_or_default());
        }
        outcome => outcome.words(path).unwrap_or_default(),
    };
    match on_disk(path, expected.as_deref()) {
        OnDisk::Same => Checked::NotSaved(error),
        OnDisk::Other => Checked::ChangedSince,
        OnDisk::Unread(cause) => Checked::Unread(cause),
    }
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
    /// The ticket names no Undo now.
    Gone,
}

impl DmScreen {
    /// A written act: the Undo over the file ends (the Undo rule), its result is kept with its
    /// Undo in `footer`, and the bytes written are what Splat read.
    pub(super) fn wrote(
        &mut self,
        path: PathBuf,
        footer: Footer,
        told: Told,
        shows: Shows,
        before: Option<Vec<u8>>,
        after: Vec<u8>,
    ) {
        let file = ScreenFile(path);
        self.undos.owner_changed(&file);
        self.undos.record(ScreenUndo {
            file,
            footer,
            told,
            shows,
            before,
            after: after.clone(),
        });
        self.answer = None;
        self.take(Some(after));
    }

    /// The owner's refusal of the act pressed in tile `key`, typed or in its words: said in
    /// that tile's footer, and in no other, until it ends (`end_refusal`).
    pub fn refused(&mut self, key: &super::TabKey, said: impl Into<TileAnswer>) {
        self.refusal = Some(TileRefusal {
            key: key.clone(),
            said: said.into(),
        });
    }

    /// The one end of a tile's refusal: the next act in any tile that acts on data, a change of
    /// the grid shown, the move into Arrange ([`Self::refusal_stands`]), and a campaign switch
    /// (`follow` makes a new DM screen).
    pub fn end_refusal(&mut self) {
        self.refusal = None;
    }

    pub fn end_tab_refusal(&mut self, key: &super::TabKey) {
        if self
            .refusal
            .as_ref()
            .is_some_and(|refusal| &refusal.key == key)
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
            .is_some_and(|refusal| arranging || shown != Some(refusal.key.grid()))
        {
            self.end_refusal();
        }
    }

    /// A tile's own act, for a test of where its result shows: `bytes` written by the checked
    /// write, and its result with Undo kept in `footer`.
    #[cfg(test)]
    pub(crate) fn test_tile_act(&mut self, footer: Footer, name: &str, bytes: Vec<u8>) {
        let path = self.path().expect("a campaign is open");
        let read = self.bytes.clone().expect("the file was read");
        assert!(matches!(
            write_checked(&path, read.clone(), Some(bytes.clone())),
            Checked::Written
        ));
        self.wrote(
            path,
            footer,
            Told::of(Verb::Change, name),
            Shows::Nothing,
            read,
            bytes,
        );
    }

    pub fn undo_tab(&self, ticket: &Ticket) -> Option<&super::TabSelection> {
        match &self.undos.get_by(ticket)?.value().shows {
            Shows::Tab(key) | Shows::TabAdded(key) => Some(key),
            Shows::Nothing => None,
        }
    }

    /// The Undo its line's press names, in this DM screen's file only (a campaign switch drops
    /// the store with the DM screen it belonged to): the file's bytes from before the act go
    /// back by the checked write, only while the file holds the bytes the act wrote.
    pub fn undo(&mut self, ticket: Ticket) -> Undone {
        let Some(shown) = self.undos.get_by(&ticket) else {
            return Undone::Gone;
        };
        let undo = shown.value();
        let (path, footer, shows) = (undo.file.0.clone(), undo.footer.clone(), undo.shows.clone());
        let (before, after) = (undo.before.clone(), undo.after.clone());
        if self.path().as_deref() != Some(path.as_path()) {
            return Undone::Gone;
        }
        let checked = write_checked(&path, Some(after), before.clone());
        // The one transition from the checked write's outcome: the ticket ends when the bytes
        // went back or the file holds others; a refused write or a file that could not be read
        // keeps it, with its own words.
        let (undone, said) = match checked {
            Checked::Written => (Undone::PutBack(shows), None),
            Checked::ChangedSince => (Undone::NothingPutBack, Some(Said::NothingPutBack)),
            Checked::Unread(cause) => (Undone::NotRead, Some(Said::NotRead(cause))),
            Checked::NotSaved(error) => (Undone::NotSaved, Some(Said::NotPutBack(error))),
        };
        let _ = self.undos.undo_by(ticket, |_| match undone {
            Undone::PutBack(_) | Undone::NothingPutBack => Ok(()),
            Undone::NotSaved | Undone::NotRead | Undone::Gone => Err(()),
        });
        self.answer = said.map(|said| Answer { footer, said });
        match undone {
            Undone::PutBack(_) => self.take(before),
            Undone::NothingPutBack => self.read_file(),
            Undone::NotSaved | Undone::NotRead | Undone::Gone => {}
        }
        undone
    }

    /// Where a line that names `footer` shows now: there while `drawn` says that tile draws its
    /// footer now, else in the page's footer.
    fn place_of(footer: &Footer, drawn: &impl Fn(&GridId, &TileId) -> bool) -> Footer {
        match footer {
            Footer::Tile { grid, tile } if drawn(grid, tile) => footer.clone(),
            _ => Footer::Page,
        }
    }

    /// Each line of `footer`: the result of the last write with its Undo, and the answer to an
    /// act that did not land, where they show now: `drawn` says whether a tile draws its own
    /// footer now (the page asks the view it draws; a tile's footer is drawn).
    pub fn footer<'f, A: Clone + 'static>(
        &self,
        frame: &'f PaneFrame,
        messages: &mut Messages<'f, A>,
        footer: &Footer,
        drawn: impl Fn(&GridId, &TileId) -> bool,
        undo: A,
    ) {
        if let Some(path) = self.path()
            && let Some(shown) = self.undos.get(&ScreenFile(path))
            && Self::place_of(&shown.value().footer, &drawn) == *footer
        {
            messages.kept(shown.outcome(frame, |kept| {
                KeptOutcome::Done(Done::new(kept.told.verb, kept.told.object.clone()).undo(undo))
            }));
        }
        if let Some(answer) = &self.answer
            && Self::place_of(&answer.footer, &drawn) == *footer
        {
            messages.outcome(FaultMessage::new(&WriteFault(&answer.said)));
        }
    }

    /// The domain refusal follows the active tab that owns it.
    pub fn tab_refusal<A: Clone + 'static>(
        &self,
        tab: &super::TabKey,
        messages: &mut Messages<'_, A>,
    ) {
        if let Some(refusal) = &self.refusal
            && &refusal.key == tab
        {
            messages.outcome(FaultMessage::new(&RefusalFault(&refusal.said)));
        }
    }
}
