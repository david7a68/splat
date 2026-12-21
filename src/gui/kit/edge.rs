use crate::gui::theme::{FOCUS_WIDTH, L, SPLITTER_WIDTH, colors};
use gpui::{
    AnyElement, App, CursorStyle, ElementId, FocusHandle, Global, InteractiveElement, IntoElement,
    ParentElement, Pixels, Role, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::*, px,
};
use std::collections::BTreeMap;
use std::ops::RangeInclusive;

const PAGE_KEEPS: Pixels = px(320.0);

#[derive(Clone, Default, PartialEq, Debug)]
pub struct ColumnWidths(pub BTreeMap<String, f32>);

impl Global for ColumnWidths {}

pub fn restore_column_widths(mut widths: BTreeMap<String, f32>, cx: &mut App) {
    // The session draft now fills the space between its neighbours.
    widths.remove("session_note_frame");
    if let Some(width) = widths.remove("session_comparison") {
        widths.entry(SESSIONS.key().to_owned()).or_insert(width);
    }
    if let Some(width) = widths.remove("session_notes") {
        widths.entry(LOOKUP.key().to_owned()).or_insert(width);
    }
    cx.set_global(ColumnWidths(widths));
}

pub fn column_widths(cx: &App) -> BTreeMap<String, f32> {
    cx.try_global::<ColumnWidths>()
        .map(|widths| widths.0.clone())
        .unwrap_or_default()
}

pub fn column_width(key: &str, cx: &App) -> Option<f32> {
    cx.try_global::<ColumnWidths>()
        .and_then(|widths| widths.0.get(key).copied())
}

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
    key: &'static str,
    side: Side,
    natural: Pixels,
    range: RangeInclusive<Pixels>,
    page_keeps: Pixels,
    name: SharedString,
    local: Option<gpui::Entity<Option<f32>>>,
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
            name: SharedString::new_static(column.words),
            local: None,
        }
    }

    pub fn page_keeps(mut self, width: Pixels) -> Self {
        self.page_keeps = width;
        self
    }

    fn bounds(&self, room: Pixels) -> (Pixels, Pixels) {
        let min = (*self.range.start()).min(self.natural);
        let max = (*self.range.end())
            .max(self.natural)
            .min((room - self.page_keeps).max(*self.range.start()));
        (min, max)
    }

    pub(super) fn panel(
        name: String,
        key: Option<ColumnId>,
        side: Side,
        natural: Pixels,
        range: std::ops::Range<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let natural = natural.clamp(range.start, range.end);
        let id = key.unwrap_or(ColumnId::new("temporary-panel", "side panel"));
        let mut panel =
            Self::new(id, side, natural, range.start..=range.end).page_keeps(Pixels::ZERO);
        if key.is_none() {
            panel.local =
                Some(window.use_keyed_state(ElementId::Name(name.into()), cx, |_, _| None));
        }
        panel
    }

    pub fn width(&self, room: Pixels, cx: &App) -> Pixels {
        let saved = match &self.local {
            Some(width) => *width.read(cx),
            None => column_width(self.key, cx),
        };
        self.fit(saved.map_or(self.natural, px), room)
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
        if let Some(local) = &self.local {
            local.update(cx, |saved, _| *saved = width);
        } else {
            set_column_width(self.key, width, cx);
        }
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
        let id = self.local.as_ref().map_or_else(
            || ElementId::Name(format!("column-{}", self.key).into()),
            |width| ElementId::from(("panel", width.entity_id())),
        );
        let focus = super::focus::own_stop(&id, window, cx);
        let handle = splitter(&self, id.clone(), &focus, room, window).into_any_element();
        let (before, after) = match self.side {
            Side::Left => (None, Some(handle)),
            Side::Right => (Some(handle), None),
        };
        let content = super::target(
            div().size_full().child(content),
            format!("column {}", self.key),
        );
        let column = self.clone();
        div()
            .id(id.clone())
            .relative()
            .flex_none()
            .h_full()
            .w(width)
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
                column.resize(wanted, room, window, cx);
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
    let key = id.clone();
    let keys = column.clone();
    let press = column.clone();
    let band_id = ElementId::NamedChild(std::sync::Arc::new(id.clone()), "splitter".into());
    let band = div()
        .id(band_id.clone())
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
            std::rc::Rc::new(move |window: &mut Window, cx: &mut App| {
                press.store(None, window, cx)
            }),
        )))
        .role(Role::Splitter)
        .aria_label(SharedString::from(format!("Resize {} column", column.name)))
        .aria_description(super::panes::KEY_HELP)
        .tooltip(super::tooltip::tip(super::panes::KEY_HELP.into()))
        .map(|band| {
            let drag = EdgeDrag {
                key,
                start: Default::default(),
            };
            super::drag::in_place(band, drag, |_, _, _| {})
        })
        .on_key_down(move |event, window, cx| {
            let pressed = event.keystroke.key.as_str();
            if event.keystroke.modifiers.modified() {
                return;
            }
            let step = match (pressed, keys.side) {
                ("right", Side::Left) | ("left", Side::Right) => L,
                ("left", Side::Left) | ("right", Side::Right) => -L,
                ("home", _) => {
                    keys.store(None, window, cx);
                    cx.stop_propagation();
                    return;
                }
                _ => return,
            };
            keys.resize(keys.width(room, cx) + step, room, window, cx);
            cx.stop_propagation();
        })
        .child(
            div()
                .h_full()
                .w(FOCUS_WIDTH)
                .bg(c.hairline)
                .when(focused, |line| {
                    super::target(
                        line.bg(c.focus),
                        format!("Resize {} column (focused)", column.name),
                    )
                })
                .when(!focused, |line| line.hover(|line| line.bg(c.rule))),
        );
    super::target(band, format!("Resize {} column", column.name))
}

#[derive(Default)]
struct PressedSplitter(Option<ElementId>);

impl Global for PressedSplitter {}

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

pub(super) type Reset = std::rc::Rc<dyn Fn(&mut Window, &mut App)>;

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

fn double_press_layer(id: ElementId, reset: Reset) -> gpui::Canvas<gpui::Hitbox> {
    gpui::canvas(
        |bounds, window, _| window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal),
        move |_, hitbox, window, _| watch_double_press(id, hitbox, reset, window),
    )
}
