//! A side column the DM can drag wider or narrower (`design::Column`): the rail, and the panel
//! beside a page (Lookup, the session's notes). Until the DM drags it, a column has its natural
//! width, which can follow the window. After that it has the DM's width, here and after a
//! restart, and the page beside it takes what is left.
//!
//! The DM's widths, by column id (`navigation`, `lookup`, `library_sections`, …), live in one
//! GPUI global (`ColumnWidths`), so a column deep in a page
//! needs no path back to the root. The root restores them at the start and saves them with
//! `ui_state` when they change. `kit::ListDetail` keeps its splitters' widths there too
//! (`ListSize::new`).
//!
//! The splitter on the column's inner edge drags it; with the keyboard on it, Left and Right move
//! the edge by `L` and Home gives back the natural width; so does a double-click on it
//! (`EdgeColumn::reset`).
use crate::gui::theme::{FOCUS_WIDTH, L, SPLITTER_WIDTH, colors};
use gpui::{
    AnyElement, App, CursorStyle, ElementId, FocusHandle, Global, InteractiveElement, IntoElement,
    ParentElement, Pixels, Role, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::*, px,
};
use std::collections::BTreeMap;
use std::ops::RangeInclusive;

/// What a drag leaves for the page beside a column, unless the column says more
/// (`design::column::PAGE_KEEPS`).
const PAGE_KEEPS: Pixels = px(320.0);

/// The widths the DM dragged columns to, by column id.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct ColumnWidths(pub BTreeMap<String, f32>);

impl Global for ColumnWidths {}

/// Restore the widths this computer remembers (the root, once at the start).
pub fn restore_column_widths(mut widths: BTreeMap<String, f32>, cx: &mut App) {
    // The session draft now fills the space between its neighbours.
    widths.remove("session_note_frame");
    // The left-panel views other than Canvas share the list splitter. Keep a previous
    // comparison width if the DM never resized the list.
    if let Some(width) = widths.remove("session_comparison") {
        widths.entry(SESSIONS.key().to_owned()).or_insert(width);
    }
    // Lookup, Trackers and Notes take turns in one column. Keep its Lookup width,
    // or the old Notes width when that was the only one the DM dragged.
    if let Some(width) = widths.remove("session_notes") {
        widths.entry(LOOKUP.key().to_owned()).or_insert(width);
    }
    cx.set_global(ColumnWidths(widths));
}

/// Every width the DM chose, for `ui_state`.
pub fn column_widths(cx: &App) -> BTreeMap<String, f32> {
    cx.try_global::<ColumnWidths>()
        .map(|widths| widths.0.clone())
        .unwrap_or_default()
}

/// The width the DM dragged this column to, if they did (`design::column_width`).
pub fn column_width(key: &str, cx: &App) -> Option<f32> {
    cx.try_global::<ColumnWidths>()
        .and_then(|widths| widths.0.get(key).copied())
}

/// Keep the DM's width of a column (`None` forgets it: the column goes back to its natural
/// width).
pub fn set_column_width(key: &str, width: Option<f32>, cx: &mut App) {
    let widths = &mut cx.default_global::<ColumnWidths>().0;
    match width {
        Some(width) => {
            widths.insert(key.to_owned(), width);
        }
        None => {
            widths.remove(key);
        }
    }
}

/// The stable key in ui_state and the words in the splitter's name travel
/// together. Only a column registered here can persist a width.
#[derive(Clone, Copy)]
pub struct ColumnId {
    pub(super) key: &'static str,
    pub(super) words: &'static str,
}

impl ColumnId {
    const fn new(key: &'static str, words: &'static str) -> Self {
        Self { key, words }
    }

    pub const fn key(self) -> &'static str {
        self.key
    }
}

pub const NAVIGATION: ColumnId = ColumnId::new("navigation", "navigation");
pub const CATEGORIES: ColumnId = ColumnId::new("library_sections", "Library categories");
pub const ENTRIES: ColumnId = ColumnId::new("library_entries", "Library entries");
pub const WORLD: ColumnId = ColumnId::new("world_list_panel", "World notes");
pub const SESSIONS: ColumnId = ColumnId::new("session_list_panel", "sessions");
pub const CANVAS: ColumnId = ColumnId::new("session_canvas", "canvas");
pub const TEMPLATES: ColumnId = ColumnId::new("template_list_panel", "templates");
pub const PACKAGES: ColumnId = ColumnId::new("campaign_modules", "campaign packages");
pub const NOTES: ColumnId = ColumnId::new(LOOKUP.key(), "session notes");
pub const LOOKUP: ColumnId = ColumnId::new("lookup", "Lookup");
pub const TIMELINE: ColumnId = ColumnId::new("timeline_detail_panel", "timeline details");
pub const RUN: ColumnId = ColumnId::new("run_panel", "fight panel");
pub const SETUP: ColumnId = ColumnId::new("run_setup_panel", "fight panel");
pub const LOG: ColumnId = ColumnId::new("run_ended_log", "fight panel");
pub const ADD: ColumnId = ColumnId::new("encounter_add", "creature search");
pub const ENCOUNTERS: ColumnId = ColumnId::new("encounters_list_panel", "encounters");

