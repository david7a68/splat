//! The page's mode (`screen::Mode`): one enum for its states and one function for its moves.
//! In Play tiles act and nothing can move. In Arrange no tile acts, and the mode owns the hold
//! of a drag ([`Dragging`]) or the form open. A Section form can also take the keyboard in Play.
//! A drag writes only over its tile as it was held.
//!
//! The page reads its mode only through [`PageMode::at`], which first brings it up to date with
//! the page's [`Ground`] (the grid shown, a file that cannot be read, no grid at
//! all), so a handler never acts on a mode that the page's last frame left behind. While the
//! file cannot be read, the mode keeps the open form and its words until its grid reads again.
//!
//! A drag holds the grid's measures that made its cells ([`Gauge`]); every move of the pointer
//! brings the measures at its event, and a drag whose measures changed (the side panel opened, the
//! window was resized) drops with no write, so no cell of an older layout reaches a commit.
use super::{Cell, DmScreen, GridId, Held, OnTile, Place, TileKey};

/// The grid's measures at an event, from the function that lays the grid out: the width of a
/// column, the height of a row and the gap between them, in pixels. A drag's cells are cells of
/// these measures.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gauge {
    /// A panel can cover the release point even when the columns are at minimum width.
    pub viewport: f32,
    pub column: f32,
    pub row_height: f32,
    pub gap: f32,
}

/// What the mode needs of the page's small form: the grid it belongs to, and the end of what it
/// says about a file that could not be read.
pub trait ScreenForm {
    /// Some settings can open in Play.
    fn opens_in_play(&self) -> bool {
        false
    }

    /// The grid the form acts on, while it holds one.
    fn grid(&self) -> Option<&GridId>;
    /// The file reads again: what the form said about the fault ends with it.
    fn read_again(&mut self);
}

/// The model's form, which acts on no grid.
impl ScreenForm for () {
    fn grid(&self) -> Option<&GridId> {
        None
    }

    fn read_again(&mut self) {}
}

/// The DM screen's mode; `F` is the page's small form.
#[derive(Default)]
pub enum Mode<F> {
    /// Tiles act. Nothing can move, resize or remove a tile.
    #[default]
    Play,
    /// A form opened from Play takes input until it closes.
    Editing(F),
    /// An open Play form waiting for its grid to read again.
    WaitingToEdit(F),
    /// Tiles can move; none acts. A drag in progress and the form open are held here.
    Arrange(Arranging<F>),
    /// Arrange, while `DM screen.json` cannot be read: no grid shows, so nothing moves, and the
    /// form that was open is kept here with its words, where no draw, field or save reaches it.
    /// When the file reads again, Arrange comes back with it ([`Move::Shown`]).
    Waiting { form: Option<F> },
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
    revision: crate::design::memo::Revision,
    /// Where the pointer would put it now.
    to: Place,
    grip: Grip,
    /// The measures that made its cells.
    gauge: Gauge,
}

#[derive(Clone, Copy)]
enum Grip {
    /// A move keeps the grabbed cell under the pointer.
    Body { col: u16, row: u32 },
    /// Keep the pointer's last cell even if a neighbouring tile stops the resize short.
    Corner(Option<Cell>),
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

    /// Swap only the unambiguous destination shown during a move. A changed grid
    /// can invalidate the other tile even when the source stayed the same.
    pub fn swap_with(&self, grid: &super::Grid, screen: &DmScreen) -> Option<super::TileId> {
        if self.revision != screen.revision()
            || !matches!(self.grip, Grip::Body { .. })
            || grid.id != *self.key().grid()
        {
            return None;
        }
        let mut others = grid
            .tiles()
            .iter()
            .filter(|t| t.id != *self.key().tile() && t.place.overlaps(self.to));
        let other = others.next()?;
        (others.next().is_none() && self.held.was().fits(other.place) && other.fits(self.from()))
            .then(|| other.id.clone())
    }

    fn over(&mut self, cell: Cell, screen: &DmScreen) {
        match self.grip {
            Grip::Body { col, row } => {
                let span = self.from().span();
                self.to = Place::inside(
                    i64::from(cell.col) - i64::from(col),
                    i64::from(cell.row) - i64::from(row),
                    i64::from(span.cols),
                    i64::from(span.rows),
                    self.held.was().tabs().least(),
                );
            }
            Grip::Corner(_) => {
                self.grip = Grip::Corner(Some(cell));
                self.resize(screen);
            }
        }
    }

