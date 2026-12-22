use super::Chord::Plain;
use gpui::Keystroke;

super::key_table::actions!(
    #[derive(gpui::Action)]
    #[action(namespace = list, no_json)]
    pub ListCommand, LIST_KEYS {
        Up [Plain("up")] => "The entry above",
        Down [Plain("down")] => "The entry below",
        PageUp [Plain("pageup")] => "A page of entries up",
        PageDown [Plain("pagedown")] => "A page of entries down",
        First [Plain("home")] => "The first entry",
        Last [Plain("end")] => "The last entry",
        Open [Plain("enter"), Plain("space")] => "Open the entry",
    }
);

impl ListCommand {
    pub fn from_key(key: &Keystroke, in_field: bool) -> Option<Self> {
        if in_field && matches!(key.key.as_str(), "home" | "end" | "space") {
            return None;
        }
        super::key_table::find(LIST_KEYS, &key.key, key.modifiers, false)
    }

    pub fn is_step(self) -> bool {
        matches!(self, Self::Up | Self::Down | Self::PageUp | Self::PageDown)
    }

    pub fn is_arrow(self) -> bool {
        matches!(self, Self::Up | Self::Down)
    }

    /// The row that a step makes active. `Open` moves nothing.
    pub fn step(
        self,
        active: Option<usize>,
        count: usize,
        page: usize,
        wrap: bool,
    ) -> Option<usize> {
        let last = count.checked_sub(1)?;
        let page = page.max(1);
        Some(match (self, active.filter(|&row| row < count)) {
            (Self::Open, _) => return None,
            (Self::First, _) | (Self::Down | Self::PageDown, None) => 0,
            (Self::Last, _) | (Self::Up | Self::PageUp, None) => last,
            (Self::Up, Some(0)) if wrap => last,
            (Self::Down, Some(row)) if wrap && row == last => 0,
            (Self::Up, Some(row)) => row.saturating_sub(1),
            (Self::Down, Some(row)) => (row + 1).min(last),
            (Self::PageUp, Some(row)) => row.saturating_sub(page),
            (Self::PageDown, Some(row)) => row.saturating_add(page).min(last),
        })
    }
}