/// Which edge of the window or page the column stands at.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    /// At the left; the splitter is on its right edge (the rail).
    Left,
    /// At the right; the splitter is on its left edge (Lookup, the notes panel).
    Right,
}

/// The drag of one column's splitter.
struct EdgeDrag {
    key: &'static str,
    // The neighbouring column can shrink as this one grows. Measure the entire
    // drag from the same edge so that movement is not counted a second time.
    start: std::cell::OnceCell<gpui::Bounds<Pixels>>,
}

/// What a drag shows under the pointer: nothing (the column itself follows it).
struct NoGhost;

impl gpui::Render for NoGhost {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        gpui::Empty
    }
}

/// A side column with a splitter on its inner edge.
///
/// ```ignore
/// let column = kit::EdgeColumn::new(kit::edge::LOOKUP, Side::Right, natural, PANEL_MIN_WIDTH..=PANEL_DRAG_MAX_WIDTH)
///     .page_keeps(PANEL_LEAVES_PAGE);
/// let width = column.width(room, cx);
/// column.render(room, panel, window, cx)
/// ```
#[derive(Clone)]
pub struct EdgeColumn {
    key: &'static str,
    side: Side,
    natural: Pixels,
    range: RangeInclusive<Pixels>,
    page_keeps: Pixels,
    name: SharedString,
}

impl EdgeColumn {
    /// The column `key` (the id that `ui_state` keeps), its natural width and the range a drag
    /// keeps it in.
    pub fn new(
        column: ColumnId,
        side: Side,
        natural: Pixels,
        range: RangeInclusive<Pixels>,
    ) -> Self {
        Self {
            key: column.key,
            side,
            natural,
            range,
            page_keeps: PAGE_KEEPS,
            name: SharedString::new_static(column.words),
        }
    }

    /// For a page that needs more than the usual room beside this column.
    pub fn page_keeps(mut self, width: Pixels) -> Self {
        self.page_keeps = width;
        self
    }

    /// The narrowest and widest the column can be in `room` (`Column::bounds`).
    fn bounds(&self, room: Pixels) -> (Pixels, Pixels) {
        let min = (*self.range.start()).min(self.natural);
        let max = (*self.range.end())
            .max(self.natural)
            .min((room - self.page_keeps).max(*self.range.start()));
        (min, max)
    }

    /// The width this column draws at in `room` (the room of its side of the window, the column
    /// included): the DM's width when they dragged it, else its natural width, inside its range.
    pub fn width(&self, room: Pixels, cx: &App) -> Pixels {
        let (min, max) = self.bounds(room);
        let chosen = column_width(self.key, cx).map_or(self.natural, px);
        chosen.clamp(min, max.max(min)).min(room).round()
    }

    /// The natural width again: the DM's width is forgotten. Home on the splitter and a
    /// double-click on it both come here.
    fn reset(&self, window: &mut Window, cx: &mut App) {
        set_column_width(self.key, None, cx);
        window.refresh();
    }

    /// The column at its width in `room`, holding `content`, with its splitter on the inner edge.
    pub fn render(
        self,
        room: Pixels,
        content: impl IntoElement,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let width = self.width(room, cx);
        let id = ElementId::Name(format!("column-{}", self.key).into());
        let focus = window
            .use_keyed_state(
                ElementId::NamedChild(std::sync::Arc::new(id.clone()), "splitter-focus".into()),
                cx,
                |_, cx| cx.focus_handle().tab_stop(true),
            )
            .read(cx)
            .clone();
        let handle = splitter(&self, id.clone(), &focus, room, window);
        let column = self.clone();
        div()
            .id(id)
            .relative()
            .flex_none()
            .h_full()
            .w(width)
            .on_drag_move::<EdgeDrag>(move |event, window, cx| {
                let drag = event.drag(cx);
                if drag.key != column.key {
                    return;
                }
                let start = drag.start.get_or_init(|| event.bounds);
                let pointer = event.event.position.x;
                let wanted = match column.side {
                    Side::Left => pointer - start.left(),
                    Side::Right => start.right() - pointer,
                };
                let (min, max) = column.bounds(room);
                let width = wanted.clamp(min, max.max(min)).min(room).round();
                set_column_width(column.key, Some(f32::from(width)), cx);
                window.refresh();
            })
            .child(super::layer::room_start(px(0.0)))
            // The column is a pane for F6 (`kit::pane_step::column`).
            .child(super::pane_step::column(
                format!("column-{}", self.key),
                content,
            ))
            .child(handle)
            .child(super::layer::room_end())
            .into_any_element()
    }
}

