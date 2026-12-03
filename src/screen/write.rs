//! The one write of `DM screen.json` ([`DmScreen::put`]) and the acts that call it: the page's
//! arrange acts ([`DmScreen::arrange`]), a tile's own change of its settings or pins
//! ([`DmScreen::edit_tile`]) and the Undo of either ([`DmScreen::undo`]).
//!
//! - **Only over the bytes Splat read.** The file is replaced whole (the shared batch write: a
//!   temporary file, then a rename) and only while it still holds the bytes Splat read. When it
//!   holds others, Splat writes nothing, reads them, and says `DM screen.json changed outside
//!   Splat. Your last change was not saved.` A file Splat cannot read is never replaced.
//! - **The Undo rule.** Every write by Splat ends the Undo over the file, whatever made the
//!   write, before it records its own: so the Undo of an older act can never put back bytes
//!   that would lose a later change. A change of the file from outside ends it too
//!   (`DmScreen::read_file`), as does the end of the session.
//! - **Exact bytes.** An Undo puts back the file's bytes from before its act (no file, when the
//!   act made it), and refuses with `Nothing was put back. DM screen.json changed since.` when
//!   the file holds other bytes than the act wrote.
// Until Arrange mode (step 1b, item 3) and the tile kinds' own changes call them, the acts are
// called by the model's tests only.
#![cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "Arrange mode and the tile kinds call the acts next"
    )
)]
use super::{Change, DmScreen, Grid, GridId, Kind, Screen, TileId, file};
use crate::design::outcome::{
    Done, FaultMessage, KeptOutcome, Messages, PaneFrame, Sentence, Severity, Verb,
};
use crate::design::results::{
    DiskChanged, Ends, FailedAct, File, Kept, Limit, Owner, OwnerChanged, Press, Refusal, Ticket,
};
use std::path::{Path, PathBuf};

/// An arrange act of the page.
#[derive(Clone, Debug, PartialEq)]
pub enum Arrange {
    /// A tile added, moved, resized or removed (`Grid::apply`).
    Tiles {
        grid: GridId,
        change: Change,
    },
    /// A new empty grid, `Grid N`, with the id the caller made.
    AddGrid {
        id: GridId,
    },
    RenameGrid {
        grid: GridId,
        name: String,
    },
    /// The last grid cannot be removed.
    RemoveGrid {
        grid: GridId,
    },
    /// A tile's new settings, from its kind's settings form: the same kind with other
    /// settings. Its result line is the page's (`Changed “NPCs”.`).
    Settings {
        grid: GridId,
        tile: TileId,
        kind: Kind,
    },
}

/// Why an act wrote nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotWritten {
    /// The act does not apply; nothing changed.
    Refused(Why),
    /// `DM screen.json` cannot be read: Splat never replaces a file it could not read.
    Unreadable,
    /// The file held other bytes than Splat read: they are kept and read now.
    ChangedOutside,
    /// The system refused the write.
    NotSaved(String),
}

/// Why an act does not apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The grid's own rule (`grid::Refused`): a taken cell, a span under the least.
    Grid(super::grid::Refused),
    NoSuchGrid,
    NoSuchTile,
    /// `A DM screen has at least one grid.`
    LastGrid,
    BlankName,
    /// The act would leave the file as it is.
    NoChange,
    /// Settings of another kind than the tile's.
    OtherKind,
}

/// What a written act says in its footer, typed: `Removed “NPCs”.` with `Undo remove “NPCs”`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told {
    pub verb: Verb,
    /// The object as the line names it, quotes and all: `“NPCs”`.
    pub object: String,
}

impl Told {
    /// `verb` on the thing named `name`, in quotes.
    pub fn of(verb: Verb, name: &str) -> Self {
        Self {
            verb,
            object: format!("“{name}”"),
        }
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

/// A write that did not land, said in the page's footer until the next write lands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    ChangedOutside,
    NotSaved(String),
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
        // Every write by Splat ends it (`DmScreen::put`).
        owner_changed: OwnerChanged::Ends,
        // A change from outside ends it, unless the file still holds what the act wrote.
        disk_changed: DiskChanged::Checked,
        press: Press::Undo,
    };
    fn owner(&self) -> ScreenFile {
        self.file.clone()
    }
}

