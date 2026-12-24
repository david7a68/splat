//! How large Splat draws its text on this computer. The whole window grows with the text, as in a
//! browser, so a line and its row keep their shape.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Hash)]
pub enum TextSize {
    #[default]
    Usual,
    Large,
    Larger,
    Largest,
}

impl TextSize {
    pub const ALL: [(Self, &'static str); 4] = [
        (Self::Usual, "100%"),
        (Self::Large, "115%"),
        (Self::Larger, "130%"),
        (Self::Largest, "150%"),
    ];

    pub fn factor(self) -> f32 {
        match self {
            Self::Usual => 1.0,
            Self::Large => 1.15,
            Self::Larger => 1.3,
            Self::Largest => 1.5,
        }
    }

    /// The next size on that side, or the same one at the end.
    pub fn step(self, larger: bool) -> Self {
        let at = self as usize;
        let to = if larger { at + 1 } else { at.saturating_sub(1) };
        Self::ALL.get(to).map_or(self, |(size, _)| *size)
    }
}
