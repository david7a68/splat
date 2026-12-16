//! A drag with the mouse (`docs/design-system.md`, Drag): the one way a page moves a row, or
//! brings a thing to a place that takes it. A drag is a second way: every drop does a function
//! that a key path does too.
//!
//! - [`source`]: what the DM drags. A source that cannot go now gets no drag: it shows no grab
//!   cursor and starts nothing, and its own hover or name says why.
//! - [`Ghost`]: what follows the pointer: the thing's icon and name on a raised chip.
//! - [`in_place`]: the object itself moves, so the pointer needs no chip.
//! - [`target`]: a place that takes one kind of drag. `accepts` says whether a drag lands here;
//!   while one that lands is held over it, its [`Mark`] shows where it will land; a drop does
//!   `on_drop`. A drag that does not land shows nothing and does nothing.
//! - Escape during a drag cancels it ([`escape`], the first step of the root's Escape order).
//! - [`Entry`]: an entry of a list (Library, Lookup), by its own identity: a row gives it
//!   ([`super::Row::drags`]); a note editor takes it as a link, an encounter as a creature.
use crate::gui::kit;
use crate::gui::theme::{self, Density, Type, colors};
use gpui::{
    App, AppContext as _, Context, InteractiveElement, IntoElement, ParentElement, SharedString,
    Stateful, StatefulInteractiveElement, Styled, Window,
};

/// What follows the pointer during a drag: the thing's icon and its name, on a raised chip.
#[derive(Clone)]
pub struct Ghost {
    icon: &'static str,
    name: SharedString,
}

impl Ghost {
    pub fn new(icon: &'static str, name: impl Into<SharedString>) -> Self {
        Self {
            icon,
            name: name.into(),
        }
    }
}

impl gpui::Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let c = colors();
        super::h_flex()
            .gap(theme::XS)
            .px(theme::S)
            .h(Density::Read.control())
            .rounded(theme::RADIUS_CONTROL)
            .bg(c.raised)
            .border(theme::HAIRLINE_WIDTH)
            .border_color(c.rule)
            .child(kit::icon(self.icon, Type::Body, c.text))
            .child(kit::text::one_line(Type::Strong, c.text, self.name.clone()))
    }
}

/// `element` as a drag source of `payload`, with its `ghost`; `None`: it cannot go now, and gets
/// no grab cursor and no drag.
pub fn source<E, T>(element: Stateful<E>, drag: Option<(T, Ghost)>) -> Stateful<E>
where
    Stateful<E>: StatefulInteractiveElement + Styled,
    T: 'static,
{
    match drag {
        Some((payload, ghost)) => element.cursor_grab().on_drag(payload, move |_, _, _, cx| {
            let ghost = ghost.clone();
            cx.new(|_| ghost)
        }),
        None => element,
    }
}

/// The source itself follows the pointer. Start only when GPUI crosses
/// the drag threshold, keeping the source's own cursor (grab or resize).
pub fn in_place<E, T: 'static>(
    element: Stateful<E>,
    payload: T,
    start: impl Fn(&T, &mut Window, &mut App) + 'static,
) -> Stateful<E>
where
    Stateful<E>: StatefulInteractiveElement,
{
    element.on_drag(payload, move |drag, _, window, cx| {
        start(drag, window, cx);
        cx.new(|_| NoGhost)
    })
}

/// What a drag shows under the pointer: nothing (the source itself follows it).
struct NoGhost;

impl gpui::Render for NoGhost {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        gpui::Empty
    }
}

/// An entry dragged from a list: its file (folder and path), the id the row knows, and the
/// heading the row names; never its name (`lookup::EntryFile`). Two files can hold one id (a sync
/// conflict's copy, two packages), so the file says which one the DM held. A place that takes it
/// finds that file by the one resolver (`ContentIndex::at_entry_file`, or the encounter's
/// `Encounters::drop_adds`) and acts on it through its own key path's function (the link
/// picker's insert, the encounter's Add).
pub type Entry = crate::lookup::EntryFile;

/// Where a held drag will land on a target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// Into the target (a list that takes a group): the accent outline.
    Into,
    /// Straight before the target row: the accent line at its top.
    Before,
    /// Straight after the target row: the accent line at its bottom.
    After,
}

/// `element` as a place that takes a drag of `T`: `accepts` says whether this drag lands here
/// (asked during the drag, with the app to read), `mark` where it lands while held over it, and
/// `on_drop` what a drop does. A drag that does not land shows no mark. The marks take no room:
/// the rows around a target never move while a drag passes over it.
pub fn target<E, T>(
    element: Stateful<E>,
    accepts: impl Fn(&T, &App) -> bool + 'static,
    mark: impl Fn(&T) -> Mark + 'static,
    on_drop: impl Fn(&T, &mut Window, &mut App) + 'static,
) -> Stateful<E>
where
    Stateful<E>: StatefulInteractiveElement + Styled,
    T: 'static,
{
    let target = element.can_drop(move |drag, _, cx| {
        drag.downcast_ref::<T>()
            .is_some_and(|drag| accepts(drag, cx))
    });
    target_with_feedback(target, move |drag, _| Some(mark(drag)), on_drop)
}

/// A release on this target always reaches its handler, so a refused drop can say why.
/// Only a drop that would work shows a mark.
pub fn target_with_feedback<E, T>(
    element: Stateful<E>,
    mark: impl Fn(&T, &App) -> Option<Mark> + 'static,
    on_drop: impl Fn(&T, &mut Window, &mut App) + 'static,
) -> Stateful<E>
where
    Stateful<E>: StatefulInteractiveElement + Styled,
    T: 'static,
{
    let c = colors();
    let line = theme::FOCUS_WIDTH;
    element
        .drag_over::<T>(move |style, drag, _, cx| match mark(drag, cx) {
            None => style,
            Some(Mark::Into) => style.border(line).border_color(c.accent),
            // A line over the row's edge, with a margin that takes its room back.
            Some(Mark::Before) => style.border_t(line).mt(-line).border_color(c.accent),
            Some(Mark::After) => style.border_b(line).mb(-line).border_color(c.accent),
        })
        .on_drop(move |drag: &T, window, cx| on_drop(drag, window, cx))
}

/// Escape during a drag: the drag ends where it is, and nothing is dropped. Whether there was one.
pub fn escape(window: &mut Window, cx: &mut App) -> bool {
    cx.stop_active_drag(window)
}
