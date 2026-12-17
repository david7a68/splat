//! Panes and the columns between them (`design::pane`, `design::Column`).
//!
//! - `Pane`: one task's column: an optional header that stays, a body that scrolls (with the bar's
//!   lane kept), and an optional footer under the scroll for the pane's results, reasons and
//!   notices (`kit::Message`s), so a message never moves the form the DM works in.
//! - `ListDetail`: one or more lists beside their detail with a splitter between each pair.
//!   The detail fills the room the lists leave. Every list names its saved width when it is
//!   added, so the splitter always has a name and keeps the DM's width after a restart. Each
//!   splitter is a tab stop too: with the keyboard on it, it shows the focus colour, Left and Right
//!   move it by `L`, and Home gives the column back its default width; so does a double-click on
//!   it (`reset_column`).
//!
//! - `FormLayout`: settings that stack in reading order or share the available width.
mod forms;
mod results;
#[cfg(test)]
mod tests;
use crate::gui::kit::v_flex;
use crate::gui::theme::{FOCUS_WIDTH, HAIRLINE_WIDTH, L, M, S, SPLITTER_WIDTH, colors};
pub use forms::FormLayout;
use gpui::{
    AnyElement, App, DispatchPhase, ElementId, Entity, FocusHandle, IntoElement, MouseDownEvent,
    ParentElement, Pixels, RenderOnce, Role, ScrollHandle, SharedString, Styled, Window, canvas,
    div, prelude::*, px,
};
use gpui_component::{ResizableState, h_resizable, resizable_panel};
pub use results::{footer_width, message_footer};
use std::ops::Range;

/// A nested editor or list owns its own scroll. A kit column either keeps
/// its own offset or follows the page's handle (for jumps and reveals).
#[derive(Default)]
enum BodyScroll {
    Fixed,
    #[default]
    Column,
    Tracked(ScrollHandle),
    Ruled(ScrollHandle),
}

enum Padding {
    Flush,
    Sides,
    All,
}

/// One pane: a header, a scrolling body and a footer.
#[derive(IntoElement)]
pub struct Pane {
    id: ElementId,
    header: Option<AnyElement>,
    body: Vec<AnyElement>,
    review: Option<super::QuietSection>,
    footer: Vec<AnyElement>,
    scroll: BodyScroll,
    fit: bool,
    padding: Padding,
    /// The find in the pane's text. A placeholder asks for a bar above the scroll.
    /// Without it, the host swaps its own header for the bar.
    find: Option<(super::FindHandle, Option<SharedString>)>,
    /// The Undo scope it is the surface of (`scope`).
    scope: Option<super::UndoScope>,
}

