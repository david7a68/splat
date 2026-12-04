//! Every act on `DM screen.json` goes through a hold and one commit.
//!
//! - **Hold.** [`DmScreen::hold`] names a target (a tile by its [`TileKey`], a grid by its
//!   [`GridKey`], the whole screen by its [`ScreenKey`]) in the file that issued it, with the
//!   target as it was then. Only `hold` makes a [`Held`]; it is not `Clone`.
//! - **Commit.** [`DmScreen::commit`] takes the hold and a typed act of its target ([`OnTile`],
//!   [`OnGrid`], [`OnScreen`]). In the same borrow as the write it checks that the file is the one
//!   that issued the hold and that the target is still as held; only then it makes the act on a
//!   copy and writes it. So a commit changes only the target it held, as it was held, and no act
//!   takes a bare id. A tile's hold also keeps the revision of what the file said for it
//!   (`file::FileSaid`), so a hand edit that the lenient load repairs to the same tile still
//!   refuses the commit, and Splat's own write of the whole file refuses none.
//! - **Who holds.** An act of one event (an arrow key, `Delete`, `Add tile`) holds and commits in
//!   that event. A hold that waits across events is owned by what waits: the mode's drag
//!   (`Mode::Arrange`), a settings draft ([`SettingsDraft`]), a grid's rename ([`GridRename`]).
//!   A refusal gives the hold back with its reason, so a dialog stays open.
use super::write::{Answer, Checked, Footer, Said, Told, Why, write_checked};
use super::{
    Change, DmScreen, Grid, GridId, GridKey, Kind, PinRef, Place, Screen, ScreenKey, Span, Tile,
    TileKey, file,
};
use crate::design::outcome::Verb;
use std::path::Path;

mod sealed {
    pub trait Sealed {}
}

/// What a hold can name: a tile, a grid or the whole screen, each with its own acts.
pub trait Target: sealed::Sealed + Sized {
    /// The acts on this target.
    type Act;
    /// The target as it is in the file: what a hold keeps and a commit compares.
    type Was: PartialEq;
    /// The file the target is in.
    fn file(&self) -> &Path;
    /// The target in `screen`, or `None` when it is not there.
    fn find(&self, screen: &Screen) -> Option<Self::Was>;
    /// The revision of what the file said for the target, when the target is a tile.
    fn said(&self, _said: &file::FileSaid) -> Option<file::SaidRevision> {
        None
    }
    /// Make `act` on `screen` (a copy): what the result line says, or why it does not apply.
    fn apply(&self, screen: &mut Screen, act: Self::Act) -> Result<Told, Why>;
    /// The footer that shows `act`'s result and Undo: the page's, unless the act is a tile's
    /// own change, which its tile's footer shows.
    fn footer(&self, _act: &Self::Act) -> Footer {
        Footer::Page
    }
    /// What the screen shows again when `act`'s Undo puts the bytes back.
    fn shows_after_undo(&self, _act: &Self::Act) -> super::write::Shows {
        super::write::Shows::Nothing
    }
}

/// A target as it was when the DM screen issued the hold. Only [`DmScreen::hold`] makes one, and
/// only [`DmScreen::commit`] uses it up.
pub struct Held<T: Target> {
    target: T,
    was: T::Was,
    /// The revision of what the file said for the target then (`Target::said`).
    said: Option<file::SaidRevision>,
}

impl<T: Target> Held<T> {
    pub fn target(&self) -> &T {
        &self.target
    }

    /// The target as it was held.
    pub fn was(&self) -> &T::Was {
        &self.was
    }
}

/// An act on one tile.
#[derive(Clone, Debug, PartialEq)]
pub enum OnTile {
    /// To another first cell, with its span.
    Move {
        col: u16,
        row: u32,
    },
    /// Another span, from its first cell.
    Resize(Span),
    Remove,
    /// The same kind with other settings.
    Settings(Kind),
    /// An entry tile's new last tab; an entry pinned already changes nothing.
    Pin(super::Fresh),
    /// Close an entry tile's tab for an entry.
    Unpin(PinRef),
}

/// An act on one grid.
#[derive(Clone, Debug, PartialEq)]
pub enum OnGrid {
    /// A new tile at its place.
    AddTile(Tile),
    Rename(String),
    /// The last grid cannot be removed.
    Remove,
}

/// An act on the whole screen.
#[derive(Clone, Debug, PartialEq)]
pub enum OnScreen {
    /// A new empty grid, `Grid N`, with the id the caller made.
    AddGrid(GridId),
}

/// What a commit did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Committed {
    /// Written, with its result and Undo in the page's footer.
    Written,
    /// The act would leave the file as it is: nothing was written.
    Unchanged,
}