impl Screen {
    /// Make `act` on this screen: what its result line says, or why it does not apply.
    fn arrange(&mut self, act: Arrange) -> Result<Told, Why> {
        let grid_at = |screen: &Self, id: &GridId| {
            screen
                .grids()
                .iter()
                .position(|grid| grid.id == *id)
                .ok_or(Why::NoSuchGrid)
        };
        match act {
            Arrange::Tiles { grid, change } => {
                let at = grid_at(self, &grid)?;
                let grid = &mut self.grids_mut()[at];
                let told = told_of(grid, &change)?;
                grid.apply(change).map_err(Why::Grid)?;
                Ok(told)
            }
            Arrange::AddGrid { id } => {
                if self.grids().iter().any(|grid| grid.id == id) {
                    return Err(Why::NoChange);
                }
                let name = (self.grids().len() + 1..)
                    .map(|n| format!("Grid {n}"))
                    .find(|name| self.grids().iter().all(|grid| grid.name != *name))
                    .expect("a free name");
                let told = Told::of(Verb::Add, &name);
                self.grids_mut().push(Grid::new(id, name));
                Ok(told)
            }
            Arrange::RenameGrid { grid, name } => {
                let at = grid_at(self, &grid)?;
                let name = name.trim().to_owned();
                if name.is_empty() {
                    return Err(Why::BlankName);
                }
                let grid = &mut self.grids_mut()[at];
                if grid.name == name {
                    return Err(Why::NoChange);
                }
                grid.name = name;
                Ok(Told::of(Verb::Rename, &grid.name))
            }
            Arrange::Settings { grid, tile, kind } => {
                let at = grid_at(self, &grid)?;
                let held = self.grids_mut()[at]
                    .kind_mut(&tile)
                    .ok_or(Why::NoSuchTile)?;
                if std::mem::discriminant(held) != std::mem::discriminant(&kind) {
                    return Err(Why::OtherKind);
                }
                if *held == kind {
                    return Err(Why::NoChange);
                }
                *held = kind;
                Ok(Told::of(Verb::Change, &held.title()))
            }
            Arrange::RemoveGrid { grid } => {
                let at = grid_at(self, &grid)?;
                if self.grids().len() == 1 {
                    return Err(Why::LastGrid);
                }
                let removed = self.grids_mut().remove(at);
                Ok(Told::of(Verb::Remove, &removed.name))
            }
        }
    }
}

/// What a change of `grid`'s tiles says: added, moved, resized or removed, by the tile's title.
fn told_of(grid: &Grid, change: &Change) -> Result<Told, Why> {
    match change {
        Change::Add(tile) => Ok(Told::of(Verb::Add, &tile.kind.title())),
        Change::Place { tile, to } => {
            let tile = grid.tile(tile).ok_or(Why::NoSuchTile)?;
            if tile.place == *to {
                return Err(Why::NoChange);
            }
            let verb = if tile.place.span() == to.span() {
                Verb::Move
            } else {
                Verb::Resize
            };
            Ok(Told::of(verb, &tile.kind.title()))
        }
        Change::Remove(tile) => {
            let tile = grid.tile(tile).ok_or(Why::NoSuchTile)?;
            Ok(Told::of(Verb::Remove, &tile.kind.title()))
        }
    }
}

/// The page's notice of a write that did not land, as a fault of the save.
struct WriteFault<'a>(&'a Notice);

impl crate::design::outcome::Fault for WriteFault<'_> {
    fn severity(&self) -> Severity {
        Severity::NotSaved
    }
    fn cause(&self) -> Sentence {
        match self.0 {
            Notice::ChangedOutside => crate::sentence!(
                "DM screen.json changed outside Splat. Your last change was not saved."
            ),
            Notice::NotSaved(error) => crate::timeline::page::as_sentence(&format!(
                "Splat could not save DM screen.json: {error}"
            )),
        }
    }
}

impl DmScreen {
    /// An arrange act of the page, written at once. Its result line, with Undo, is in the
    /// page's footer.
    pub fn arrange(&mut self, act: Arrange) -> Result<(), NotWritten> {
        let mut next = self.writable()?.clone();
        let told = next.arrange(act).map_err(NotWritten::Refused)?;
        self.put(Some(file::write(&next)), Some((Footer::Page, told)))
    }

