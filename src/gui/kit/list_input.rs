//! Keyboard commands for a list, shared by list rows, search fields and page bindings.
use crate::gui::theme::S;
use gpui::{Context, Div, KeyBinding, KeyDownEvent, Keystroke, ParentElement, Styled, Window};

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
    const BINDINGS: [(&str, Self); 8] = [
        ("up", Self::Up),
        ("down", Self::Down),
        ("pageup", Self::PageUp),
        ("pagedown", Self::PageDown),
        ("home", Self::First),
        ("end", Self::Last),
        ("enter", Self::Open),
        ("space", Self::Open),
    ];

    pub fn bindings(context: &'static str) -> impl Iterator<Item = KeyBinding> {
        Self::BINDINGS
            .into_iter()
            .map(move |(key, command)| KeyBinding::new(key, command, Some(context)))
    }

    pub fn from_key(key: &Keystroke, in_field: bool) -> Option<Self> {
        if key.modifiers.modified()
            || in_field && matches!(key.key.as_str(), "home" | "end" | "space")
        {
            return None;
        }
        Self::BINDINGS
            .into_iter()
            .find_map(|(name, command)| (name == key.key).then_some(command))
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

/// Handled list keys stop at their owner and request a frame.
pub fn handle_list_key<V: 'static>(
    cx: &Context<V>,
    handle: impl Fn(&mut V, &Keystroke, &mut Window, &mut Context<V>) -> bool + 'static,
) -> impl Fn(&KeyDownEvent, &mut Window, &mut gpui::App) + 'static {
    cx.listener(move |view, event: &KeyDownEvent, window, cx| {
        if handle(view, &event.keystroke, window, cx) {
            cx.stop_propagation();
            cx.notify();
        }
    })
}

/// A search's field and its optional Clear button. The field takes the space the button leaves.
pub fn search_line(field: Div, clear: Option<super::Button>) -> Div {
    super::h_flex()
        .gap(S)
        .child(field.flex_1().min_w_0())
        .children(clear)
}

pub fn clear_search<V: 'static>(
    id: &'static str,
    words: &str,
    cx: &Context<V>,
    clear: impl Fn(&mut V) + 'static,
) -> Option<super::Button> {
    (!words.is_empty())
        .then(|| super::Button::quiet(id, "Clear").on_click(super::clicked(cx, clear)))
}