/// Why a commit wrote nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    /// The target is no longer in the file (or the file is another campaign's).
    Gone,
    /// The target changed since it was held. The hold given back holds it as it is now, so a
    /// second commit replaces that change knowingly.
    Changed,
    /// `DM screen.json` cannot be read: Splat never replaces a file it could not read.
    Unreadable,
    /// The act does not apply (a taken cell, a blank name).
    Rule(Why),
    /// The file held other bytes than Splat read: they are kept and read now, and the page's
    /// footer says the change was not saved.
    ChangedOutside,
    /// The system refused the write; the page's footer says why.
    NotSaved(String),
}

/// A refused commit: why, and the hold back when its target is still there.
pub struct Refused<T: Target> {
    pub held_back: Option<Held<T>>,
    pub reason: Reason,
}

/// Work in progress on one target across events (a dialog): its hold and the DM's draft. The
/// hold is used up by each commit and comes back with a refusal while its target is there.
pub struct Pending<T: Target, D> {
    held: Option<Held<T>>,
    draft: D,
}

impl<T: Target, D> Pending<T, D> {
    pub fn draft(&self) -> &D {
        &self.draft
    }

    pub fn draft_mut(&mut self) -> &mut D {
        &mut self.draft
    }

    /// Whether it still holds its target: false once a refusal found the target gone.
    pub fn target_here(&self) -> bool {
        self.held.is_some()
    }

    /// Its target, while it holds one.
    pub fn target(&self) -> Option<&T> {
        self.held.as_ref().map(Held::target)
    }
}

/// A tile's settings in progress: the kind's own draft, bound to its tile as it was.
pub type SettingsDraft<D> = Pending<TileKey, D>;

/// A grid's new name in progress, bound to the grid as it was.
pub type GridRename = Pending<GridKey, String>;

impl sealed::Sealed for TileKey {}
impl sealed::Sealed for GridKey {}
impl sealed::Sealed for ScreenKey {}

/// The grid with id `id` in `screen`, to change.
fn grid_mut<'s>(screen: &'s mut Screen, id: &GridId) -> Result<&'s mut Grid, Why> {
    screen
        .grids_mut()
        .iter_mut()
        .find(|grid| grid.id == *id)
        .ok_or(Why::Grid(super::grid::Refused::NoSuchTile))
}

impl Target for TileKey {
    type Act = OnTile;
    type Was = Tile;

    fn file(&self) -> &Path {
        TileKey::file(self)
    }

    fn find(&self, screen: &Screen) -> Option<Tile> {
        screen
            .grids()
            .iter()
            .find(|grid| grid.id == *self.grid())?
            .tile(self.tile())
            .cloned()
    }

    fn said(&self, said: &file::FileSaid) -> Option<file::SaidRevision> {
        said.of(self.grid(), self.tile())
    }

    fn apply(&self, screen: &mut Screen, act: OnTile) -> Result<Told, Why> {
        let grid = grid_mut(screen, self.grid())?;
        let tile = grid
            .tile(self.tile())
            .ok_or(Why::Grid(super::grid::Refused::NoSuchTile))?;
        let (place, title) = (tile.place, tile.kind.title().to_string());
        let mut to_place = |to: Option<Place>, verb: Verb| {
            let to = to.ok_or(Why::Outside)?;
            if to == place {
                return Err(Why::NoChange);
            }
            grid.apply(Change::Place {
                tile: self.tile().clone(),
                to,
            })
            .map_err(Why::Grid)?;
            Ok(Told::of(verb, &title))
        };
        match act {
            OnTile::Move { col, row } => to_place(Place::new(col, row, place.span()), Verb::Move),
            OnTile::Resize(span) => {
                to_place(Place::new(place.col(), place.row(), span), Verb::Resize)
            }
            OnTile::Remove => {
                grid.apply(Change::Remove(self.tile().clone()))
                    .map_err(Why::Grid)?;
                Ok(Told::of(Verb::Remove, &title))
            }
            OnTile::Settings(kind) => {
                let held = grid
                    .kind_mut(self.tile())
                    .ok_or(Why::Grid(super::grid::Refused::NoSuchTile))?;
                if std::mem::discriminant(held) != std::mem::discriminant(&kind) {
                    return Err(Why::OtherKind);
                }
                if *held == kind {
                    return Err(Why::NoChange);
                }
                *held = kind;
                Ok(Told::of(Verb::Change, &title))
            }
            OnTile::Pin(fresh) => {
                // A Fresh was made against these pins as held: the entry has no tab.
                let told = Told::of(Verb::Pin, fresh.name());
                pins_mut(grid, self)?.pin(fresh);
                Ok(told)
            }
            OnTile::Unpin(entry) => {
                let (_, closed) = pins_mut(grid, self)?.close(&entry).ok_or(Why::NoChange)?;
                Ok(Told::of(Verb::Close, &closed.name))
            }
        }
    }