impl Pane {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            header: None,
            body: Vec::new(),
            review: None,
            footer: Vec::new(),
            scroll: BodyScroll::default(),
            fit: false,
            padding: Padding::Sides,
            find: None,
            scope: None,
        }
    }

    /// A form in the room its page has already inset. One scope owns the controls
    /// and the results. A long form scrolls between its fixed header and footer.
    pub fn form(id: impl Into<ElementId>, scope: &super::UndoScope) -> Self {
        Self::new(id).flush().scope(scope)
    }

    /// The editor owns its scroll. Its heading and actions stay above it, and
    /// its messages take space only from the body. Keep one Undo scope for all three.
    pub fn editor(
        id: impl Into<ElementId>,
        scope: &super::UndoScope,
        header: impl IntoElement,
        body: impl IntoElement,
    ) -> Self {
        Self::form(id, scope)
            .fixed()
            .header(header)
            .child(div().flex_1().min_h_0().child(body))
    }

    /// The pane is the focus surface of `scope` (`kit::undo_key`): with the keyboard on a
    /// control in it, or after a press on its blank room, Ctrl+Z presses the newest Undo of that
    /// scope, its own footer's or one drawn elsewhere for it.
    fn scope(mut self, scope: &super::UndoScope) -> Self {
        self.scope = Some(scope.clone());
        self
    }

    /// Use only the height of a short form when another control follows it.
    pub fn fit(mut self) -> Self {
        self.fit = true;
        self
    }

    /// The body scrolls by a handle the page keeps: a reader's typed jump to a heading
    /// (`kit::Markdown::jump_in`) moves it.
    pub fn scroll(mut self, handle: &ScrollHandle) -> Self {
        self.scroll = BodyScroll::Tracked(handle.clone());
        self
    }

    /// The body scrolls by `handle`, with a hairline at its foot while it can scroll further
    /// (`kit::scroll::foot_rule`): a tile's body, and Lookup's entry in its tile.
    pub fn scroll_ruled(mut self, handle: &ScrollHandle) -> Self {
        self.scroll = BodyScroll::Ruled(handle.clone());
        self
    }

    /// What stays above the scroll (a title line, a search field).
    pub fn header(mut self, header: impl IntoElement) -> Self {
        self.header = Some(header.into_any_element());
        self
    }

    /// The pane's text has a find (`kit::find`): Ctrl+F with the keyboard in the pane, or on a
    /// part of the window with no search field, opens its bar above the scroll, with
    /// `placeholder` as its faint words. The text's documents take the same handle.
    pub fn find(mut self, find: &super::FindHandle, placeholder: impl Into<SharedString>) -> Self {
        self.find = Some((find.clone(), Some(placeholder.into())));
        self
    }

    /// Route Ctrl+F to this pane without adding a new row above the content.
    /// The host draws a `FindBar` in place of one of its existing controls.
    /// Accepting a search result can give the pane the keyboard with `FindHandle::focus_reader`.
    pub fn find_in_header(mut self, find: &super::FindHandle) -> Self {
        self.find = Some((find.clone(), None));
        self
    }

    /// The pane's messages, under its scroll (`kit::Message`).
    pub fn footer(mut self, message: impl IntoElement) -> Self {
        self.footer.push(message.into_any_element());
        self
    }

    /// An open repair section includes the consequence under each choice.
    /// It folds away to give the room back to the reader or editor.
    pub fn review(mut self, section: super::QuietSection) -> Self {
        self.review = Some(section);
        self
    }

    /// A complete set of results (`kit::messages::lines`) in reading order.
    pub fn messages(mut self, messages: Vec<AnyElement>) -> Self {
        self.footer.extend(messages);
        self
    }

    /// A body that does not scroll (it fills the pane and scrolls inside itself).
    pub fn fixed(mut self) -> Self {
        self.scroll = BodyScroll::Fixed;
        self
    }

    /// The note fills the space its neighbours leave. Only those neighbours
    /// have splitters. The pane keeps its own scrolling, menu bounds and F6 stop.
    pub fn note_column(self) -> gpui::Div {
        div().size_full().flex_1().min_w_0().child(self)
    }

    /// Keep all four gutters inside the pane's focus and Undo surface.
    pub fn inset(mut self) -> Self {
        self.padding = Padding::All;
        self
    }

    /// A standalone form outside a page's own gutters.
    pub fn padded(mut self) -> Self {
        self.padding = Padding::Sides;
        self
    }

    /// No `M` padding at the sides (a pane whose rows reach its edges).
    pub fn flush(mut self) -> Self {
        self.padding = Padding::Flush;
        self
    }
}

impl ParentElement for Pane {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.body.extend(elements);
    }
}

