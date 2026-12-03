//! The page's mode (`screen::Mode`): one enum for its states and one function for its moves.
//! In Play tiles act and nothing can move; in Arrange no tile acts, and the arrange state owns
//! what a drag holds, so a tile cannot act while it can move.

/// The DM screen's mode.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Tiles act. Nothing can move, resize or remove a tile.
    #[default]
    Play,
    /// Tiles can move; none acts.
    Arrange,
}

/// A move between the modes.
#[cfg_attr(not(test), expect(dead_code, reason = "Arrange mode is step 1b"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    /// `Arrange` in the band.
    Arrange,
    /// `Done`, Enter or Escape.
    Done,
    /// The grid became stacked (a room narrower than `STACK_BELOW`): Arrange ends.
    Stacked,
}

impl Mode {
    /// Whether tiles act: their content takes presses and keys.
    pub fn tiles_act(&self) -> bool {
        matches!(self, Self::Play)
    }

    /// The one function for the mode's moves. Arrange cannot start while the grid is stacked
    /// (`Make the window wider to arrange tiles.`); a move that does not apply leaves the mode as
    /// it is.
    #[cfg_attr(not(test), expect(dead_code, reason = "Arrange mode is step 1b"))]
    pub fn go(self, to: Move, stacked: bool) -> Self {
        match (self, to) {
            (Self::Play, Move::Arrange) if !stacked => Self::Arrange,
            (Self::Arrange, Move::Done | Move::Stacked) => Self::Play,
            (mode, _) => mode,
        }
    }
}