/// The splitter: a band `SPLITTER_WIDTH` wide over the column's inner edge. It shows the focus
/// colour while the keyboard is on it.
fn splitter(
    column: &EdgeColumn,
    id: ElementId,
    focus: &FocusHandle,
    room: Pixels,
    window: &Window,
) -> impl IntoElement {
    let c = colors();
    let focused = focus.is_focused(window);
    let key = column.key;
    let keys = column.clone();
    let press = column.clone();
    let band_id = ElementId::NamedChild(std::sync::Arc::new(id.clone()), "splitter".into());
    let band = div()
        .id(ElementId::NamedChild(
            std::sync::Arc::new(id),
            "splitter".into(),
        ))
        .absolute()
        .top_0()
        .h_full()
        .w(SPLITTER_WIDTH)
        .when(column.side == Side::Left, |band| {
            band.right(-(SPLITTER_WIDTH / 2.0))
        })
        .when(column.side == Side::Right, |band| {
            band.left(-(SPLITTER_WIDTH / 2.0))
        })
        .flex()
        .justify_center()
        .cursor(CursorStyle::ResizeLeftRight)
        .track_focus(focus)
        .child(super::pane_step::not_first(focus))
        // A press on the band gives it the keyboard before an element drawn over its outer half
        // takes the press (the shell's page area beside the rail's splitter holds a focus handle
        // and is drawn after the rail). The drag still starts: it does not wait on this.
        .capture_any_mouse_down({
            let focus = focus.clone();
            move |_, window, cx| {
                window.focus(&focus, cx);
                window.prevent_default();
            }
        })
        // A double-click on it gives back the natural width, as Home does.
        .child(super::covering_canvas(double_press_layer(
            band_id,
            std::rc::Rc::new(move |window: &mut Window, cx: &mut App| press.reset(window, cx)),
        )))
        .role(Role::Splitter)
        .aria_label(SharedString::from(format!("Resize {} column", column.name)))
        .aria_description(super::panes::KEY_HELP)
        .on_drag(
            EdgeDrag {
                key,
                start: Default::default(),
            },
            |_, _, _, cx| cx.new(|_| NoGhost),
        )
        .on_key_down(move |event, window, cx| {
            let pressed = event.keystroke.key.as_str();
            if event.keystroke.modifiers.modified() {
                return;
            }
            let step = match (pressed, keys.side) {
                ("right", Side::Left) | ("left", Side::Right) => L,
                ("left", Side::Left) | ("right", Side::Right) => -L,
                ("home", _) => {
                    keys.reset(window, cx);
                    cx.stop_propagation();
                    return;
                }
                _ => return,
            };
            let (min, max) = keys.bounds(room);
            let now = keys.width(room, cx);
            let next = (now + step).clamp(min, max.max(min)).min(room);
            set_column_width(keys.key, Some(f32::from(next)), cx);
            cx.stop_propagation();
            window.refresh();
        })
        .child(
            div()
                .h_full()
                .w(FOCUS_WIDTH)
                .when(focused, |line| {
                    super::target(
                        line.bg(c.focus),
                        format!("Resize {} column (focused)", column.name),
                    )
                })
                .hover(|line| line.bg(c.rule)),
        );
    super::target(band, format!("Resize {} column", column.name))
}

/// The splitter that took the last left press, by its id: a double-click counts only when both
/// of its presses were on one splitter.
#[derive(Default)]
struct PressedSplitter(Option<ElementId>);

impl Global for PressedSplitter {}

/// One left or other press seen by splitter `id` (`over`: the press is on it). Whether it is the
/// second press of a double-click whose first press was on this splitter too. A press anywhere
/// else forgets this splitter, so a press beside it and a quick press on it are no double-click.
fn second_press(id: &ElementId, over: bool, event: &gpui::MouseDownEvent, cx: &mut App) -> bool {
    let last = &mut cx.default_global::<PressedSplitter>().0;
    if !over {
        if last.as_ref() == Some(id) {
            *last = None;
        }
        return false;
    }
    if event.button != gpui::MouseButton::Left {
        *last = None;
        return false;
    }
    let double = event.click_count == 2 && last.as_ref() == Some(id);
    *last = Some(id.clone());
    double
}

/// A splitter's way back to its natural width (`EdgeColumn::reset`, `panes::reset_column`).
pub(super) type Reset = std::rc::Rc<dyn Fn(&mut Window, &mut App)>;

/// Watch the window's presses for splitter `id` laid out at `hitbox`: the second press of a
/// double-click on it calls `reset`, after the whole press (a drag's handle has its press
/// first). Every splitter kind resets through this, so none counts a click on another place.
pub(super) fn watch_double_press(
    id: ElementId,
    hitbox: gpui::Hitbox,
    reset: Reset,
    window: &mut Window,
) {
    window.on_mouse_event(move |event: &gpui::MouseDownEvent, phase, window, cx| {
        if phase != gpui::DispatchPhase::Capture {
            return;
        }
        if second_press(&id, hitbox.is_hovered(window), event, cx) {
            let reset = reset.clone();
            window.defer(cx, move |window, cx| reset(window, cx));
        }
    });
}

/// An element over a splitter's band that watches presses for it (`watch_double_press`).
fn double_press_layer(id: ElementId, reset: Reset) -> gpui::Canvas<gpui::Hitbox> {
    gpui::canvas(
        |bounds, window, _| window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal),
        move |_, hitbox, window, _| watch_double_press(id, hitbox, reset, window),
    )
}
