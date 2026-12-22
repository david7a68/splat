//! How far the content moves for each unit of touchpad scrolling. On Linux the system adds no speed
//! itself: Firefox scrolls about 4 pixels for each unit and Chromium about 12. A mouse wheel keeps
//! its speed.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Hash)]
pub enum TouchpadSpeed {
    One,
    Two,
    #[default]
    Four,
    Eight,
    Twelve,
}

impl TouchpadSpeed {
    pub const ALL: [(Self, &'static str); 5] = [
        (Self::One, "1×"),
        (Self::Two, "2×"),
        (Self::Four, "4×"),
        (Self::Eight, "8×"),
        (Self::Twelve, "12×"),
    ];

    pub fn factor(self) -> f32 {
        match self {
            Self::One => 1.0,
            Self::Two => 2.0,
            Self::Four => 4.0,
            Self::Eight => 8.0,
            Self::Twelve => 12.0,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;

    /// The saved speed returns before the first frame, with the rest of the saved state
    /// (`Splat::restore`, which the GPUI root calls as it is built), so the first scroll moves
    /// at it. `gui::tests` proves that a scroll moves at the app's speed.
    #[test]
    fn the_saved_speed_applies_from_the_first_scroll() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ui-state.json");
        std::fs::write(&path, r#"{"touchpad_speed":"Twelve"}"#).unwrap();
        let mut app = crate::Splat {
            ui_store: crate::ui_state::Store::at(path),
            ..Default::default()
        };
        assert_eq!(app.touchpad_speed, TouchpadSpeed::Four);
        app.restore();
        assert_eq!(app.touchpad_speed, TouchpadSpeed::Twelve);
    }

    #[test]
    fn the_default_is_four() {
        assert_eq!(TouchpadSpeed::default(), TouchpadSpeed::Four);
        assert_eq!(TouchpadSpeed::Four.factor(), 4.0);
        let saved = serde_json::to_string(&TouchpadSpeed::Twelve).unwrap();
        assert_eq!(
            serde_json::from_str::<TouchpadSpeed>(&saved).unwrap(),
            TouchpadSpeed::Twelve
        );
    }
}