impl RenderOnce for Pane {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let body = v_flex().w_full().children(self.body);
        let body_id = ElementId::NamedChild(
            std::sync::Arc::new(self.id.clone()),
            SharedString::new_static("body"),
        );
        let mut lines = self.footer;
        let share = if let Some(section) = self.review {
            lines.insert(0, section.into_any_element());
            0.5
        } else {
            results::SHARE
        };
        let lane = if matches!(self.scroll, BodyScroll::Fixed) {
            gpui::px(0.0)
        } else {
            crate::gui::theme::SCROLL_BAR_WIDTH
        };
        let fit = !lines.is_empty() && !matches!(self.scroll, BodyScroll::Fixed);
        let compact = fit || self.fit;
        let handle = match &self.scroll {
            BodyScroll::Fixed => None,
            BodyScroll::Column => Some(super::scroll::offset(&body_id, window, cx)),
            BodyScroll::Tracked(handle) | BodyScroll::Ruled(handle) => Some(handle.clone()),
        };
        let rule = handle
            .as_ref()
            .filter(|_| fit || matches!(self.scroll, BodyScroll::Ruled(_)))
            .map(super::scroll::foot_rule);
        let room = handle
            .as_ref()
            .filter(|_| fit)
            .map(|handle| results::Room::new(&self.id, handle, window, cx));
        let below = room
            .as_ref()
            .map(results::Room::below_form)
            .unwrap_or_default();
        let body = match &handle {
            None => body.size_full().into_any_element(),
            Some(handle) if matches!(self.scroll, BodyScroll::Column) => {
                if compact {
                    super::scroll::fitting_column_with(body_id, handle, body).into_any_element()
                } else {
                    super::scroll::scroll_column_with(body_id, handle, body).into_any_element()
                }
            }
            Some(handle) => super::scroll::reading(body_id, handle, body, !compact, window, cx)
                .into_any_element(),
        };
        let (find, bar, reader) = match self.find {
            None => (None, None, None),
            Some((find, None)) => {
                let reader = find.reader_focus(cx);
                (Some(find), None, Some(reader))
            }
            Some((find, Some(words))) => {
                let id = ElementId::NamedChild(
                    std::sync::Arc::new(self.id.clone()),
                    SharedString::new_static("find"),
                );
                // A side panel can leave too little room for a query next to
                // Replace, the count and the four navigation controls.
                let narrow = handle.as_ref().is_some_and(|scroll| {
                    scroll.bounds().size.width < crate::gui::theme::PANEL_MIN_WIDTH
                });
                let bar = super::FindBar::new(id, &find)
                    .placeholder(words)
                    .stacked(narrow);
                (Some(find), Some(bar), None)
            }
        };
        let pane = div();
        // The pane is its scope's surface (`scope`): Ctrl+Z with the keyboard in it presses that
        // scope's Undo (`kit::undo_key`).
        // With no scope it is still a pane for F6 (`kit::pane_step`), by its id.
        let pane = match &self.scope {
            Some(scope) => scope.surface(pane),
            None => super::pane_step::stop(self.id.to_string(), pane),
        };
        let pane = match self.padding {
            Padding::Flush => pane,
            Padding::Sides => pane.px(M),
            Padding::All => pane.p(M),
        };
        pane.flex()
            .flex_col()
            .relative()
            .w_full()
            .when(!self.fit, |pane| pane.h_full())
            .min_h_0()
            .when_some(reader, |pane, focus| pane.track_focus(&focus))
            .when_some(find, |pane, find| {
                pane.relative()
                    .on_action(find.on_find())
                    .on_action(find.on_replace())
                    .child(find.region())
            })
            .when_some(self.header, |pane, header| pane.child(header))
            .children(bar)
            .child(
                div()
                    .relative()
                    .when(compact, |frame| frame.flex().flex_col().flex_shrink(1.))
                    .when(!compact, |frame| frame.flex_1())
                    .min_h_0()
                    .child(super::layer::body_room_start(lane, below))
                    .child(body)
                    .children(rule)
                    .child(super::layer::room_end()),
            )
            .children(results::footer(self.id, lines, share, room.as_ref()))
            .children(room.map(|room| room.watch(share)))
    }
}

/// A list's splitter and the width available to its contents always use the
/// same saved width, including when a side panel temporarily limits the range.
#[derive(Clone)]
pub struct ListSize {
    key: Option<super::edge::ColumnId>,
    natural: Pixels,
    range: Range<Pixels>,
}