    /// Another tile may enter or leave the requested span while the pointer stays still.
    fn resize(&mut self, screen: &DmScreen) {
        let Grip::Corner(Some(cell)) = self.grip else {
            return;
        };
        let from = self.from();
        self.to = screen
            .screen()
            .ok()
            .and_then(|screen| {
                screen
                    .grids()
                    .iter()
                    .find(|grid| grid.id == *self.key().grid())
            })
            .and_then(|grid| {
                grid.reach(
                    self.key().tile(),
                    i64::from(cell.col) - i64::from(from.col()) + 1,
                    i64::from(cell.row) - i64::from(from.row()) + 1,
                )
            })
            .unwrap_or(from);
    }
}

/// A move of the mode.
pub enum Move {
    /// `Arrange` in the band.
    Arrange,
    /// `Done` or Enter.
    Done,
    /// Escape: a drag in progress drops; with none, Arrange ends.
    Escape,
    /// The tiles left Play with the page, grid or campaign.
    LeftPlay,
    /// The page shows no grid, as no session is being played: Arrange ends.
    NotPlayed,
    /// `DM screen.json` cannot be read: Arrange waits with its form ([`Mode::Waiting`]); a drag
    /// drops.
    Unreadable,
    /// The page shows grid `0`: a drag on another grid drops; a form that waited comes back
    /// only on its own grid.
    Shown(GridId),
    /// A new read drops a drag whose tile changed or went, and updates a resize outline.
    Read,
    /// The pointer went down on a tile (`resize`: on its corner handle) at `cell`, a cell of
    /// `gauge`.
    Grab {
        held: Box<Held<TileKey>>,
        resize: bool,
        cell: Cell,
        gauge: Gauge,
    },
    /// The pointer is over `cell`, a cell of `gauge`: a drag of other measures drops.
    Over { cell: Cell, gauge: Gauge },
    /// The pointer came up, with the measures at that event: the drag ends, and gives its act
    /// only when its measures are these.
    Release { gauge: Gauge },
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

    /// Whether the mode needs the grid shown whether or not a session is played: Arrange, or
    /// Arrange waiting for its file. Arrange can show the grid without a session.
    pub fn holds_grid(&self) -> bool {
        matches!(self, Self::Arrange(_) | Self::Waiting { .. })
    }

    /// The drag in progress, if any.
    pub fn drag(&self) -> Option<&Dragging> {
        match self {
            Self::Arrange(arranging) => arranging.drag.as_deref(),
            Self::Play | Self::Editing(_) | Self::WaitingToEdit(_) | Self::Waiting { .. } => None,
        }
    }

    /// The form open, if any.
    pub fn form(&self) -> Option<&F> {
        match self {
            Self::Arrange(arranging) => arranging.form.as_ref(),
            Self::Editing(form) => Some(form),
            _ => None,
        }
    }

    /// The form open, to change its words.
    pub fn form_mut(&mut self) -> Option<&mut F> {
        match self {
            Self::Arrange(arranging) => arranging.form.as_mut(),
            Self::Editing(form) => Some(form),
            _ => None,
        }
    }

    /// Open a form in Arrange or, when it allows it, in Play. A drag in progress drops.
    pub fn open(&mut self, form: F) -> bool
    where
        F: ScreenForm,
    {
        match self {
            Self::Arrange(arranging) => {
                arranging.drag = None;
                arranging.form = Some(form);
                true
            }
            Self::Play if form.opens_in_play() => {
                *self = Self::Editing(form);
                true
            }
            _ => false,
        }
    }

    /// Close the form open, with no write. A form that waits stays.
    pub fn close(&mut self) -> Option<F> {
        match self {
            Self::Arrange(arranging) => arranging.form.take(),
            Self::Editing(_) => match std::mem::take(self) {
                Self::Editing(form) => Some(form),
                _ => unreachable!("the open form was in Play"),
            },
            _ => None,
        }
    }

    /// Whether Arrange waits for the file to read again, with the form that was open (`None`
    /// when none was).
    #[cfg(test)]
    pub fn waiting(&self) -> Option<Option<&F>> {
        match self {
            Self::Waiting { form } => Some(form.as_ref()),
            Self::WaitingToEdit(form) => Some(Some(form)),
            _ => None,
        }
    }
}

