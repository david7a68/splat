//! What a saved reference names now.
//!
//! A reference in a file (a pin, a quick action, a path, an encounter's id) can name one thing,
//! several (a sync conflict's copy, a repeated name) or none. Only `One` shows or acts. `Many` is
//! a state the tile names; it is never a guess at the first or the last match.

/// What a saved reference names now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolved<T> {
    /// Exactly one.
    One(T),
    /// Several: the tile names them and acts on none.
    Many(Vec<T>),
    /// Nothing.
    None,
}

impl<T> Resolved<T> {
    /// From everything the reference matches.
    pub fn from_matches(matches: impl IntoIterator<Item = T>) -> Self {
        let mut all: Vec<T> = matches.into_iter().collect();
        match all.len() {
            0 => Self::None,
            1 => Self::One(all.remove(0)),
            _ => Self::Many(all),
        }
    }

    /// The one thing, when the reference names exactly one.
    pub fn one(&self) -> Option<&T> {
        match self {
            Self::One(one) => Some(one),
            Self::Many(_) | Self::None => None,
        }
    }
}