impl ListSize {
    pub fn new(key: super::edge::ColumnId, natural: Pixels, range: Range<Pixels>) -> Self {
        Self {
            key: Some(key),
            natural,
            range,
        }
    }

    pub fn width(&self, cx: &App) -> Pixels {
        self.key
            .and_then(|key| super::edge::column_width(key.key, cx))
            .map_or(self.natural, px)
            .clamp(self.range.start, self.range.end)
    }
}

/// A splitter group cannot be drawn until the detail has been supplied. Only
/// the detail grows to fill the remaining space. Lists keep their scroll bars
/// clear of the splitter and the detail has room for a quiet action at its edge.
pub struct ListDetail {
    id: ElementId,
    columns: Vec<Column>,
}

impl ListDetail {
    pub const LIST_GUTTER: Pixels = S;
    pub const DETAIL_GUTTER: Pixels = L;

    pub fn new(id: impl Into<ElementId>, size: ListSize, list: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            columns: Vec::new(),
        }
        .list(size, list)
    }

    /// Add the lists in reading order, for example categories, then entries.
    pub fn list(mut self, size: ListSize, content: impl IntoElement) -> Self {
        let list = div()
            .size_full()
            .pr(Self::LIST_GUTTER)
            .when(!self.columns.is_empty(), |list| list.pl(Self::LIST_GUTTER))
            .child(super::KeyList::menu_room(content));
        self.columns.push(Column {
            size: Some(size),
            content: list.into_any_element(),
        });
        self
    }

    /// The gallery can exercise its splitter without changing campaign settings.
    pub fn preview(
        _sample: crate::gui::gallery::Sample,
        id: impl Into<ElementId>,
        natural: Pixels,
        range: Range<Pixels>,
        list: impl IntoElement,
    ) -> Self {
        Self::new(
            id,
            ListSize {
                key: None,
                natural,
                range,
            },
            list,
        )
    }

    /// Width available to the detail, including the effect of saved splitters.
    pub fn detail_width(&self, room: Pixels, cx: &App) -> Pixels {
        self.columns
            .iter()
            .filter_map(|column| column.size.as_ref())
            .fold(room - Self::DETAIL_GUTTER, |room, list| {
                room - list.width(cx)
            })
    }

    pub fn detail(self, content: impl IntoElement) -> impl IntoElement {
        self.finish(Self::DETAIL_GUTTER, content)
    }

    /// An inset form already holds the first button's padding inside its scroll clip.
    pub fn inset_detail(self, content: impl IntoElement) -> impl IntoElement {
        self.finish(Self::DETAIL_GUTTER - S, content)
    }

    fn finish(mut self, gutter: Pixels, content: impl IntoElement) -> Columns {
        let detail = div().size_full().pl(gutter).child(content);
        self.columns.push(Column {
            size: None,
            content: detail.into_any_element(),
        });
        Columns {
            id: self.id,
            columns: self.columns,
        }
    }

    /// A temporary context panel sits after the detail. It has the same
    /// splitter clearance as a list and detail in the other direction.
    pub fn with_aside(
        id: impl Into<ElementId>,
        detail: impl IntoElement,
        natural: Pixels,
        range: Range<Pixels>,
        aside: impl IntoElement,
    ) -> impl IntoElement {
        Columns {
            id: id.into(),
            columns: vec![
                Column {
                    size: None,
                    content: div()
                        .size_full()
                        .pr(Self::LIST_GUTTER)
                        .child(detail)
                        .into_any_element(),
                },
                Column {
                    size: Some(ListSize {
                        key: None,
                        natural,
                        range,
                    }),
                    content: div()
                        .size_full()
                        .pl(Self::DETAIL_GUTTER)
                        .child(aside)
                        .into_any_element(),
                },
            ],
        }
    }
}

/// A missing size means this is the detail.
struct Column {
    size: Option<ListSize>,
    content: AnyElement,
}

#[derive(IntoElement)]
struct Columns {
    id: ElementId,
    columns: Vec<Column>,
}

