use crate::gui::kit::WithTooltip as _;
use crate::gui::theme::{FOCUS_WIDTH, L, SPLITTER_WIDTH, colors};
use gpui::{
    AnyElement, App, CursorStyle, ElementId, FocusHandle, Global, InteractiveElement, IntoElement,
    ParentElement, Pixels, Role, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::*, px,
};
use std::collections::BTreeMap;
use std::ops::RangeInclusive;

const PAGE_KEEPS: Pixels = px(320.0);
const KEY_HELP: &str =
    "Left and Right move the edge. Home or a double-click restores the natural width.";

#[derive(Clone, Default, PartialEq, Debug)]
pub struct ColumnWidths(pub BTreeMap<String, f32>);

impl Global for ColumnWidths {}

pub fn restore_column_widths(widths: BTreeMap<String, f32>, cx: &mut App) {
    cx.set_global(ColumnWidths(widths));
}

pub fn column_widths(cx: &App) -> BTreeMap<String, f32> {
    let widths = cx.try_global::<ColumnWidths>();
    widths.cloned().unwrap_or_default().0
}

pub fn column_width(key: &str, cx: &App) -> Option<f32> {
    cx.try_global::<ColumnWidths>()?.0.get(key).copied()
}

pub fn set_column_width(key: &str, width: Option<f32>, cx: &mut App) {
    let widths = &mut cx.default_global::<ColumnWidths>().0;
    widths.remove(key);
    widths.extend(width.map(|width| (key.to_owned(), width)));
}

#[derive(Clone, Copy)]
pub struct ColumnId {
    pub(super) key: &'static str,
    pub(super) words: &'static str,
}

impl ColumnId {
    pub const fn new(key: &'static str, words: &'static str) -> Self {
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
pub const CONNECTIONS: ColumnId = ColumnId::new("world_connections", "connections");
pub const SESSIONS: ColumnId = ColumnId::new("session_list_panel", "sessions");
pub const CANVAS: ColumnId = ColumnId::new("session_canvas", "canvas");
pub const TEMPLATES: ColumnId = ColumnId::new("template_list_panel", "templates");
pub const EARLIER: ColumnId = ColumnId::new("earlier_list_panel", "earlier versions");
pub const PACKAGES: ColumnId = ColumnId::new("campaign_modules", "campaign packages");
pub const NOTES: ColumnId = ColumnId::new(LOOKUP.key(), "session notes");
pub const LOOKUP: ColumnId = ColumnId::new("lookup", "Lookup");
pub const TIMELINE: ColumnId = ColumnId::new("timeline_detail_panel", "timeline details");
pub const RUN: ColumnId = ColumnId::new("run_panel", "fight panel");
pub const SETUP: ColumnId = ColumnId::new("run_setup_panel", "fight panel");
pub const LOG: ColumnId = ColumnId::new("run_ended_log", "fight panel");
pub const ADD: ColumnId = ColumnId::new("encounter_add", "creature search");
pub const ENCOUNTERS: ColumnId = ColumnId::new("encounters_list_panel", "encounters");

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Left,
    Right,
}

struct EdgeDrag {
    key: ElementId,
    start: std::cell::OnceCell<gpui::Bounds<Pixels>>,
}

#[derive(Clone)]
pub struct EdgeColumn {
    pub(super) key: &'static str,
    pub(super) side: Side,
    natural: Pixels,
    pub(super) range: RangeInclusive<Pixels>,
    page_keeps: Pixels,
    spans: Pixels,
    name: SharedString,
}

impl EdgeColumn {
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
            spans: Pixels::ZERO,
            name: SharedString::new_static(column.words),
        }
    }

    pub fn key(&self) -> &'static str {
        self.key
    }

    /// A list of a `ListDetail`.
    pub fn list(column: ColumnId, natural: Pixels, range: std::ops::Range<Pixels>) -> Self {
        let natural = natural.clamp(range.start, range.end);
        Self::new(column, Side::Left, natural, range.start..=range.end)
    }

    properties! {
        page_keeps(Pixels),
        /// The width of the column beyond this one that its content covers too, for now.
        spans(Pixels),
    }

    fn bounds(&self, room: Pixels) -> (Pixels, Pixels) {
        let min = (*self.range.start()).min(self.natural);
        let max = (*self.range.end())
            .max(self.natural)
            .min((room - self.page_keeps).max(*self.range.start()));
        (min, max)
    }

    pub fn width(&self, room: Pixels, cx: &App) -> Pixels {
        self.fit(column_width(self.key, cx).map_or(self.natural, px), room)
    }

    fn fit(&self, wanted: Pixels, room: Pixels) -> Pixels {
        let (min, max) = self.bounds(room);
        wanted.clamp(min, max.max(min)).min(room).round()
    }

    fn resize(&self, wanted: Pixels, room: Pixels, window: &mut Window, cx: &mut App) {
        let width = self.fit(wanted, room);
        if width != self.width(room, cx) {
            let save = (width != self.natural.round()).then(|| width.into());
            self.store(save, window, cx);
        }
    }

    fn store(&self, width: Option<f32>, window: &mut Window, cx: &mut App) {
        set_column_width(self.key, width, cx);
        window.refresh();
    }

    pub fn render(
        self,
        room: Pixels,
        content: impl IntoElement,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let width = self.width(room, cx);
        let id = ElementId::Name(format!("column-{}", self.key).into());
        let focus = super::focus::own_stop(&id, window, cx);
        let handle = splitter(&self, id.clone(), &focus, room, window).into_any_element();
        let (before, after) = match self.side {
            Side::Left => (None, Some(handle)),
            Side::Right => (Some(handle), None),
        };
        let column = self.clone();
        div()
            .id(id.clone())
            .relative()
            .flex_none()
            .h_full()
            .w(width + self.spans)
            .on_drag_move::<EdgeDrag>(move |event, window, cx| {
                let drag = event.drag(cx);
                if drag.key != id {
                    return;
                }
                let start = drag.start.get_or_init(|| event.bounds);
                let pointer = event.event.position.x;
                let wanted = match column.side {
                    Side::Left => pointer - start.left(),
                    Side::Right => start.right() - pointer,
                };
                column.resize(wanted - column.spans, room, window, cx);
            })
            .child(super::layer::room_start(px(0.0)))
            .children(before)
            .child(super::pane_step::column(
                format!("column-{}", self.key),
                content,
            ))
            .children(after)
            .child(super::layer::room_end())
            .into_any_element()
    }
}

