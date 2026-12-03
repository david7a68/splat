//! The page's mode (`screen::Mode`): one enum for its states and one function for its moves.
//! In Play tiles act and nothing can move. In Arrange no tile acts, and the mode owns what
//! Arrange alone has: the hold of a drag ([`Dragging`]) and the one small form open (`F`: a
//! rename, a tile's settings). So a tile cannot act while it can move, no drag or form outlives
//! Arrange mode, and a drag writes only over its tile as it was held.
//!
//! The page reads its mode only through [`PageMode::at`], which first brings it up to date with
//! the page's [`Ground`] (the grid shown, a stacked room, no grid at all), so a handler never
//! acts on a mode that the page's last frame left behind.
use super::{Cell, DmScreen, GridId, Held, OnTile, Place, TileKey};

/// The DM screen's mode; `F` is the page's small form.
#[derive(Default)]
pub enum Mode<F> {
    /// Tiles act. Nothing can move, resize or remove a tile.
    #[default]
    Play,
    /// Tiles can move; none acts. A drag in progress and the form open are held here.
    Arrange(Arranging<F>),
}

/// What Arrange mode holds: a drag in progress, or one small form open (never both).
pub struct Arranging<F> {
    drag: Option<Box<Dragging>>,
    form: Option<F>,
}

impl<F> Arranging<F> {
    fn new() -> Self {
        Self {
            drag: None,
            form: None,
        }
    }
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

impl<F> Mode<F> {
    /// Whether the mode is Arrange.
    pub fn arranging(&self) -> bool {
        matches!(self, Self::Arrange(_))
    }

    /// The drag in progress, if any.
    pub fn drag(&self) -> Option<&Dragging> {
        match self {
            Self::Arrange(arranging) => arranging.drag.as_deref(),
            Self::Play => None,
        }
    }

    /// The form open, if any.
    pub fn form(&self) -> Option<&F> {
        match self {
            Self::Arrange(arranging) => arranging.form.as_ref(),
            Self::Play => None,
        }
    }

    /// The form open, to change its words.
    pub fn form_mut(&mut self) -> Option<&mut F> {
        match self {
            Self::Arrange(arranging) => arranging.form.as_mut(),
            Self::Play => None,
        }
    }

    /// Open `form` in Arrange mode, in place of the form open; a drag in progress drops. In Play
    /// nothing opens (false): a form exists only in Arrange.
    pub fn open(&mut self, form: F) -> bool {
        match self {
            Self::Arrange(arranging) => {
                arranging.drag = None;
                arranging.form = Some(form);
                true
            }
            Self::Play => false,
        }
    }

    /// Close the form open, with no write.
    pub fn close(&mut self) -> Option<F> {
        match self {
            Self::Arrange(arranging) => arranging.form.take(),
            Self::Play => None,
        }
    }

