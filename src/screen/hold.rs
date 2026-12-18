//! Every act on `DM screen.json` goes through a hold and one commit.
//!
//! - **Hold.** [`DmScreen::hold`] names a target (a tile by its [`TileKey`], a grid by its
//!   [`GridKey`], the whole screen by its [`ScreenKey`]) in the file that issued it, with the
//!   target as it was then. Only `hold` makes a [`Held`]; it is not `Clone`.
//! - **Commit.** [`DmScreen::commit`] takes the hold and a typed act of its target ([`OnTile`],
//!   [`OnGrid`], [`OnScreen`]). In the same borrow as the write it checks that the file is the one
//!   that issued the hold and that the target is still as held; only then it makes the act on a
//!   copy and writes it. So a commit changes only the target it held, as it was held, and no act
//!   takes a bare id. A tab or settings change holds its entire tile, including the
//!   tab order, placement and any extra fields.
//! - **Who holds.** An act of one event (an arrow key, `Delete`, `Add tile`) holds and commits in
//!   that event. A hold that waits across events is owned by what waits: the mode's drag
//!   (`Mode::Arrange`), a settings draft ([`SettingsDraft`]), a grid's rename ([`GridRename`]).
//!   A refusal gives the hold back with its reason, so a dialog stays open.
use super::ScreenFile;
use super::write::{Answer, Checked, Said, Told, Why, write_checked};
use super::{
    Change, DmScreen, Grid, GridId, GridKey, Kind, Place, Screen, ScreenKey, Span, TabId, TabKey,
    Tile, TileKey, file,
};
use crate::design::outcome::Verb;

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
    fn file(&self) -> &ScreenFile;
    /// The target in `screen`, or `None` when it is not there.
    fn find(&self, screen: &Screen) -> Option<Self::Was>;
    /// Make `act` on `screen` (a copy): what the result line says, or why it does not apply.
    fn apply(&self, screen: &mut Screen, act: Self::Act) -> Result<Told, Why>;
    /// What the screen shows again when `act`'s Undo puts the bytes back.
    fn shows_after_undo(&self, _act: &Self::Act, _was: &Self::Was) -> super::write::Shows {
        super::write::Shows::Nothing
    }
}

/// A target as it was when the DM screen issued the hold. Only [`DmScreen::hold`] makes one, and
/// only [`DmScreen::commit`] uses it up.
pub struct Held<T: Target> {
    target: T,
    was: T::Was,
}

impl<T: Target> Held<T> {
    pub fn target(&self) -> &T {
        &self.target
    }

    /// The target as it was held.
    pub fn was(&self) -> &T::Was {
        &self.was
    }