impl RenderOnce for Columns {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(
            ElementId::NamedChild(
                std::sync::Arc::new(self.id.clone()),
                SharedString::new_static("widths"),
            ),
            cx,
            |_, _| ResizableState::default(),
        );
        // A width the DM gave back with Home (or dragged to the default) is forgotten, so the
        // column follows its default again.
        let keys: Vec<Option<(&'static str, Pixels)>> = self
            .columns
            .iter()
            .map(|column| {
                let size = column.size.as_ref()?;
                Some((size.key?.key, size.natural))
            })
            .collect();
        let save: SaveWidths = std::rc::Rc::new(move |state, cx| {
            let sizes = state.read(cx).sizes().clone();
            for (key, size) in keys.iter().zip(sizes) {
                if let Some((key, default)) = key {
                    let width = f32::from(size).round();
                    let kept = (f32::from(*default).round() != width).then_some(width);
                    super::edge::set_column_width(key, kept, cx);
                }
            }
        });
        let mut group = h_resizable(self.id.clone())
            .with_state(&state)
            .with_handle_appearance(std::rc::Rc::new(splitter_look))
            .on_resize({
                let save = save.clone();
                move |state, _, cx| save(state, cx)
            });
        // The splitter between columns `at - 1` and `at` moves the fixed one of the two: the
        // left one when it has a width, else the right one (a column right of the rest).
        let splitters: Vec<Option<Splitter>> = (0..self.columns.len())
            .map(|at| {
                if at == 0 {
                    return None;
                }
                let (left, right) = (&self.columns[at - 1], &self.columns[at]);
                let (column, sign, fixed) = match left.size.as_ref() {
                    Some(left) => (at - 1, 1.0, left),
                    None => (at, -1.0, right.size.as_ref()?),
                };
                Some(Splitter {
                    column,
                    key: fixed.key.map(|column| column.key),
                    sign,
                    default: fixed.natural,
                    range: fixed.range.clone(),
                    name: format!(
                        "Resize {} column",
                        fixed.key.map_or("side panel", |column| column.words)
                    )
                    .into(),
                })
            })
            .collect();
        // Where each splitter's band was laid out in this frame, for the press that gives it the
        // keyboard (`press_layer`).
        let mut presses: Vec<(Band, FocusHandle, ElementId, Reset)> = Vec::new();
        for (at, (column, splitter)) in self.columns.into_iter().zip(splitters).enumerate() {
            // A saved column is a harness target by its key (`column world_list_panel`).
            let content = match column.size.as_ref().and_then(|size| size.key) {
                Some(key) => super::target(
                    div().size_full().child(column.content),
                    format!("column {}", key.key),
                )
                .into_any_element(),
                None => column.content,
            };
            // Each column is a pane for F6 (`kit::pane_step`); a pane inside it is a pane of its
            // own, taken first.
            let content = super::pane_step::column(format!("{}-column-{at}", self.id), content);
            let content = match splitter {
                Some(splitter) => {
                    let key = splitter.key;
                    let band_id = ElementId::NamedChild(
                        std::sync::Arc::new(self.id.clone()),
                        SharedString::from(format!("splitter-{at}")),
                    );
                    let (band, laid, focus) =
                        splitter.render(&self.id, at, (&state, &save), window, cx);
                    let reset: Reset = {
                        let state = state.clone();
                        std::rc::Rc::new(move |window, cx| reset_column(key, &state, window, cx))
                    };
                    presses.push((laid, focus, band_id, reset));
                    // The band first: its Tab stop comes before the pane's own controls, as the
                    // edge stands left of them.
                    div()
                        .relative()
                        .size_full()
                        .child(band)
                        .child(content)
                        .into_any_element()
                }
                None => content,
            };
            let mut panel = resizable_panel().child(content);
            if let Some(size) = column.size {
                panel = panel.size(size.width(cx)).size_range(size.range);
            }
            group = group.child(panel);
        }
        div()
            .relative()
            .size_full()
            .child(group)
            .child(press_layer(presses))
    }
}

