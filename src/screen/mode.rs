//! The page's mode (`screen::Mode`): one enum for its states and one function for its moves.
//! In Play tiles act and nothing can move. In Arrange no tile acts, and the mode owns the hold of
//! a drag ([`Dragging`]), so a tile cannot act while it can move, no drag outlives Arrange mode,
//! and a drag writes only over its tile as it was held.
use super::{Cell, DmScreen, GridId, Held, OnTile, Place, TileKey};

/// The DM screen's mode.
#[derive(Default)]
pub enum Mode {
    /// Tiles act. Nothing can move, resize or remove a tile.
    #[default]
    Play,
    /// Tiles can move; none acts. A drag in progress is held here.
    Arrange(Option<Box<Dragging>>),
}

/// A tile being dragged: moved by its body, or given a new span by its corner handle. It holds
/// its tile as it was when the drag began.
pub struct Dragging {
    held: Held<TileKey>,
    /// Where the pointer would put it now.
    to: Place,
    resize: bool,
    /// The cell of the tile the pointer grabbed, from its top left cell (a move keeps it under
    /// the pointer).
    grab: (u16, u32),
}

impl Dragging {
    /// The tile dragged.
    pub fn key(&self) -> &TileKey {
        self.held.target()
    }

    /// Where it was when the drag began.
    pub fn from(&self) -> Place {
        self.held.was().place
    }

    /// Where the pointer would put it now.
    pub fn to(&self) -> Place {
        self.to
    }
}

/// A move of the mode.
pub enum Move {
    /// `Arrange` in the band; it does not start while the grid is `stacked`.
    Arrange { stacked: bool },
    /// `Done` or Enter.
    Done,
    /// Escape: a drag in progress drops; with none, Arrange ends.
    Escape,
    /// The grid became stacked (a room narrower than `STACK_BELOW`): Arrange ends.
    Stacked,
    /// The page shows no grid (no session is being played, the file cannot be read): Arrange
    /// ends.
    NotPlayed,
    /// The page shows grid `0`: a drag on another grid drops.
    Shown(GridId),
    /// The file was read again: a drag whose tile changed or went drops.
    Read,
    /// The pointer went down on a tile (`resize`: on its corner handle) at `cell`.
    Grab {
        held: Box<Held<TileKey>>,
        resize: bool,
        cell: Cell,
    },
    /// The pointer is over `cell`.
    Over { cell: Cell },
    /// The pointer came up: the drag ends.
    Release,
}

/// What a drag's release gives the one commit: its hold and its act.
pub struct Release {
    pub held: Held<TileKey>,
    pub act: OnTile,
}

impl Mode {
    /// Whether the mode is Arrange.
    pub fn arranging(&self) -> bool {
        matches!(self, Self::Arrange(_))
    }

    /// The drag in progress, if any.
    pub fn drag(&self) -> Option<&Dragging> {
        match self {
            Self::Arrange(drag) => drag.as_deref(),
            Self::Play => None,
        }
    }

    /// The one function for the mode's moves, over `screen` (the DM screen as read). A drag
    /// exists only in Arrange, and drops with no write when its ground goes (the grid shown
    /// changed, its tile changed or went, the room stacked, the session stopped, Escape). A
    /// release gives the hold and the act for the one commit (`DmScreen::commit`), or nothing
    /// when the tile is where it was. A move that does not apply leaves the mode as it is.
    pub fn go(&mut self, to: Move, screen: &DmScreen) -> Option<Release> {
        match (&mut *self, to) {
            (Self::Play, Move::Arrange { stacked: false }) => *self = Self::Arrange(None),
            (Self::Arrange(_), Move::Done | Move::Stacked | Move::NotPlayed)
            | (Self::Arrange(None), Move::Escape) => *self = Self::Play,
            (Self::Arrange(drag), Move::Escape) => *drag = None,
            (Self::Arrange(drag), Move::Shown(grid))
                if drag.as_ref().is_some_and(|drag| *drag.key().grid() != grid) =>
            {
                *drag = None;
            }
            (Self::Arrange(drag), Move::Read)
                if drag
                    .as_ref()
                    .is_some_and(|drag| !screen.still_as_held(&drag.held)) =>
            {
                *drag = None;
            }
            (Self::Arrange(drag), Move::Grab { held, resize, cell }) => {
                let from = held.was().place;
                let grab = (
                    cell.col.saturating_sub(from.col()),
                    cell.row.saturating_sub(from.row()),
                );
                *drag = Some(Box::new(Dragging {
                    held: *held,
                    to: from,
                    resize,
                    grab,
                }));
            }
            (Self::Arrange(Some(drag)), Move::Over { cell }) => {
                let from = drag.from();
                drag.to = if drag.resize {
                    // The span from the tile's corner to the pointer's cell, as far as it
                    // reaches (`Grid::reach`: it stops at another tile).
                    let grid = screen.screen().ok().and_then(|screen| {
                        screen
                            .grids()
                            .iter()
                            .find(|grid| grid.id == *drag.key().grid())
                    });
                    grid.and_then(|grid| {
                        grid.reach(
                            drag.key().tile(),
                            i64::from(cell.col) - i64::from(from.col()) + 1,
                            i64::from(cell.row) - i64::from(from.row()) + 1,
                        )
                    })
                    .unwrap_or(drag.to)
                } else {
                    let span = from.span();
                    Place::inside(
                        i64::from(cell.col) - i64::from(drag.grab.0),
                        i64::from(cell.row) - i64::from(drag.grab.1),
                        i64::from(span.cols),
                        i64::from(span.rows),
                        drag.held.was().kind.spec().least,
                    )
                };
            }
            (Self::Arrange(drag), Move::Release) => {
                let ended = drag.take()?;
                if ended.to == ended.from() {
                    return None;
                }
                let act = if ended.resize {
                    OnTile::Resize(ended.to.span())
                } else {
                    OnTile::Move {
                        col: ended.to.col(),
                        row: ended.to.row(),
                    }
                };
                return Some(Release {
                    held: ended.held,
                    act,
                });
            }
            _ => {}
        }
        None
    }
}
