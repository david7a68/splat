//! Keyboard commands for a list, shared by list rows, search fields and page bindings.
use super::{Chord::Plain, KeyRow};
use gpui::Keystroke;

#[derive(Clone, Copy, Debug, PartialEq, Eq, gpui::Action)]
#[action(namespace = list, no_json)]
pub enum ListCommand {
    Up,
    Down,
    PageUp,
    PageDown,
    First,
    Last,
    Open,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListEffect {
    Select(usize),
    Open(usize),
}

#[derive(Clone, Copy)]
pub enum ListCursor {
    Inactive,
    Active(usize),
    /// The first step enters the list at the selected row.
    EnterAt(usize),
}

impl From<Option<usize>> for ListCursor {
    fn from(row: Option<usize>) -> Self {
        row.map_or(Self::Inactive, Self::Active)
    }
}

impl ListCommand {
    /// The list's keys, used by keyboard dispatch, GPUI bindings and the Keys panel.
    pub const ROWS: &[KeyRow<Self>] = &[
        KeyRow::new(Self::Up, &[Plain("up")], "The entry above"),
        KeyRow::new(Self::Down, &[Plain("down")], "The entry below"),
        KeyRow::new(Self::PageUp, &[Plain("pageup")], "A page of entries up"),
        KeyRow::new(
            Self::PageDown,
            &[Plain("pagedown")],
            "A page of entries down",
        ),
        KeyRow::new(Self::First, &[Plain("home")], "The first entry"),
        KeyRow::new(Self::Last, &[Plain("end")], "The last entry"),
        KeyRow::new(
            Self::Open,
            &[Plain("enter"), Plain("space")],
            "Open the entry",
        ),
    ];

    pub fn from_key(key: &Keystroke, in_field: bool) -> Option<Self> {
        if in_field && matches!(key.key.as_str(), "home" | "end" | "space") {
            return None;
        }
        super::key_table::find(Self::ROWS, &key.key, key.modifiers, false)
    }

    pub fn is_step(self) -> bool {
        matches!(self, Self::Up | Self::Down | Self::PageUp | Self::PageDown)
    }

    pub fn is_arrow(self) -> bool {
        matches!(self, Self::Up | Self::Down)
    }

    /// With no active row, Down starts at the first row and Up starts at the last.
    /// `EnterAt` lets a page start at its current selection for either key.
    pub fn effect(self, cursor: ListCursor, count: usize, page: usize) -> Option<ListEffect> {
        let last = count.checked_sub(1)?;
        let active = match cursor {
            ListCursor::EnterAt(row) if self.is_step() => {
                return Some(ListEffect::Select(row.min(last)));
            }
            ListCursor::Active(row) if row < count => Some(row),
            _ => None,
        };
        if self == Self::Open {
            return active.map(ListEffect::Open);
        }
        let page = page.max(1);
        let row = match self {
            Self::Up => active.map_or(last, |row| row.saturating_sub(1)),
            Self::Down => active.map_or(0, |row| (row + 1).min(last)),
            Self::PageUp => active.map_or(last, |row| row.saturating_sub(page)),
            Self::PageDown => active.map_or(0, |row| row.saturating_add(page).min(last)),
            Self::First => 0,
            Self::Last => last,
            Self::Open => unreachable!(),
        };
        Some(ListEffect::Select(row))
    }
}