    fn shows_after_undo(&self, act: &OnTile) -> super::write::Shows {
        match act {
            OnTile::Unpin(pin) => super::write::Shows::Tab {
                tile: self.clone(),
                pin: pin.clone(),
            },
            OnTile::Pin(_)
            | OnTile::Move { .. }
            | OnTile::Resize(_)
            | OnTile::Remove
            | OnTile::Settings(_) => super::write::Shows::Nothing,
        }
    }

    fn footer(&self, act: &OnTile) -> Footer {
        match act {
            OnTile::Pin(_) | OnTile::Unpin(_) => Footer::Tile {
                grid: self.grid().clone(),
                tile: self.tile().clone(),
            },
            OnTile::Move { .. } | OnTile::Resize(_) | OnTile::Remove | OnTile::Settings(_) => {
                Footer::Page
            }
        }
    }
}

/// The pins of entry tile `key` in `grid`, to change.
fn pins_mut<'g>(grid: &'g mut Grid, key: &TileKey) -> Result<&'g mut super::Pins, Why> {
    match grid
        .kind_mut(key.tile())
        .ok_or(Why::Grid(super::grid::Refused::NoSuchTile))?
    {
        Kind::Entries(pins) => Ok(pins),
        _ => Err(Why::OtherKind),
    }
}

impl Target for GridKey {
    type Act = OnGrid;
    type Was = Grid;

    fn file(&self) -> &Path {
        GridKey::file(self)
    }

    fn find(&self, screen: &Screen) -> Option<Grid> {
        screen
            .grids()
            .iter()
            .find(|grid| grid.id == *self.grid())
            .cloned()
    }

    fn apply(&self, screen: &mut Screen, act: OnGrid) -> Result<Told, Why> {
        match act {
            OnGrid::AddTile(tile) => {
                let told = Told::of(Verb::Add, tile.kind.title().words());
                grid_mut(screen, self.grid())?
                    .apply(Change::Add(tile))
                    .map_err(Why::Grid)?;
                Ok(told)
            }
            OnGrid::Rename(name) => {
                let name = name.trim().to_owned();
                if name.is_empty() {
                    return Err(Why::BlankName);
                }
                let grid = grid_mut(screen, self.grid())?;
                if grid.name == name {
                    return Err(Why::NoChange);
                }
                grid.name = name;
                Ok(Told::of(Verb::Rename, &grid.name))
            }
            OnGrid::Remove => {
                if screen.grids().len() == 1 {
                    return Err(Why::LastGrid);
                }
                let at = screen
                    .grids()
                    .iter()
                    .position(|grid| grid.id == *self.grid())
                    .ok_or(Why::Grid(super::grid::Refused::NoSuchTile))?;
                let removed = screen.grids_mut().remove(at);
                Ok(Told::of(Verb::Remove, &removed.name))
            }
        }
    }
}

impl Target for ScreenKey {
    type Act = OnScreen;
    type Was = Screen;

    fn file(&self) -> &Path {
        ScreenKey::file(self)
    }

    fn find(&self, screen: &Screen) -> Option<Screen> {
        Some(screen.clone())
    }

    fn apply(&self, screen: &mut Screen, act: OnScreen) -> Result<Told, Why> {
        match act {
            OnScreen::AddGrid(id) => {
                if screen.grids().iter().any(|grid| grid.id == id) {
                    return Err(Why::NoChange);
                }
                let name = (screen.grids().len() + 1..)
                    .map(|n| format!("Grid {n}"))
                    .find(|name| screen.grids().iter().all(|grid| grid.name != *name))
                    .expect("one of more names than grids is free");
                let told = Told::of(Verb::Add, &name);
                screen.grids_mut().push(Grid::new(id, name));
                Ok(told)
            }
        }
    }
}

impl DmScreen {
    /// A hold of `target` as it is now, in the file this DM screen follows; `None` when the
    /// target is not there or the file cannot be read.
    pub fn hold<T: Target>(&self, target: T) -> Option<Held<T>> {
        if self.path().as_deref() != Some(target.file()) {
            return None;
        }
        let was = target.find(self.screen().ok()?)?;
        let said = target.said(&self.said);
        Some(Held { target, was, said })
    }

    /// Whether `held`'s target is still as it was held, in the file that issued it.
    pub fn still_as_held<T: Target>(&self, held: &Held<T>) -> bool {
        self.path().as_deref() == Some(held.target.file())
            && self
                .screen()
                .ok()
                .and_then(|screen| held.target.find(screen))
                .is_some_and(|now| now == held.was)
            && held.target.said(&self.said) == held.said
    }