fn splitter(
    column: &EdgeColumn,
    id: ElementId,
    focus: &FocusHandle,
    room: Pixels,
    window: &Window,
) -> impl IntoElement {
    let c = colors();
    let focused = focus.is_focused(window);
    let name = format!("Resize {} column", column.name);
    let line = div().h_full().w(FOCUS_WIDTH);
    let drag = EdgeDrag {
        key: id.clone(),
        start: Default::default(),
    };
    let (keys, reset) = (column.clone(), column.clone());
    let band = super::pane_step::between(div())
        .id((id.clone(), "splitter"))
        .absolute()
        .top_0()
        .h_full()
        .w(SPLITTER_WIDTH)
        .map(|band| match column.side {
            Side::Left => band.right(-SPLITTER_WIDTH / 2.0),
            Side::Right => band.left(-SPLITTER_WIDTH / 2.0),
        })
        .flex()
        .justify_center()
        .cursor(CursorStyle::ResizeLeftRight)
        .track_focus(focus)
        .capture_any_mouse_down({
            let focus = focus.clone();
            move |event, window, cx| {
                window.focus(&focus, cx);
                window.prevent_default();
                if event.button == gpui::MouseButton::Left && event.click_count == 2 {
                    let reset = reset.clone();
                    window.defer(cx, move |window, cx| reset.store(None, window, cx));
                }
            }
        })
        .role(Role::Splitter)
        .aria_label(SharedString::from(name.clone()))
        .aria_description(KEY_HELP)
        .with_tooltip(KEY_HELP)
        .map(|band| super::drag::in_place(band, drag, |_, _, _| {}))
        .on_key_down(move |event, window, cx| {
            if event.keystroke.modifiers.modified() {
                return;
            }
            let grows = match keys.side {
                Side::Left => "right",
                Side::Right => "left",
            };
            match event.keystroke.key.as_str() {
                "home" => keys.store(None, window, cx),
                key @ ("left" | "right") => {
                    let step = if key == grows { L } else { -L };
                    keys.resize(keys.width(room, cx) + step, room, window, cx);
                }
                _ => return,
            }
            cx.stop_propagation();
        })
        .child(match focused {
            true => super::target(line.bg(c.focus), format!("{name} (focused)")),
            false => line.bg(c.hairline).hover(|line| line.bg(c.rule)),
        });
    super::target(band, name)
}