    /// The one function for the mode's moves, over `screen` (the DM screen as read). A drag
    /// exists only in Arrange, and drops with no write when its ground goes (the grid shown
    /// changed, its tile changed or went, the room stacked, the session stopped, Escape). The
    /// end of Arrange drops the form open with its words, and writes nothing. A release gives
    /// the hold and the act for the one commit (`DmScreen::commit`), or nothing when the tile
    /// is where it was. A move that does not apply leaves the mode as it is.
    pub fn go(&mut self, to: Move, screen: &DmScreen) -> Option<Release> {
        match (&mut *self, to) {
            (Self::Play, Move::Arrange { stacked: false }) => {
                *self = Self::Arrange(Arranging::new());
            }
            // Escape drops a drag in progress; with none, it ends Arrange.
            (Self::Arrange(arranging), Move::Escape) if arranging.drag.is_some() => {
                arranging.drag = None;
            }
            (Self::Arrange(_), Move::Done | Move::Stacked | Move::NotPlayed | Move::Escape) => {
                *self = Self::Play;
            }
            (Self::Arrange(arranging), Move::Shown(grid))
                if arranging
                    .drag
                    .as_ref()
                    .is_some_and(|drag| *drag.key().grid() != grid) =>
            {
                arranging.drag = None;
            }
            (Self::Arrange(arranging), Move::Read)
                if arranging
                    .drag
                    .as_ref()
                    .is_some_and(|drag| !screen.still_as_held(&drag.held)) =>
            {
                arranging.drag = None;
            }
            // A form open takes the pointer: no drag starts under it.
            (Self::Arrange(arranging), Move::Grab { held, resize, cell })
                if arranging.form.is_none() =>
            {
                let from = held.was().place;
                let grab = (
                    cell.col.saturating_sub(from.col()),
                    cell.row.saturating_sub(from.row()),
                );
                arranging.drag = Some(Box::new(Dragging {
                    held: *held,
                    to: from,
                    resize,
                    grab,
                }));
            }
            (Self::Arrange(arranging), Move::Over { cell }) => {
                if let Some(drag) = arranging.drag.as_deref_mut() {
                    drag.to = over(drag, cell, screen);
                }
            }
            (Self::Arrange(arranging), Move::Release) => {
                let ended = arranging.drag.take()?;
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

/// Where the pointer over `cell` would put the drag: a move keeps the grabbed cell under the
/// pointer; a resize spans from the tile's corner to the pointer's cell, as far as it reaches
/// (`Grid::reach`: it stops at another tile).
fn over(drag: &Dragging, cell: Cell, screen: &DmScreen) -> Place {
    let from = drag.from();
    if drag.resize {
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
    }
}

/// What the page stands on at an event: the grid it shows and whether that grid is stacked.
/// The page has none (`Option::None`) while it shows no grid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ground {
    pub grid: GridId,
    pub stacked: bool,
}

/// The mode as a frame draws it ([`PageMode::last`]): whether it arranges, the drag's tile and
/// places, the form open. Only reads: every move ([`Mode::go`]) and every change of a form
/// ([`Mode::open`], [`Mode::close`], [`Mode::form_mut`]) takes `&mut Mode`, which only
/// [`PageMode::at`] gives.
pub struct Drawn<'m, F>(&'m Mode<F>);

impl<'m, F> Drawn<'m, F> {
    /// Whether the mode is Arrange.
    pub fn arranging(&self) -> bool {
        self.0.arranging()
    }

    /// The drag in progress, to draw: its tile and places (its hold stays the mode's).
    pub fn drag(&self) -> Option<&'m Dragging> {
        self.0.drag()
    }

    /// The form open, to draw.
    pub fn form(&self) -> Option<&'m F> {
        self.0.form()
    }
}

/// The page's mode, kept with the window. A handler reads it only through [`Self::at`], which
/// brings it up to date with the page's ground first; so a release, a key or a `Save` that
/// comes before the next frame acts on the mode as the page is now, never as the last frame
/// left it.
pub struct PageMode<F> {
    mode: Mode<F>,
}

impl<F> Default for PageMode<F> {
    fn default() -> Self {
        Self {
            mode: Mode::default(),
        }
    }
}

impl<F> PageMode<F> {
    /// The mode on `ground` (`None`: the page shows no grid): the ground's moves go first
    /// (`Move::NotPlayed`, `Move::Stacked`, `Move::Shown`), so Arrange ends with its drag and
    /// its form when the grid went or stacked, and a drag on another grid drops.
    pub fn at(&mut self, ground: Option<&Ground>, screen: &DmScreen) -> &mut Mode<F> {
        let to = match ground {
            None => Move::NotPlayed,
            Some(ground) if ground.stacked => Move::Stacked,
            Some(ground) => Move::Shown(ground.grid.clone()),
        };
        // The ground's moves never release a drag.
        let _ = self.mode.go(to, screen);
        &mut self.mode
    }

    /// What the frame draws, as the last [`Self::at`] left the mode (the render calls `at`
    /// first). It is [`Drawn`]: it reads, and has no move, no form to change and no way to the
    /// mode, so a handler cannot act on the mode of the last frame; it gets the mode only
    /// through `at`.
    pub fn last(&self) -> Drawn<'_, F> {
        Drawn(&self.mode)
    }

    /// The grid shown became `grid` (`Kept::show`, the one way it changes): a drag on another
    /// grid drops at once.
    pub(super) fn shows(&mut self, grid: &GridId, screen: &DmScreen) {
        let _ = self.mode.go(Move::Shown(grid.clone()), screen);
    }
}