/// A splitter's hairline, and the bar on it that answers the pointer: longer and more solid as
/// the pointer is over it, presses it and drags it. gpui-component's own look draws that bar in
/// its theme's `muted_foreground`, which is the faint of a field's placeholder; the bar is muted.
fn splitter_look(
    handle: &gpui_base::ResizeHandleContext,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    use gpui_base::{ResizeHandleState, Transition, transition};
    use gpui_component::ActiveTheme as _;
    let (length, opacity) = match handle.state() {
        ResizeHandleState::Idle => (px(0.0), 0.0),
        ResizeHandleState::Hovered => (px(20.0), 0.35),
        ResizeHandleState::Pressed => (px(28.0), 0.6),
        ResizeHandleState::Dragging => (px(44.0), 0.9),
    };
    let motion = cx.theme().motion_tokens();
    let policy = Transition::new(motion.duration_fast).easing(motion.easing_move.clone());
    // Sampled on every frame the handle draws: a transition asks for a frame only while it moves.
    let length = transition("splitter-bar-length", length, policy.clone(), window, cx);
    let opacity = transition("splitter-bar-opacity", opacity, policy, window, cx).clamp(0.0, 1.0);
    let thickness = px(3.0);
    Some(
        div()
            .flex_none()
            .flex()
            .w(HAIRLINE_WIDTH)
            .h_full()
            .items_center()
            .bg(cx.theme().border)
            .when(length > px(0.5), |line| {
                line.child(
                    div()
                        .flex_none()
                        .rounded(thickness)
                        .bg(colors().muted)
                        .opacity(opacity)
                        .w(thickness)
                        .h(length)
                        .ml((thickness - HAIRLINE_WIDTH) * -0.5),
                )
            })
            .into_any_element(),
    )
}

/// Where a splitter's band was laid out in this frame.
type Band = std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<Pixels>>>>;

use super::edge::Reset;

/// The column's own width, in the columns as a fresh page lays them out: the saved width goes,
/// and the panels start again from their widths (the others' saved ones stay). A resize to the
/// default instead would be scaled again when the page's room follows the saved width. Home on
/// the splitter and a double-click on it both come here.
fn reset_column(
    key: Option<&'static str>,
    state: &Entity<ResizableState>,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(key) = key {
        super::edge::set_column_width(key, None, cx);
    }
    state.update(cx, |state, cx| {
        state.clear();
        cx.notify();
    });
    window.refresh();
}

/// A press on gpui-component's handle (which takes the pointer) gives the splitter's band the
/// keyboard too, as a press on an edge column's splitter does; the drag goes on. Each band gets a
/// hitbox over the handle's grab band, laid out after the panels so the handle is under it: a
/// layer drawn over the columns (a dialog's backdrop, a menu) covers it too, and then the press
/// is the layer's. The second press of a double-click gives the column back its default width.
fn press_layer(presses: Vec<(Band, FocusHandle, ElementId, Reset)>) -> impl IntoElement {
    super::covering_canvas(canvas(
        move |_, window, _| {
            presses
                .iter()
                .filter_map(|(band, focus, id, reset)| {
                    let band = band.get()?;
                    let grab = gpui::Bounds::new(
                        gpui::point(band.left() - SPLITTER_WIDTH / 2.0, band.top()),
                        gpui::size(SPLITTER_WIDTH, band.size.height),
                    );
                    Some((
                        window.insert_hitbox(grab, gpui::HitboxBehavior::Normal),
                        focus.clone(),
                        id.clone(),
                        reset.clone(),
                    ))
                })
                .collect::<Vec<_>>()
        },
        |_, hitboxes, window, _| {
            for (hitbox, focus, id, reset) in hitboxes {
                super::edge::watch_double_press(id, hitbox.clone(), reset, window);
                window.on_mouse_event(move |_: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && hitbox.is_hovered(window) {
                        // After the whole press: no part behind takes the keyboard back.
                        let focus = focus.clone();
                        window.defer(cx, move |window, cx| window.focus(&focus, cx));
                    }
                });
            }
        },
    ))
}