    /// A tile's own change (a pin added or closed, a change of its settings), written at once:
    /// `edit` changes the tile's typed kind and says what it did, or `None` when it changed
    /// nothing. The result line, with Undo, is in that tile's footer.
    pub fn edit_tile(
        &mut self,
        grid: &GridId,
        tile: &TileId,
        edit: impl FnOnce(&mut Kind) -> Option<Told>,
    ) -> Result<(), NotWritten> {
        let mut next = self.writable()?.clone();
        let kind = next
            .grids_mut()
            .iter_mut()
            .find(|g| g.id == *grid)
            .ok_or(NotWritten::Refused(Why::NoSuchGrid))?
            .kind_mut(tile)
            .ok_or(NotWritten::Refused(Why::NoSuchTile))?;
        let told = edit(kind).ok_or(NotWritten::Refused(Why::NoChange))?;
        let footer = Footer::Tile {
            grid: grid.clone(),
            tile: tile.clone(),
        };
        self.put(Some(file::write(&next)), Some((footer, told)))
    }

    /// The Undo its line's press names: the file's bytes from before the act go back, or, when
    /// the file holds other bytes than the act wrote, nothing does and the line says why.
    pub fn undo(&mut self, ticket: Ticket) -> Result<(), NotWritten> {
        let Some(shown) = self.undos.get_by(&ticket) else {
            return Ok(());
        };
        let (before, after) = (shown.value().before.clone(), shown.value().after.clone());
        let disk = self.path().and_then(|path| std::fs::read(path).ok());
        if disk.as_deref() != Some(after.as_slice()) {
            let _ = self.undos.undo_or_refuse(ticket, |_| {
                Err::<(), _>(Refusal::at_limit(
                    FailedAct::NothingPutBack,
                    Limit::ChangedSince(File::DmScreen),
                ))
            });
            self.read_file();
            return Ok(());
        }
        self.put(before, None)
    }

    /// The screen a write starts from: the one read, while the file can be read.
    fn writable(&self) -> Result<&Screen, NotWritten> {
        self.read.as_ref().map_err(|_| NotWritten::Unreadable)
    }

    /// The one write of `DM screen.json`: `bytes` (or no file) in place of the bytes Splat
    /// read, only while the file still holds them; then the Undo over the file ends, and
    /// `result` (where it shows and what it says) is kept with its Undo.
    fn put(
        &mut self,
        bytes: Option<Vec<u8>>,
        result: Option<(Footer, Told)>,
    ) -> Result<(), NotWritten> {
        let path = self.path().ok_or(NotWritten::Unreadable)?;
        let Some(read) = self.bytes.clone() else {
            return Err(NotWritten::Unreadable);
        };
        let disk = |path: &Path| std::fs::read(path).ok();
        // The batch write replaces the file only while it holds `read` (its one check).
        let written = splat_campaign::file_batch::apply(&[splat_campaign::file_batch::Change {
            path: path.clone(),
            before: read.clone(),
            after: bytes.clone(),
        }]);
        if let Err(error) = written {
            if disk(&path) != read {
                return Err(self.changed_outside());
            }
            self.notice = Some(Notice::NotSaved(error.clone()));
            return Err(NotWritten::NotSaved(error));
        }
        // The Undo rule: this write ends the Undo over the file, whatever made it.
        let file = ScreenFile(path);
        self.undos.owner_changed(&file);
        if let (Some((footer, told)), Some(after)) = (result, bytes.clone()) {
            self.undos.record(ScreenUndo {
                file,
                footer,
                told,
                before: read,
                after,
            });
        }
        self.notice = None;
        self.take(bytes);
        Ok(())
    }

    /// The file holds other bytes than Splat read: read them, and say the change was not saved.
    fn changed_outside(&mut self) -> NotWritten {
        self.read_file();
        self.notice = Some(Notice::ChangedOutside);
        NotWritten::ChangedOutside
    }

    /// Each footer line of `footer`: the result of the last write with its Undo, when it shows
    /// there; on the page, a write that did not land.
    pub fn footer<'f>(
        &self,
        frame: &'f PaneFrame,
        messages: &mut Messages<'f, FooterAct>,
        footer: &Footer,
    ) {
        if let Some(path) = self.path()
            && let Some(shown) = self.undos.get(&ScreenFile(path))
            && shown.value().footer == *footer
        {
            messages.kept(shown.outcome(frame, |undo| {
                KeptOutcome::Done(
                    Done::new(undo.told.verb, undo.told.object.clone()).undo(FooterAct::Undo),
                )
            }));
        }
        if *footer == Footer::Page
            && let Some(notice) = &self.notice
        {
            messages.outcome(FaultMessage::new(&WriteFault(notice)));
        }
    }
}
