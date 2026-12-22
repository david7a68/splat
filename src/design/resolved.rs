//! What a saved reference (a pin, a path, an encounter’s id) names now.

/// Only `One` shows or acts. `Many` (a sync conflict’s copy, a repeated name) is a state that the
/// page names, never a guess at the first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolved<T> {
    One(T),
    Many(Vec<T>),
    None,
}

impl<T> Resolved<T> {
    pub fn from_matches(matches: impl IntoIterator<Item = T>) -> Self {
        let mut all: Vec<T> = matches.into_iter().collect();
        match all.len() {
            0 => Self::None,
            1 => Self::One(all.remove(0)),
            _ => Self::Many(all),
        }
    }

    pub fn one(&self) -> Option<&T> {
        match self {
            Self::One(one) => Some(one),
            _ => None,
        }
    }
}