/// Keep the saved columns' widths from the columns' state (after a drag or a key).
type SaveWidths = std::rc::Rc<dyn Fn(&Entity<ResizableState>, &mut App)>;

/// The keyboard's side of the splitter at a column's left edge (gpui-component's handle takes
/// the pointer): a tab stop that moves the fixed column beside it.
struct Splitter {
    /// The column it resizes.
    column: usize,
    /// The id its width is saved under, if it is saved.
    key: Option<&'static str>,
    /// +1 when Right widens that column (it is left of the splitter), −1 when Right narrows it.
    sign: f32,
    default: Pixels,
    range: Range<Pixels>,
    /// Its accessible name and harness target (`Resize Library entries column`).
    name: SharedString,
}

impl Splitter {
    /// A band at the left edge of column `at`, under gpui-component's handle, which keeps the
    /// keyboard: it shows the focus colour beside the hairline while it has it. With it, where
    /// it was laid out and its focus.
    fn render(
        self,
        id: &ElementId,
        at: usize,
        (state, save): (&Entity<ResizableState>, &SaveWidths),
        window: &mut Window,
        cx: &mut App,
    ) -> (AnyElement, Band, FocusHandle) {
        let band_id = ElementId::NamedChild(
            std::sync::Arc::new(id.clone()),
            SharedString::from(format!("splitter-{at}")),
        );
        let focus: FocusHandle = window
            .use_keyed_state(
                ElementId::NamedChild(std::sync::Arc::new(band_id.clone()), "focus".into()),
                cx,
                |_, cx| cx.focus_handle().tab_stop(true),
            )
            .read(cx)
            .clone();
        let focused = focus.is_focused(window);
        let laid: Band = Band::default();
        let record = {
            let laid = laid.clone();
            super::on_prepaint(move |bounds, _, _| laid.set(Some(bounds)))
        };
        let (state, save) = (state.clone(), save.clone());
        let name = self.name.clone();
        let band = div()
            .id(band_id)
            .absolute()
            .top_0()
            .left_0()
            .h_full()
            .w(HAIRLINE_WIDTH + FOCUS_WIDTH)
            .track_focus(&focus)
            .child(super::pane_step::not_first(&focus))
            .role(Role::Splitter)
            .aria_label(name.clone())
            .aria_description(KEY_HELP)
            .tooltip(super::tooltip::tip(KEY_HELP.into()))
            .on_key_down(move |event, window, cx| {
                if event.keystroke.modifiers.modified() {
                    return;
                }
                let now = state
                    .read(cx)
                    .sizes()
                    .get(self.column)
                    .copied()
                    .unwrap_or(self.default);
                let width = match event.keystroke.key.as_str() {
                    "right" => now + L * self.sign,
                    "left" => now - L * self.sign,
                    "home" => {
                        reset_column(self.key, &state, window, cx);
                        cx.stop_propagation();
                        return;
                    }
                    _ => return,
                };
                let width = width.clamp(self.range.start, self.range.end);
                cx.stop_propagation();
                if width == now {
                    return;
                }
                state.update(cx, |state, cx| {
                    state.resize_panel(self.column, width, window, cx)
                });
                save(&state, cx);
                window.refresh();
            })
            .child(record)
            // The focus line stands right of the 1 px hairline the handle draws on the edge.
            .when(focused, |band| {
                band.child(super::target(
                    div()
                        .absolute()
                        .top_0()
                        .left(HAIRLINE_WIDTH)
                        .h_full()
                        .w(FOCUS_WIDTH)
                        .bg(colors().focus),
                    format!("{name} (focused)"),
                ))
            });
        (super::target(band, name).into_any_element(), laid, focus)
    }
}

/// A splitter's key help.
pub const KEY_HELP: &str =
    "Left and Right move the edge. Home or a double-click restores the natural width.";
