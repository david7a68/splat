//! A ticket keeps only the objects its action changed. Every commit still checks
//! the whole file. Splat's own later writes advance the expected bytes for all
//! outstanding tickets. An outside write ends them all.
use super::{Said, ScreenUndo};
use crate::design::Results;
use crate::screen::{Grid, GridId, Screen, ScreenFile, Tile, TileId, file, grid::Refused};
use std::collections::HashMap;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Owner {
    pub(super) file: ScreenFile,
    grid: GridId,
    tiles: Vec<TileId>,
}

crate::design::results::result_scope!(Owner, file: ScreenFile);

pub(super) enum Restore {
    Tiles(Vec<(TileId, Option<Tile>)>),
    Name(String),
    Removed(Grid),
    Added,
}

impl Restore {
    /// All layout acts change just one grid. Derive the affected ids once from
    /// the copy about to be written, including both sides of a split or swap.
    pub(super) fn between(before: &Screen, after: &Screen) -> (GridId, Self) {
        if after.grids().len() > before.grids().len() {
            let new = after.grids().last().expect("an added grid");
            return (new.id.clone(), Self::Added);
        }
        let (at, old) = before
            .grids()
            .iter()
            .enumerate()
            .find(|(at, grid)| after.grids().get(*at) != Some(*grid))
            .expect("a committed change");
        let id = old.id.clone();
        if before.grids().len() > after.grids().len() {
            return (id, Self::Removed(old.clone()));
        }
        let new = &after.grids()[at];
        if old.name != new.name {
            return (id, Self::Name(old.name.clone()));
        }
        let mut remaining: HashMap<_, _> =
            new.tiles().iter().map(|tile| (&tile.id, tile)).collect();
        let mut changed: Vec<_> = old
            .tiles()
            .iter()
            .filter(|tile| remaining.remove(&tile.id) != Some(*tile))
            .map(|tile| (tile.id.clone(), Some(tile.clone())))
            .collect();
        changed.extend(remaining.into_keys().map(|id| (id.clone(), None)));
        (id, Self::Tiles(changed))
    }

    pub(super) fn owner(&self, file: ScreenFile, grid: GridId) -> Owner {
        let tiles = match self {
            Self::Tiles(tiles) => tiles.iter().map(|(id, _)| id.clone()).collect(),
            _ => Vec::new(),
        };
        Owner { file, grid, tiles }
    }

    /// Name the place of the action while the affected tile or grid still exists.
    /// Two removed tiles can share a title, even on the same grid.
    pub(super) fn location(&self, id: &GridId, before: &Screen, after: &Screen) -> String {
        let screen = if matches!(self, Self::Removed(_)) {
            before
        } else {
            after
        };
        let (at, grid) = screen
            .grids()
            .iter()
            .enumerate()
            .find(|(_, g)| g.id == *id)
            .expect("the changed grid");
        let name = format!("{} · {}", at + 1, grid.name);
        if let Self::Tiles(tiles) = self
            && let Some((id, old)) = tiles.first()
            && let Some(tile) = grid.tile(id).or(old.as_ref())
        {
            return format!(
                "{name}, column {}, row {}",
                tile.place.col() + 1,
                tile.place.row() + 1
            );
        }
        name
    }
}

impl ScreenUndo {
    /// Changing the name keeps tile actions. Removing a grid ends them. An
    /// added grid with subsequent changes cannot be taken away by Undo add.
    fn overlaps(&self, other: &Self) -> bool {
        if self.owner.grid != other.owner.grid {
            return false;
        }
        match (&self.restore, &other.restore) {
            (Restore::Tiles(_), Restore::Tiles(_)) => self
                .owner
                .tiles
                .iter()
                .any(|id| other.owner.tiles.contains(id)),
            (Restore::Tiles(_), Restore::Name(_)) | (Restore::Name(_), Restore::Tiles(_)) => false,
            _ => true,
        }
    }
}

/// Keep the order of removed boxes as well as the visible ones until the
/// tickets end. Two removals can then be undone in either order.
#[derive(Default)]
struct Order {
    grids: HashMap<GridId, usize>,
    tiles: HashMap<GridId, HashMap<TileId, usize>>,
}

impl Order {
    fn remember(&mut self, screen: &Screen) {
        for grid in screen.grids() {
            let next = self.grids.len();
            self.grids.entry(grid.id.clone()).or_insert(next);
            let order = self.tiles.entry(grid.id.clone()).or_default();
            for tile in grid.tiles() {
                let next = order.len();
                order.entry(tile.id.clone()).or_insert(next);
            }
        }
    }
}

#[derive(Default)]
pub(in crate::screen) struct History {
    pub(super) results: Results<Owner, ScreenUndo>,
    pub(super) rows: crate::design::results::FooterIndex<
        ScreenFile,
        Vec<(crate::design::results::Position, bool)>,
    >,
    pub(super) expected: Vec<u8>,
    /// The original, possibly hand-formatted file (or no file). Reachable
    /// until a second action on an object replaces one of the tickets.
    original: Option<Option<Vec<u8>>>,
    order: Order,
}

impl History {
    pub(in crate::screen) fn read(&mut self, bytes: Option<&[u8]>) {
        if Some(self.expected.as_slice()) != bytes {
            *self = Self::default();
        }
    }

    pub(super) fn record(
        &mut self,
        undo: ScreenUndo,
        before: &Screen,
        bytes: Option<Vec<u8>>,
        after: &Screen,
    ) {
        if self.results.is_empty() {
            self.original = Some(bytes);
            self.order = Order::default();
            self.order.remember(before);
        }
        self.order.remember(after);
        self.results.end_unreachable(|old| {
            let keep = !old.overlaps(&undo);
            if !keep {
                self.original = None;
            }
            keep
        });
        self.results.record(undo);
    }

    pub(super) fn put_back(
        &self,
        undo: &ScreenUndo,
        mut screen: Screen,
    ) -> Result<Option<Vec<u8>>, Said> {
        // The original bytes can carry hand edits that the lenient reader displays
        // differently (for example a duplicate Lookup tab). Restore those bytes
        // directly when no independent action remains to preserve.
        if let Some(bytes) = &self.original
            && self.results.newest_first(&undo.owner.file).nth(1).is_none()
        {
            return Ok(bytes.clone());
        }
        let id = &undo.owner.grid;
        let grid = |grid: &&mut Grid| grid.id == *id;
        match &undo.restore {
            Restore::Added => {
                if screen.grids().len() == 1 {
                    return Err(Said::LastGrid);
                }
                screen.grids_mut().retain(|g| g.id != *id);
            }
            Restore::Removed(old) => {
                screen.grids_mut().push(old.clone());
                screen.grids_mut().sort_by_key(|g| self.order.grids[&g.id]);
            }
            Restore::Name(name) => {
                screen
                    .grids_mut()
                    .iter_mut()
                    .find(grid)
                    .expect("a retained grid")
                    .name
                    .clone_from(name);
            }
            Restore::Tiles(tiles) => {
                screen
                    .grids_mut()
                    .iter_mut()
                    .find(grid)
                    .expect("a retained grid")
                    .restore(tiles, &self.order.tiles[id])
                    .map_err(|why| match why {
                        Refused::SecondLookup => Said::OtherLookup,
                        _ => Said::Occupied,
                    })?;
            }
        }
        Ok(Some(file::write(&screen)))
    }
}