    /// Only a successful read can prove that the target is gone.
    fn check(mut self, screen: &Screen) -> Result<Self, Box<Refused<T>>> {
        match self.target.find(screen) {
            None => Err(Box::new(Refused {
                held_back: None,
                reason: Reason::Gone,
            })),
            Some(now) if now != self.was => {
                self.was = now;
                Err(Box::new(Refused {
                    held_back: Some(self),
                    reason: Reason::Changed,
                }))
            }
            Some(_) => Ok(self),
        }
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
    /// Add a view to the end of this tile's tabs.
    AddTab(AddTab),
    /// Keep the original tile and its tabs on one side. Both changes are made on
    /// the commit's private copy and share a single checked write and Undo.
    Split {
        keep: Place,
        new: Tile,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct AddTab {
    id: TabId,
    kind: Kind,
    preferred: Option<TabId>,
}

impl OnTile {
    pub fn add_tab(kind: Kind, preferred: Option<TabId>) -> Self {
        Self::AddTab(AddTab {
            id: TabId::new(),
            kind,
            preferred,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum OnTab {
    Remove,
    Move(super::TabMove),
    ReplaceEntry(super::Pin),
}

/// Settings of one tab kind. The hold and its edit carry the same Rust type.
pub trait TabSettings: sealed::Sealed + Clone + PartialEq {
    fn read(kind: &Kind) -> Option<&Self>;
    fn edit(kind: &mut Kind) -> Option<&mut Self>;
}

impl sealed::Sealed for super::Section {}
impl TabSettings for super::Section {
    fn read(kind: &Kind) -> Option<&Self> {
        if let Kind::Section(value) = kind {
            Some(value)
        } else {
            None
        }
    }
    fn edit(kind: &mut Kind) -> Option<&mut Self> {
        if let Kind::Section(value) = kind {
            Some(value)
        } else {
            None
        }
    }
}

impl sealed::Sealed for super::QuickActions {}
impl TabSettings for super::QuickActions {
    fn read(kind: &Kind) -> Option<&Self> {
        if let Kind::QuickActions(value) = kind {
            Some(value)
        } else {
            None
        }
    }
    fn edit(kind: &mut Kind) -> Option<&mut Self> {
        if let Kind::QuickActions(value) = kind {
            Some(value)
        } else {
            None
        }
    }
}

fn replace<T: PartialEq>(current: &mut T, edit: T) -> Result<(), Why> {
    if *current == edit {
        return Err(Why::NoChange);
    }
    *current = edit;
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabSelection {
    pub tile: TileKey,
    pub preferred: Option<TabId>,
}

/// An act on one grid.
#[derive(Clone, Debug, PartialEq)]
pub enum OnGrid {
    /// A new tile at its place.
    AddTile(Tile),
    Swap(super::TileId, super::TileId),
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Committed {
    /// Written, with its result and Undo in the page's footer.
    Written,
    TabsChanged(TabSelection),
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
    pub fn was(&self) -> Option<&T::Was> {
        self.held.as_ref().map(Held::was)
    }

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
pub type SettingsDraft<T, D> = Pending<SettingsKey<T>, D>;

pub struct SettingsKey<T> {
    tab: TabKey,
    kind: std::marker::PhantomData<fn() -> T>,
}

impl<T: TabSettings> sealed::Sealed for SettingsKey<T> {}

impl<T: TabSettings, D> SettingsDraft<T, D> {
    pub fn settings(&self) -> Option<&T> {
        T::read(self.was()?.kind())
    }
}

impl<T: TabSettings> Target for SettingsKey<T> {
    type Act = T;
    type Was = HeldTab;

    fn file(&self) -> &ScreenFile {
        self.tab.file()
    }

    fn find(&self, screen: &Screen) -> Option<HeldTab> {
        let tab = self.tab.find(screen)?;
        T::read(tab.kind())?;
        Some(tab)
    }

    fn apply(&self, screen: &mut Screen, edit: T) -> Result<Told, Why> {
        let grid = grid_mut(screen, self.tab.grid())?;
        grid.edit_tabs(self.tab.tile(), |tabs| {
            let kind = tabs.kind_mut(self.tab.tab()).ok_or(Why::NoChange)?;
            let Some(current) = T::edit(kind) else {
                return Err(Why::NoChange);
            };
            replace(current, edit)?;
            Ok(Told::named(
                Verb::Change,
                "settings for",
                kind.title().words(),
            ))
        })
    }
}

/// A grid's new name in progress, bound to the grid as it was.
pub type GridRename = Pending<GridKey, String>;

impl sealed::Sealed for TileKey {}
impl sealed::Sealed for TabKey {}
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

    fn file(&self) -> &ScreenFile {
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

    fn apply(&self, screen: &mut Screen, act: OnTile) -> Result<Told, Why> {
        let grid = grid_mut(screen, self.grid())?;
        let tile = grid
            .tile(self.tile())
            .ok_or(Why::Grid(super::grid::Refused::NoSuchTile))?;
        let (place, title) = (tile.place, tile.title().to_string());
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
            OnTile::Split { keep, new } => {
                let told = Told::of(Verb::Pin, new.title().words());
                grid.apply(Change::Place {
                    tile: self.tile().clone(),
                    to: keep,
                })
                .map_err(Why::Grid)?;
                grid.apply(Change::Add(new)).map_err(Why::Grid)?;
                Ok(told)
            }
            OnTile::Remove => {
                grid.apply(Change::Remove(self.tile().clone()))
                    .map_err(Why::Grid)?;
                Ok(Told::named(Verb::Remove, "tile", &title))
            }
            OnTile::AddTab(AddTab { id, kind, .. }) => {
                let title = kind.title();
                let verb = if matches!(kind, Kind::Entry(_)) {
                    Verb::Pin
                } else {
                    Verb::Add
                };
                let id = grid.add_tab(self.tile(), id, kind)?;
                Ok(Told::of(verb, title.words()).select(self.clone(), Some(id)))
            }
        }
    }

    fn shows_after_undo(&self, act: &OnTile, was: &Tile) -> super::write::Shows {
        match act {
            OnTile::AddTab(AddTab { preferred, .. }) => {
                super::write::Shows::TabAdded(TabSelection {
                    tile: self.clone(),
                    preferred: was
                        .tabs()
                        .selected(preferred.as_ref())
                        .map(|tab| tab.tab().id().clone()),
                })
            }
            _ => super::write::Shows::Nothing,
        }
    }
}

/// Tab order and position matter when a button on a tab is pressed.
#[derive(Clone, Debug, PartialEq)]
pub struct HeldTab {
    tile: Tile,
    at: usize,
}

impl HeldTab {
    pub fn kind(&self) -> &Kind {
        self.tile.tabs().as_slice()[self.at].kind()
    }
}

impl Target for TabKey {
    type Act = OnTab;
    type Was = HeldTab;

    fn file(&self) -> &ScreenFile {
        TabKey::file(self)
    }

    fn find(&self, screen: &Screen) -> Option<HeldTab> {
        let tile = self.tile_key().find(screen)?;
        let at = tile
            .tabs()
            .as_slice()
            .iter()
            .position(|tab| tab.id() == self.tab())?;
        Some(HeldTab { tile, at })
    }

    fn apply(&self, screen: &mut Screen, act: OnTab) -> Result<Told, Why> {
        let grid = grid_mut(screen, self.grid())?;
        grid.edit_tabs(self.tile(), |tabs| match act {
            OnTab::Remove => {
                let (closed, next) = tabs.close(self.tab()).ok_or(Why::NoChange)?;
                Ok(
                    Told::named(Verb::Remove, "tab", closed.kind().title().words())
                        .select(self.tile_key().clone(), next),
                )
            }
            OnTab::Move(direction) => {
                let tab = tabs.move_tab(self.tab(), direction)?;
                Ok(Told::named(Verb::Move, "tab", tab.kind().title().words()))
            }
            OnTab::ReplaceEntry(pin) => {
                let name = pin.name.clone();
                tabs.replace_entry(self.tab(), pin)?;
                Ok(Told::of(Verb::Replace, &name))
            }
        })
    }

    fn shows_after_undo(&self, act: &OnTab, _: &HeldTab) -> super::write::Shows {
        if !matches!(act, OnTab::Remove) {
            return super::write::Shows::Nothing;
        }
        super::write::Shows::Tab(TabSelection {
            tile: self.tile_key().clone(),
            preferred: Some(self.tab().clone()),
        })
    }
}

impl Target for GridKey {
    type Act = OnGrid;
    type Was = Grid;

    fn file(&self) -> &ScreenFile {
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
            OnGrid::Swap(a, b) => {
                let grid = grid_mut(screen, self.grid())?;
                let title = grid.tile(&a).ok_or(Why::NoChange)?.title();
                let other = grid.tile(&b).ok_or(Why::NoChange)?.title();
                grid.apply(Change::Swap(a, b)).map_err(Why::Grid)?;
                Ok(Told::of(Verb::Swap, &format!("{title}” and “{other}")))
            }
            OnGrid::AddTile(tile) => {
                let told = Told::of(Verb::Add, tile.title().words());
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
                Ok(Told::named(Verb::Remove, "grid", &removed.name))
            }
        }
    }
}

impl Target for ScreenKey {
    type Act = OnScreen;
    type Was = Screen;

    fn file(&self) -> &ScreenFile {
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
        if self.file().as_ref() != Some(target.file()) {
            return None;
        }
        let was = target.find(self.screen().ok()?)?;
        Some(Held { target, was })
    }

    /// Whether `held`'s target is still as it was held, in the file that issued it.
    pub fn still_as_held<T: Target>(&self, held: &Held<T>) -> bool {
        self.file().as_ref() == Some(held.target.file())
            && self
                .screen()
                .ok()
                .and_then(|screen| held.target.find(screen))
                .is_some_and(|now| now == held.was)
    }

    /// The one commit of an act on `DM screen.json`. It uses up `held`, and in this one borrow
    /// checks that the file is the one that issued it and that its target is still as held;
    /// then it makes `act` on a copy and writes the whole file only while it holds the bytes
    /// Splat read. Each write replaces the affected tiles' results with its own Undo in the
    /// page's footer. A refusal says why, with the hold back while its target is there.
    pub fn commit<T: Target>(
        &mut self,
        held: Held<T>,
        act: T::Act,
    ) -> Result<Committed, Box<Refused<T>>> {
        self.commit_as(held, act, None)
    }

    /// A tile or tab in this window can have a different displayed name from the file's
    /// first tab. Keep that name on the result and its Undo, even after removing the object.
    pub fn commit_as<T: Target>(
        &mut self,
        held: Held<T>,
        act: T::Act,
        displayed: Option<String>,
    ) -> Result<Committed, Box<Refused<T>>> {
        let refuse = |held_back: Option<Held<T>>, reason: Reason| {
            Err(Box::new(Refused { held_back, reason }))
        };
        if self.file().as_ref() != Some(held.target.file()) {
            return refuse(None, Reason::Gone);
        }
        let (Ok(screen), Some(read)) = (self.read.as_ref(), self.bytes.clone()) else {
            return refuse(Some(held), Reason::Unreadable);
        };
        let held = held.check(screen)?;
        let shows = held.target.shows_after_undo(&act, &held.was);
        let mut next = screen.clone();
        let mut told = match held.target.apply(&mut next, act) {
            Ok(told) => told,
            Err(Why::NoChange) => return Ok(Committed::Unchanged),
            Err(why) => return refuse(Some(held), Reason::Rule(why)),
        };
        if let Some(displayed) = displayed {
            told.object = displayed;
        }
        if next == *screen {
            return Ok(Committed::Unchanged);
        }
        let bytes = file::write(&next);
        let file = held.target.file().clone();
        match write_checked(file.path(), read, Some(bytes.clone())) {
            Checked::Written => {
                let committed = told
                    .selection
                    .take()
                    .map_or(Committed::Written, Committed::TabsChanged);
                self.wrote(file, told, shows, &next, bytes);
                Ok(committed)
            }
            Checked::ChangedSince(_) => {
                self.answer = Some(Answer {
                    said: Said::ChangedOutside,
                });
                self.read_file();
                let Ok(screen) = self.screen() else {
                    return refuse(Some(held), Reason::Unreadable);
                };
                refuse(Some(held.check(screen)?), Reason::ChangedOutside)
            }
            Checked::Unread(cause) => {
                self.answer = Some(Answer {
                    said: Said::NotRead(cause),
                });
                refuse(Some(held), Reason::Unreadable)
            }
            Checked::NotSaved(error) => {
                self.answer = Some(Answer {
                    said: Said::NotSaved(error.clone()),
                });
                refuse(Some(held), Reason::NotSaved(error))
            }
        }
    }

    pub fn tab_settings<T: TabSettings, D>(
        &self,
        tab: TabKey,
        draft: impl FnOnce(&T) -> D,
    ) -> Option<SettingsDraft<T, D>> {
        self.pending(
            SettingsKey {
                tab,
                kind: std::marker::PhantomData,
            },
            |tab| Some(draft(T::read(tab.kind())?)),
        )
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