    /// The one commit of an act on `DM screen.json`. It uses up `held`, and in this one borrow
    /// checks that the file is the one that issued it and that its target is still as held;
    /// then it makes `act` on a copy and writes the whole file only while it holds the bytes
    /// Splat read. Every write ends the older Undo and keeps its own result with Undo in the
    /// page's footer. A refusal says why, with the hold back while its target is there.
    pub fn commit<T: Target>(
        &mut self,
        held: Held<T>,
        act: T::Act,
    ) -> Result<Committed, Box<Refused<T>>> {
        let refuse = |held_back: Option<Held<T>>, reason: Reason| {
            Err(Box::new(Refused { held_back, reason }))
        };
        let Held { target, was, said } = held;
        if self.path().as_deref() != Some(target.file()) {
            return refuse(None, Reason::Gone);
        }
        let (Ok(screen), Some(read)) = (self.read.as_ref(), self.bytes.clone()) else {
            return refuse(Some(Held { target, was, said }), Reason::Unreadable);
        };
        // The check: the target is as it was held, and the file said the same for it.
        let said_now = target.said(&self.said);
        match target.find(screen) {
            None => return refuse(None, Reason::Gone),
            Some(now) if now != was || said_now != said => {
                let held = Held {
                    target,
                    was: now,
                    said: said_now,
                };
                return refuse(Some(held), Reason::Changed);
            }
            Some(_) => {}
        }
        let footer = target.footer(&act);
        let shows = target.shows_after_undo(&act);
        let mut next = screen.clone();
        let told = match target.apply(&mut next, act) {
            Ok(told) => told,
            Err(Why::NoChange) => return Ok(Committed::Unchanged),
            Err(why) => return refuse(Some(Held { target, was, said }), Reason::Rule(why)),
        };
        let bytes = file::write(&next);
        let path = target.file().to_path_buf();
        match write_checked(&path, read.clone(), Some(bytes.clone())) {
            Checked::Written => {
                // Splat's own words for every tile: the read of these bytes moves no revision.
                self.said.wrote(&next);
                self.wrote(path, footer, told, shows, read, bytes);
                Ok(Committed::Written)
            }
            Checked::ChangedSince => {
                self.answer = Some(Answer {
                    footer,
                    said: Said::ChangedOutside,
                });
                self.read_file();
                // `Gone` only when the file parses and has no such target: a file that does
                // not parse for a moment (a sync between its steps) keeps the hold.
                let Ok(screen) = self.screen() else {
                    return refuse(Some(Held { target, was, said }), Reason::Unreadable);
                };
                let said_now = target.said(&self.said);
                match target.find(screen) {
                    None => refuse(None, Reason::Gone),
                    Some(now) if now != was || said_now != said => {
                        let held = Held {
                            target,
                            was: now,
                            said: said_now,
                        };
                        refuse(Some(held), Reason::Changed)
                    }
                    Some(_) => refuse(Some(Held { target, was, said }), Reason::ChangedOutside),
                }
            }
            Checked::Unread(cause) => {
                self.answer = Some(Answer {
                    footer,
                    said: Said::NotRead(cause),
                });
                refuse(Some(Held { target, was, said }), Reason::Unreadable)
            }
            Checked::NotSaved(error) => {
                self.answer = Some(Answer {
                    footer,
                    said: Said::NotSaved(error.clone()),
                });
                refuse(Some(Held { target, was, said }), Reason::NotSaved(error))
            }
        }
    }

    /// Work in progress on `target`, as `make` starts it from the target as it is (`None`:
    /// nothing to start, or the target is not here).
    pub fn pending<T: Target, D>(
        &self,
        target: T,
        make: impl FnOnce(&T::Was) -> Option<D>,
    ) -> Option<Pending<T, D>> {
        let held = self.hold(target)?;
        let draft = make(&held.was)?;
        Some(Pending {
            held: Some(held),
            draft,
        })
    }

    /// Commit `act` for work in progress: its hold is used up, and comes back with a refusal
    /// while its target is there (so `Changed` begins it from the target as it is now).
    pub fn commit_pending<T: Target, D>(
        &mut self,
        pending: &mut Pending<T, D>,
        act: T::Act,
    ) -> Result<Committed, Reason> {
        let Some(held) = pending.held.take() else {
            return Err(Reason::Gone);
        };
        self.commit(held, act).map_err(|refused| {
            let Refused { held_back, reason } = *refused;
            pending.held = held_back;
            reason
        })
    }
}
