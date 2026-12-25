/// Builder methods that set a field of the part, or of its `in` part.
macro_rules! properties {
    (@set [$(#[$doc:meta])*] [$($part:ident)?] $name:ident) => {
        $(#[$doc])*
        pub fn $name(mut self) -> Self {
            self$(.$part)?.$name = true;
            self
        }
    };
    (@set [$(#[$doc:meta])*] [$($part:ident)?] $name:ident(text)) => {
        $(#[$doc])*
        pub fn $name(mut self, words: impl Into<gpui::SharedString>) -> Self {
            self$(.$part)?.$name = Some(words.into());
            self
        }
    };
    (@set [$(#[$doc:meta])*] [$($part:ident)?] $name:ident(reason)) => {
        $(#[$doc])*
        pub fn $name(mut self, reason: Option<impl Into<gpui::SharedString>>) -> Self {
            self$(.$part)?.$name = reason.map(Into::into);
            self
        }
    };
    (@set [$(#[$doc:meta])*] [$($part:ident)?] $name:ident(fn($($arg:ty),*))) => {
        $(#[$doc])*
        pub fn $name(
            mut self,
            handler: impl Fn($($arg,)* &mut gpui::Window, &mut gpui::App) + 'static,
        ) -> Self {
            self$(.$part)?.$name = Some(std::rc::Rc::new(handler));
            self
        }
    };
    (@set [] [press] name(words)) => {
        pub fn name(mut self, words: impl Into<gpui::SharedString>) -> Self {
            let name = words.into();
            #[cfg(test)]
            $crate::gui::kit::key_list::keys_move::named(&self.press.name, &name);
            self.press.name = name;
            self
        }
    };
    (@set [$(#[$doc:meta])*] [$($part:ident)?] $name:ident($ty:ty)) => {
        $(#[$doc])*
        pub fn $name(mut self, value: $ty) -> Self {
            self$(.$part)?.$name = value.into();
            self
        }
    };
    (in $part:ident: $($name:ident $(($($arg:tt)+))?,)+) => {
        $($crate::gui::kit::properties!(@set [] [$part] $name $(($($arg)+))?);)+
    };
    ($($(#[$doc:meta])* $name:ident $(($($arg:tt)+))?,)+) => {
        $($crate::gui::kit::properties!(@set [$(#[$doc])*] [] $name $(($($arg)+))?);)+
    };
}

macro_rules! event_handler {
    ($(#[$doc:meta])* $name:ident($($arg:ty),*)) => {
        $crate::gui::kit::properties!($(#[$doc])* $name(fn($($arg),*)),);
    };
}

pub(crate) use {event_handler, properties};

pub mod action_tile;
pub mod acts;
pub mod button;
pub mod checkbox;
pub mod columns;
pub mod comparison;
mod copied;
pub use copied::Copied;
pub mod creature_filter;
pub mod d20;
pub mod dialog;
pub mod drag;
pub mod edge;
pub mod empty;
pub mod fact;
pub mod field;
pub mod file;
pub mod find;
pub mod focus;
pub mod fold;
pub mod hp;
pub mod key_list;
pub mod key_table;
pub mod layer;
pub mod link;
pub mod link_card;
pub mod list;
pub mod list_input;
pub mod list_place;
pub mod markdown;
pub mod markdown_source;
pub mod measure;
pub mod menu;
pub mod message;
pub mod motion;
pub mod nav;
pub mod new_key;
pub mod note_editor;
pub(crate) mod note_outline;
pub mod npc_card;
mod pager;
pub(crate) mod results;
pub use pager::Pager;
pub mod pane_step;
pub mod panes;
pub mod picker;
pub mod portrait;
pub mod reveal;
pub(crate) mod rich_paste;
pub mod roll_link;
pub mod scroll;
pub mod section;
pub mod spell;
pub(crate) mod spelling;
pub mod status;
pub mod stepper;
pub mod surface;
pub mod tabs;
pub mod text;
pub mod title;
pub mod tooltip;
pub(crate) mod undo_key;
pub mod value;
pub mod virtual_list;
pub mod world_type;

pub use acts::{SaveBar, acts};
pub use button::{Button, IconButton};
pub use checkbox::{Checkbox, Switch};
pub use columns::{ColumnsTop, columns};
pub use comparison::DraftComparison;
pub use creature_filter::FilterBar;
pub use dialog::Dialog;
pub use edge::EdgeColumn;
pub use empty::{NoMatches, empty_state};
pub use field::{EditorHandle, TextEditor, TextField, field, help};
pub use file::OpenFile;
pub use find::{FindBar, FindHandle};
pub use fold::FoldHeading;
pub use key_list::{KeptIndex, KeyList, Keys, ROW_KEYS, RowAction, RowCommand, RowIds, RowIndex};
pub use key_table::{Chord, Held, KeyRow};
pub use link::{Link, link};
pub use list::{Listed, Row, selected_look, selected_mark, two_line_row, unsaved_mark};
pub use list_input::ListCommand;
pub use list_place::{ListPlace, ListPlaces, PlaceKey, RowKey};
pub use markdown::{Markdown, markdown};
pub(crate) use markdown::{ProseSize, TileProse};
pub use menu::{Dropdown, LayerMenu, MenuButton, MenuItem, raised};
pub use message::{Message, Tone};
pub use nav::NavItem;
pub use note_editor::{
    Attached, EditAnswer, Made, MadeFile, MadeKind, MadeStep, NewImage, NewNote, NoteEditor,
    NoteHandle, NoteKey, NoteLink, NoteLinks, NoteRead,
};
pub use pane_step::PaneStop;
pub use panes::{FormLayout, ListDetail, Pane};
pub use picker::{Answer, Identity, Pick, Picker, PickerRow, PickerSource};
pub use portrait::portrait;
pub use roll_link::RollNumber;
pub use scroll::scroll_column;
pub use section::{QuietSection, Section};
pub use status::{Status, StatusLink, searching, status, status_link};
pub use stepper::Stepper;
pub use tabs::Segmented;
pub use text::{
    body_text, gap, group_heading, heading, icon, label, marked, rule, ruled_heading,
    secondary_text, text,
};
pub use title::Header;
pub use tooltip::WithTooltip;
pub use undo_key::undo_button;
pub use value::Value;
pub use virtual_list::{measured_column, placed_rows, uniform_column};

use gpui::{ParentElement, SharedString, Styled};

pub use gpui_base::{h_flex, v_flex};

pub fn flex_row() -> gpui::Div {
    gpui::div().flex().flex_row()
}

/// The element in an absolute box.
pub fn placed<E: gpui::Styled>(element: E, at: gpui::Bounds<gpui::Pixels>) -> E {
    let element = element.absolute().left(at.left()).top(at.top());
    element.w(at.size.width).h(at.size.height)
}

pub fn wrapping_row() -> gpui::Div {
    flex_row().flex_wrap().items_center()
}

pub(crate) fn refresh_next_frame(window: &gpui::Window) {
    #[cfg(test)]
    probe::REDRAW.set(true);
    window.on_next_frame(|window, _| window.refresh());
}

pub(crate) fn on_prepaint(
    observe: impl FnOnce(gpui::Bounds<gpui::Pixels>, &mut gpui::Window, &mut gpui::App) + 'static,
) -> gpui::Canvas<()> {
    covering_canvas(gpui::canvas(observe, |_, _, _, _| {}))
}

pub(crate) fn on_paint(
    paint: impl FnOnce(gpui::Bounds<gpui::Pixels>, &mut gpui::Window, &mut gpui::App) + 'static,
) -> gpui::Canvas<()> {
    covering_canvas(gpui::canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| paint(bounds, window, cx),
    ))
}

fn covering_canvas<T>(canvas: gpui::Canvas<T>) -> gpui::Canvas<T> {
    canvas.absolute().top_0().left_0().size_full()
}

pub(crate) fn row_control<E: gpui::InteractiveElement>(element: E) -> E {
    element.on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

pub type OnClick = std::rc::Rc<dyn Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App)>;

/// A double click is one act. The control is still under the pointer after it acts, so a second
/// press would act again.
pub fn once(
    act: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static {
    move |event, window, cx| {
        if event.click_count() < 2 {
            act(event, window, cx);
        }
    }
}

pub fn clicked<V: 'static>(
    cx: &gpui::Context<V>,
    change: impl Fn(&mut V) + 'static,
) -> impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static {
    on_edit(cx, move |view, _| change(view))
}

pub fn on_edit<V: 'static, E: ?Sized>(
    cx: &gpui::Context<V>,
    change: impl Fn(&mut V, &E) + 'static,
) -> impl Fn(&E, &mut gpui::Window, &mut gpui::App) + 'static {
    cx.listener(move |view, event, _, cx| {
        change(view, event);
        cx.notify();
    })
}

pub fn on_act<V: 'static>(
    cx: &gpui::Context<V>,
    change: impl Fn(&mut V) + 'static,
) -> impl Fn(&mut gpui::Window, &mut gpui::App) + 'static {
    on_window_act(cx, move |view, _, cx| {
        change(view);
        cx.notify();
    })
}

pub fn on_window_act<V: 'static>(
    cx: &gpui::Context<V>,
    act: impl Fn(&mut V, &mut gpui::Window, &mut gpui::Context<V>) + 'static,
) -> impl Fn(&mut gpui::Window, &mut gpui::App) + 'static {
    let listener = cx.listener(move |view, _: &(), window, cx| act(view, window, cx));
    move |window, cx| listener(&(), window, cx)
}

pub type OnAct = std::rc::Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>;

pub type OnSelect<K> = std::rc::Rc<dyn Fn(&K, &mut gpui::Window, &mut gpui::App)>;

pub fn named_target<E: gpui::StatefulInteractiveElement + ParentElement>(
    element: E,
    role: gpui::Role,
    label: impl Into<SharedString>,
) -> E {
    let label = label.into();
    target_as(
        element.role(role).aria_label(label.clone()),
        label,
        Some(role),
    )
}

pub fn target<E: ParentElement>(element: E, test_name: impl Into<SharedString>) -> E {
    target_as(element, test_name, None)
}

/// A control: the layout check reads it by its role. `target` names a place that takes no press.
#[allow(unused_variables)]
pub fn target_as<E: ParentElement>(
    element: E,
    name: impl Into<SharedString>,
    role: Option<gpui::Role>,
) -> E {
    #[cfg(test)]
    let element = element.child(probe::target(name.into(), role));
    element
}

/// A control whose element has no id of its own.
#[allow(unused_variables)]
fn control_as<E: ParentElement>(
    element: E,
    id: &gpui::ElementId,
    name: impl Into<SharedString>,
    role: gpui::Role,
) -> E {
    #[cfg(test)]
    let element = element.child(probe::control(id.clone(), name.into(), role));
    element
}

pub fn expanded<E: gpui::StatefulInteractiveElement + ParentElement>(
    element: E,
    name: &str,
    open: bool,
) -> E {
    let element = element.aria_expanded(open);
    if open {
        target(element, format!("{name} (open)"))
    } else {
        element
    }
}

#[cfg(test)]
pub(crate) fn shown_text<E: ParentElement>(element: E, words: &str) -> E {
    element.child(probe::text(words.to_owned().into()))
}

/// Reports the words of `text` as drawn, as a `Label` does for its own.
#[cfg(test)]
pub(crate) fn drawn_text<E: ParentElement>(element: E, text: &gpui::StyledText) -> E {
    let layout = text.layout().clone();
    element.child(on_paint(move |_, window, _| {
        probe::layout::label(&layout, window)
    }))
}

#[cfg(test)]
pub(crate) fn covered<E: ParentElement>(element: E) -> E {
    element.child(probe::cover())
}

#[cfg(test)]
pub(crate) fn layer_open(window: &gpui::Window, cx: &mut gpui::App) -> bool {
    layer::open(window, cx)
}

pub fn window_closed(id: gpui::WindowId, cx: &mut gpui::App) {
    layer::forget(id, cx);
}

#[cfg(test)]
pub(crate) mod probe {
    pub(crate) mod layout;
    mod query;
    pub(crate) use query::Query;

    use gpui::{Bounds, Pixels, SharedString};
    use std::cell::RefCell;

    thread_local! {
        static TARGETS: RefCell<Vec<Target>> = const { RefCell::new(Vec::new()) };
        static PAINTED: RefCell<Vec<Target>> = const { RefCell::new(Vec::new()) };
        static DRAWN: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
        static NEXT_WINDOW: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
        static FOCUSED: std::cell::Cell<Option<(Bounds<Pixels>, Bounds<Pixels>)>> =
            const { std::cell::Cell::new(None) };
    }

    thread_local! {
        static REVEALS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        static ALL_REVEALS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    pub(crate) fn note_reveal() {
        REVEALS.set(REVEALS.get() + 1);
        ALL_REVEALS.set(ALL_REVEALS.get() + 1);
    }

    pub(crate) fn reveals() -> (usize, usize) {
        (
            REVEALS.with(std::cell::Cell::get),
            ALL_REVEALS.with(std::cell::Cell::get),
        )
    }

    type Caret = (Bounds<Pixels>, Bounds<Pixels>, Bounds<Pixels>);

    thread_local! {
        static CARET: std::cell::Cell<Option<Caret>> = const { std::cell::Cell::new(None) };
        static LANDED: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
    }

    /// The caret that has the keyboard, its field, and the part of the window that shows.
    pub(super) fn note_caret(caret: Caret) {
        CARET.set(Some(caret));
    }

    pub(crate) fn caret() -> Option<Caret> {
        CARET.get()
    }

    /// Who took the keyboard of a control that went away, when nobody named another one.
    pub(in crate::gui) fn note_landed(on: &'static str) {
        LANDED.set(Some(on));
    }

    pub(crate) fn take_landed() -> Option<&'static str> {
        LANDED.take()
    }

    pub(crate) fn names_at(bounds: Bounds<Pixels>) -> Vec<String> {
        TARGETS.with_borrow(|parts| {
            let here = parts.iter().filter(|part| part.bounds == bounds);
            here.map(|part| part.name.to_string()).collect()
        })
    }

    pub(crate) fn note_focused(bounds: Bounds<Pixels>, view: Bounds<Pixels>) {
        FOCUSED.set(Some((bounds, view)));
    }

    pub(crate) fn focused() -> Option<(Bounds<Pixels>, Bounds<Pixels>)> {
        FOCUSED.get()
    }

    pub(crate) fn window() -> u64 {
        NEXT_WINDOW.with(|next| {
            let window = next.get();
            next.set(window + 1);
            window
        })
    }

    fn record(
        name: SharedString,
        role: Option<gpui::Role>,
        bounds: Bounds<Pixels>,
        window: &mut gpui::Window,
        text: bool,
    ) {
        let mask = window.content_mask().bounds;
        let (bounds, view, store) = if text {
            let seen = bounds.intersect(&mask);
            if seen.is_empty() {
                return;
            }
            (seen, seen, &PAINTED)
        } else {
            (bounds, mask, &TARGETS)
        };
        window.with_global_id("splat-probe".into(), |path, _| {
            store.with_borrow_mut(|parts| {
                parts.push(Target {
                    name,
                    role,
                    bounds,
                    view,
                    path: path.clone(),
                    above: layout::surfaces(),
                })
            });
        });
    }

    pub(super) fn note_match(bounds: Bounds<Pixels>, window: &mut gpui::Window) {
        record("Current match".into(), None, bounds, window, false);
    }

    pub(super) fn note_selected(bounds: Bounds<Pixels>, window: &mut gpui::Window) {
        record("Selected words".into(), None, bounds, window, false);
    }

    pub(super) fn target(name: SharedString, role: Option<gpui::Role>) -> gpui::Canvas<()> {
        super::on_prepaint(move |bounds, window, _| record(name, role, bounds, window, false))
    }

    pub(super) fn control(
        id: gpui::ElementId,
        name: SharedString,
        role: gpui::Role,
    ) -> gpui::Canvas<()> {
        super::on_prepaint(move |bounds, window, _| {
            window.with_global_id(id, |_, window| {
                record(name, Some(role), bounds, window, false)
            });
        })
    }

    /// The controls before this surface lie below it, and the ones after it lie on it.
    pub(super) fn raised() -> gpui::Canvas<()> {
        super::on_prepaint(|at, window, _| layout::surface(at, window.content_mask().bounds))
    }

    pub(super) fn text(words: SharedString) -> gpui::Canvas<()> {
        let words = as_read(words);
        super::on_paint(move |bounds, window, _| record(words, None, bounds, window, true))
    }

    /// Drawn words as a test reads them. `kit::text` draws a label in capitals with a hair space
    /// between its letters. With them here, `shows_text("HIT POINTS")` could never be true, and a
    /// check that these words are gone could never fail. So all words that enter the probe come
    /// through here, and no test has to know of the hair spaces.
    fn as_read(words: SharedString) -> SharedString {
        super::text::untracked(words)
    }

    pub(super) fn cover() -> gpui::Canvas<()> {
        super::on_paint(|bounds, _, _| {
            PAINTED.with_borrow_mut(|parts| parts.retain(|part| !bounds.intersects(&part.bounds)))
        })
    }

    pub(crate) fn texts() -> Vec<(String, Bounds<Pixels>)> {
        PAINTED.with_borrow(|painted| {
            painted
                .iter()
                .map(|part| (part.name.to_string(), part.bounds))
                .collect()
        })
    }

    /// True for painted words and for the label of a button in view, which is a target and not a painted
    /// text. So a check that some words are gone cannot pass while a button still shows them.
    pub(crate) fn has_text(matches: impl Fn(&str) -> bool) -> bool {
        PAINTED.with_borrow(|parts| parts.iter().any(|part| matches(&part.name)))
            || TARGETS.with_borrow(|parts| {
                let shown = parts
                    .iter()
                    .filter(|part| part.bounds.intersects(&part.view));
                shown
                    .filter_map(|part| part.name.strip_prefix("label:"))
                    .any(&matches)
            })
    }

    pub(crate) fn unique_text(
        matches: impl Fn(&str, Bounds<Pixels>) -> bool,
    ) -> Option<(String, Bounds<Pixels>)> {
        PAINTED.with_borrow(|parts| {
            query::unique(parts, |part| matches(&part.name, part.bounds))
                .map(|part| (part.name.to_string(), part.bounds))
        })
    }

    pub(crate) fn text_bounds(matches: impl Fn(&str) -> bool) -> Option<Bounds<Pixels>> {
        PAINTED.with_borrow(|parts| {
            query::unique(parts, |part| matches(&part.name)).map(|part| part.bounds)
        })
    }

    #[derive(PartialEq, Debug)]
    struct Target {
        role: Option<gpui::Role>,
        path: gpui::GlobalElementId,
        name: SharedString,
        bounds: Bounds<Pixels>,
        view: Bounds<Pixels>,
        /// The count of raised surfaces that the frame drew before it.
        above: usize,
    }

    // Rotate the buffers instead of copying all the labels on every frame.
    thread_local! {
        pub(super) static REDRAW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        static LAST_TARGETS: RefCell<Vec<Target>> = const { RefCell::new(Vec::new()) };
        static LAST_PAINTED: RefCell<Vec<Target>> = const { RefCell::new(Vec::new()) };
    }

    pub(crate) fn layout_changed() -> bool {
        REDRAW.get()
            || REVEALS.get() > 0
            || TARGETS.with_borrow(|now| LAST_TARGETS.with_borrow(|last| now != last))
            || PAINTED.with_borrow(|now| LAST_PAINTED.with_borrow(|last| now != last))
    }

    pub(crate) fn clear(window: u64) {
        layout::clear();
        REDRAW.set(false);
        TARGETS.with(|now| LAST_TARGETS.with(|last| now.swap(last)));
        PAINTED.with(|now| LAST_PAINTED.with(|last| now.swap(last)));
        TARGETS.with_borrow_mut(Vec::clear);
        PAINTED.with_borrow_mut(Vec::clear);
        FOCUSED.set(None);
        CARET.set(None);
        REVEALS.set(0);
        DRAWN.set(Some(window));
    }

    pub(crate) fn drawn() -> Option<u64> {
        DRAWN.get()
    }

    pub(crate) fn has_target(name: &str) -> bool {
        TARGETS.with_borrow(|parts| parts.iter().any(|part| part.name.as_ref() == name))
    }

    pub(crate) fn find(name: &str) -> Option<Bounds<Pixels>> {
        find_in_view(name).map(|(bounds, _)| bounds)
    }

    pub(crate) fn find_in_view(name: &str) -> Option<(Bounds<Pixels>, Bounds<Pixels>)> {
        TARGETS.with_borrow(|parts| {
            query::unique(parts, |part| part.name.as_ref() == name)
                .map(|part| (part.bounds, part.view))
        })
    }

    pub(crate) fn seen(name: &str) -> Vec<(Bounds<Pixels>, Bounds<Pixels>)> {
        TARGETS.with_borrow(|parts| {
            let named = parts.iter().filter(|part| part.name.as_ref() == name);
            named.map(|part| (part.bounds, part.view)).collect()
        })
    }

    pub(crate) fn whole_targets(prefix: &str, window: Bounds<Pixels>) -> usize {
        whole_targets_where(prefix, window, |_| true)
    }

    pub(crate) fn whole_targets_where(
        prefix: &str,
        window: Bounds<Pixels>,
        visible: impl Fn(Bounds<Pixels>) -> bool,
    ) -> usize {
        TARGETS.with_borrow(|targets| {
            targets
                .iter()
                .filter(|target| {
                    target.name.starts_with(prefix)
                        && layout::unclipped(target.bounds, target.view.intersect(&window))
                        && visible(target.bounds)
                })
                .count()
        })
    }

    pub(crate) fn for_each_target(mut visit: impl FnMut(&str, Bounds<Pixels>)) {
        TARGETS.with_borrow(|targets| {
            for target in targets {
                visit(&target.name, target.bounds);
            }
        });
    }

    pub(crate) fn find_all(name: &str) -> Vec<Bounds<Pixels>> {
        TARGETS.with_borrow(|targets| {
            targets
                .iter()
                .filter(|target| target.name.as_ref() == name)
                .map(|target| target.bounds)
                .collect()
        })
    }

    pub(crate) fn unique_name(mut matches: impl FnMut(&str) -> bool) -> Option<String> {
        TARGETS.with_borrow(|parts| {
            query::unique(parts, |part| matches(&part.name)).map(|part| part.name.to_string())
        })
    }

    pub(crate) fn names() -> Vec<String> {
        TARGETS.with_borrow(|targets| {
            targets
                .iter()
                .map(|target| target.name.to_string())
                .collect()
        })
    }
}