impl<F: ScreenForm> Mode<F> {
    /// The one function for the mode's moves, over `screen` (the DM screen as read). A drag
    /// exists only in Arrange, and drops with no write when its ground goes (the grid shown
    /// changed, its tile changed or went, the file cannot be read, the session
    /// stopped, Escape). The end of Arrange drops the form open with its words, and writes
    /// nothing. A file that cannot be read does not end Arrange: it waits with its form, and
    /// comes back with it on the next grid shown; a stopped session then ends
    /// it. A release gives the hold and the act for the one commit (`DmScreen::commit`), or
    /// nothing when the tile is where it was. A move that does not apply leaves the mode as it
    /// is.
    pub fn go(&mut self, to: Move, screen: &DmScreen) -> Option<Release> {
        match (&mut *self, to) {
            (Self::Play, Move::Arrange) => {
                *self = Self::Arrange(Arranging::new());
            }
            (Self::Editing(_) | Self::WaitingToEdit(_), Move::LeftPlay | Move::NotPlayed) => {
                *self = Self::Play;
            }
            (Self::Editing(_), Move::Escape) => {
                self.close();
            }
            (Self::Editing(form), Move::Shown(grid))
                if form.grid().is_some_and(|own| *own != grid) =>
            {
                *self = Self::Play;
            }
            (Self::Editing(_), Move::Unreadable) => {
                if let Some(form) = self.close() {
                    *self = Self::WaitingToEdit(form);
                }
            }
            (Self::WaitingToEdit(_), Move::Shown(grid)) => {
                if let Self::WaitingToEdit(mut form) = std::mem::take(self)
                    && form.grid().is_none_or(|own| *own == grid)
                {
                    form.read_again();
                    *self = Self::Editing(form);
                }
            }
            // Escape drops a drag in progress; with none, it ends Arrange.
            (Self::Arrange(arranging), Move::Escape) if arranging.drag.is_some() => {
                arranging.drag = None;
            }
            (Self::Arrange(_), Move::Done | Move::NotPlayed | Move::Escape) => {
                *self = Self::Play;
            }
            // The file cannot be read: the drag drops, the form waits.
            (Self::Arrange(arranging), Move::Unreadable) => {
                let form = arranging.form.take();
                *self = Self::Waiting { form };
            }
            // It reads again: Arrange comes back on the grid shown, with its form when the form
            // belongs to that grid (a sync can take the form's grid away), and what the form
            // said about the fault ends with it.
            (Self::Waiting { form }, Move::Shown(grid)) => {
                let form = form
                    .take()
                    .filter(|form| form.grid().is_none_or(|own| *own == grid))
                    .map(|mut form| {
                        form.read_again();
                        form
                    });
                *self = Self::Arrange(Arranging { drag: None, form });
            }
            (Self::Waiting { .. }, Move::NotPlayed) => {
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
            (Self::Arrange(arranging), Move::Read) => {
                let drag = arranging.drag.as_deref_mut()?;
                if screen.still_as_held(&drag.held) {
                    drag.resize(screen);
                } else {
                    arranging.drag = None;
                }
            }
            // A form open takes the pointer: no drag starts under it.
            (
                Self::Arrange(arranging),
                Move::Grab {
                    held,
                    resize,
                    cell,
                    gauge,
                },
            ) if arranging.form.is_none() => {
                let from = held.was().place;
                let grip = if resize {
                    Grip::Corner(None)
                } else {
                    Grip::Body {
                        col: cell.col.saturating_sub(from.col()),
                        row: cell.row.saturating_sub(from.row()),
                    }
                };
                arranging.drag = Some(Box::new(Dragging {
                    held: *held,
                    revision: screen.revision(),
                    to: from,
                    grip,
                    gauge,
                }));
            }
            // The measures changed since the drag began: its cells are of another layout, and it
            // drops with no write.
            (Self::Arrange(arranging), Move::Over { gauge, .. } | Move::Release { gauge })
                if arranging
                    .drag
                    .as_ref()
                    .is_some_and(|drag| drag.gauge != gauge) =>
            {
                arranging.drag = None;
            }
            (Self::Arrange(arranging), Move::Over { cell, .. }) => {
                if let Some(drag) = arranging.drag.as_deref_mut() {
                    drag.over(cell, screen);
                }
            }
            (Self::Arrange(arranging), Move::Release { .. }) => {
                let mut ended = arranging.drag.take()?;
                // A release may precede the next frame's Read.
                ended.resize(screen);
                if ended.to == ended.from() {
                    return None;
                }
                let act = match ended.grip {
                    Grip::Corner(_) => OnTile::Resize(ended.to.span()),
                    Grip::Body { .. } => OnTile::Move {
                        col: ended.to.col(),
                        row: ended.to.row(),
                    },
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

/// What the page stands on at an event: a grid, a file that cannot be read, or no grid at all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ground {
    /// No grid: no campaign is open, or no session is being played.
    NoGrid,
    /// `DM screen.json` cannot be read: the page shows its fault.
    Unreadable,
    /// The grid shown.
    Grid(GridId),
}

impl Ground {
    /// The grid shown, if any.
    pub fn grid(&self) -> Option<&GridId> {
        match self {
            Self::Grid(grid) => Some(grid),
            Self::NoGrid | Self::Unreadable => None,
        }
    }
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

    /// Whether the mode needs the grid shown with no session played ([`Mode::holds_grid`]).
    pub fn holds_grid(&self) -> bool {
        self.0.holds_grid()
    }

    /// The drag in progress, to draw: its tile and places (its hold stays the mode's).
    pub fn drag(&self) -> Option<&'m Dragging> {
        self.0.drag()
    }

    /// The form open, to draw.
    pub fn form(&self) -> Option<&'m F> {
        self.0.form()
    }

    /// Whether Arrange waits for its file to read again, with the form that was open.
    #[cfg(test)]
    pub fn waiting(&self) -> Option<Option<&'m F>> {
        self.0.waiting()
    }
}

/// The page's mode, kept with the window. A handler reads it only through [`Self::at`], which
/// brings it up to date with the page's ground first; so a release, a key or a `Save` that
/// comes before the next frame acts on the mode as the page is now, never as the last frame
/// left it.
pub struct PageMode<F> {
    mode: Mode<F>,
    /// Arrange came back with the form that waited, and the page has not given it the keyboard
    /// yet ([`Self::take_form_back`]).
    form_back: bool,
}

impl<F> Default for PageMode<F> {
    fn default() -> Self {
        Self {
            mode: Mode::default(),
            form_back: false,
        }
    }
}

impl<F: ScreenForm> PageMode<F> {
    /// The mode on `ground`: the ground's moves go first (`Move::NotPlayed`, `Move::Unreadable`,
    /// `Move::Shown`), so Arrange ends with its drag and its form when the
    /// session stopped, waits with its form while the file cannot be read,
    /// and a drag on another grid drops.
    pub fn at(&mut self, ground: &Ground, screen: &DmScreen) -> &mut Mode<F> {
        let waited = matches!(
            self.mode,
            Mode::Waiting { form: Some(_) } | Mode::WaitingToEdit(_)
        );
        let to = match ground {
            Ground::NoGrid => Move::NotPlayed,
            Ground::Unreadable => Move::Unreadable,
            Ground::Grid(grid) => Move::Shown(grid.clone()),
        };
        // The ground's moves never release a drag.
        let _ = self.mode.go(to, screen);
        if waited && self.mode.form().is_some() {
            self.form_back = true;
        }
        &mut self.mode
    }

    /// Whether the form open came back from waiting since the last call: the page gives it the
    /// keyboard again, as when it opened (its field lost the focus while it was not drawn).
    pub fn take_form_back(&mut self) -> bool {
        std::mem::take(&mut self.form_back)
    }

    /// What the frame draws, as the last [`Self::at`] left the mode (the render calls `at`
    /// first). It is [`Drawn`]: it reads, and has no move, no form to change and no way to the
    /// mode, so a handler cannot act on the mode of the last frame; it gets the mode only
    /// through `at`.
    pub fn last(&self) -> Drawn<'_, F> {
        Drawn(&self.mode)
    }

    pub(crate) fn left_play(&mut self, screen: &DmScreen) {
        self.mode.go(Move::LeftPlay, screen);
    }

    /// The grid shown became `grid` (`Kept::show`, the one way it changes): a drag on another
    /// grid drops at once.
    pub(super) fn shows(&mut self, grid: &GridId, screen: &DmScreen) {
        let _ = self.mode.go(Move::Shown(grid.clone()), screen);
    }
}
