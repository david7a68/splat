//! The page's mode (`screen::Mode`): one enum for its states and one function for its moves.
//! In Play tiles act and nothing can move. In Arrange no tile acts, and the arrange state owns
//! what a drag holds ([`Drag`]), so a tile cannot act while it can move, and no drag outlives
//! Arrange mode.
use super::{COLUMNS, Change, Grid, Place, Span, TileId};

/// The DM screen's mode.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Tiles act. Nothing can move, resize or remove a tile.
    #[default]
    Play,
    /// Tiles can move; none acts. A drag in progress is held here.
    Arrange(Option<Drag>),
}

/// A tile being dragged: moved by its body, or given a new span by its corner handle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drag {
    pub tile: TileId,
    /// Where it was when the drag began.
    pub from: Place,
    /// Where the pointer would put it now.
    pub to: Place,
    pub resize: bool,
    /// The cell of the tile the pointer grabbed, from its top left cell (a move keeps it under
    /// the pointer).
    grab: (u16, u32),
}

/// A move of the mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Move {
    /// `Arrange` in the band.
    Arrange,
    /// `Done`, Enter or Escape.
    Done,
    /// The grid became stacked (a room narrower than `STACK_BELOW`): Arrange ends.
    Stacked,
    /// The pointer went down on a tile (`resize`: on its corner handle) at `cell` (a column and
    /// a row of the grid).
    Grab {
        tile: TileId,
        from: Place,
        resize: bool,
        cell: (u16, u32),
    },
    /// The pointer is over `cell` of the grid.
    Over { cell: (u16, u32) },
    /// The pointer came up: the drag ends.
    Release,
}

impl Mode {
    /// Whether tiles act: their content takes presses and keys.
    pub fn tiles_act(&self) -> bool {
        matches!(self, Self::Play)
    }

    /// Whether the mode is Arrange.
    pub fn arranging(&self) -> bool {
        matches!(self, Self::Arrange(_))
    }

    /// The drag in progress, if any.
    pub fn drag(&self) -> Option<&Drag> {
        match self {
            Self::Arrange(drag) => drag.as_ref(),
            Self::Play => None,
        }
    }

    /// The one function for the mode's moves, over `grid` (the grid shown). Arrange cannot
    /// start while the grid is `stacked` (`Make the window wider to arrange tiles.`); a drag
    /// exists only in Arrange; a release gives the change its drag made, for the one write
    /// (`Arrange::Tiles`), or nothing when the tile is where it was. A move that does not apply
    /// leaves the mode as it is.
    pub fn go(&mut self, to: Move, stacked: bool, grid: &Grid) -> Option<Change> {
        match (&mut *self, to) {
            (Self::Play, Move::Arrange) if !stacked => *self = Self::Arrange(None),
            (Self::Arrange(_), Move::Done | Move::Stacked) => *self = Self::Play,
            (
                Self::Arrange(drag),
                Move::Grab {
                    tile,
                    from,
                    resize,
                    cell,
                },
            ) => {
                let grab = (
                    cell.0.saturating_sub(from.col()),
                    cell.1.saturating_sub(from.row()),
                );
                *drag = Some(Drag {
                    tile,
                    from,
                    to: from,
                    resize,
                    grab,
                });
            }
            (Self::Arrange(Some(drag)), Move::Over { cell }) => {
                let least = grid
                    .tile(&drag.tile)
                    .map_or(Span { cols: 1, rows: 1 }, |tile| tile.kind.spec().least);
                drag.to = if drag.resize {
                    // The span from the tile's corner to the pointer's cell, at least the
                    // kind's least, and never past column 12.
                    let cols = (i64::from(cell.0) - i64::from(drag.from.col()) + 1)
                        .min(i64::from(COLUMNS - drag.from.col()));
                    let rows = i64::from(cell.1) - i64::from(drag.from.row()) + 1;
                    Place::inside(
                        i64::from(drag.from.col()),
                        i64::from(drag.from.row()),
                        cols,
                        rows,
                        least,
                    )
                } else {
                    let span = drag.from.span();
                    Place::inside(
                        i64::from(cell.0) - i64::from(drag.grab.0),
                        i64::from(cell.1) - i64::from(drag.grab.1),
                        i64::from(span.cols),
                        i64::from(span.rows),
                        least,
                    )
                };
            }
            (Self::Arrange(drag), Move::Release) => {
                let ended = drag.take()?;
                return (ended.to != ended.from).then_some(Change::Place {
                    tile: ended.tile,
                    to: ended.to,
                });
            }
            _ => {}
        }
        None
    }
}
