//! Splat's shared GPUI parts. Pages build only from these and from `gpui` layout (`div`, flex,
//! gaps from `theme`), never from `gpui_component` directly: each part here wraps it in Splat's
//! tokens and rules (`docs/design-system.md`).
//!
//! One file per part. A page agent that needs a new part adds a new file here and a line below.
//! See `docs/design-system.md` (Widgets, The kit) for each part and when to use it.
//!
//! Every interactive part takes a stable element id (`impl Into<ElementId>`) and its words; its
//! click handler is `Fn(&ClickEvent, &mut Window, &mut App)`, which `cx.listener` makes from a
//! root method. Parts that keep GPUI state of their own (a text field's input, an open menu) keep
//! it with `window.use_keyed_state` under their id, so the caller holds only its own data.

/// Simple builder methods always set their own field. A bare name enables a flag.
/// `text` stores optional words, and `reason` accepts or clears a reason.
/// Keep methods that change more than one field on the control itself.
macro_rules! properties {
    (@set [$(#[$doc:meta])*] $name:ident) => {
        $(#[$doc])*
        pub fn $name(mut self) -> Self {
            self.$name = true;
            self
        }
    };
    (@set [$(#[$doc:meta])*] $name:ident(text)) => {
        $(#[$doc])*
        pub fn $name(mut self, words: impl Into<gpui::SharedString>) -> Self {
            self.$name = Some(words.into());
            self
        }
    };
    (@set [$(#[$doc:meta])*] $name:ident(reason)) => {
        $(#[$doc])*
        pub fn $name(mut self, reason: Option<impl Into<gpui::SharedString>>) -> Self {
            self.$name = reason.map(Into::into);
            self
        }
    };
    (@set [$(#[$doc:meta])*] $name:ident($ty:ty)) => {
        $(#[$doc])*
        pub fn $name(mut self, value: $ty) -> Self {
            self.$name = value;
            self
        }
    };
    ($($(#[$doc:meta])* $name:ident $(($($arg:tt)+))?,)+) => {
        $(
            properties!(@set [$(#[$doc])*] $name $(($($arg)+))?);
        )+
    };
}

/// Register a kit callback that receives its event data, then the window and app.
macro_rules! event_handler {
    ($(#[$doc:meta])* $name:ident($($arg:ty),*)) => {
        $(#[$doc])*
        pub fn $name(
            mut self,
            handler: impl Fn($($arg,)* &mut gpui::Window, &mut gpui::App) + 'static,
        ) -> Self {
            self.$name = Some(std::rc::Rc::new(handler));
            self
        }
    };
}

pub(crate) use event_handler;

pub mod action_tile;
pub mod acts;
pub mod button;
pub mod checkbox;
pub mod comparison;
mod copied;
pub use copied::Copied;
pub mod creature_filter;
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
pub mod messages;
pub mod nav;
pub mod note_editor;
pub(crate) mod note_outline;
pub mod npc_card;
pub mod outcome;
mod pager;
pub use pager::Pager;
pub mod pane_step;
pub mod panes;
pub mod picker;
pub mod portrait;
pub mod quiet_section;
pub mod reveal;
pub(crate) mod rich_paste;
pub mod roll_link;
pub mod save_row;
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
pub mod undo_key;
pub mod value_block;
pub mod virtual_list;
pub mod world_type;

pub use acts::{SaveBar, acts};
pub use button::{Button, IconButton};
pub use checkbox::{Checkbox, Switch};
pub use comparison::DraftComparison;
pub use creature_filter::FilterBar;
pub use dialog::Dialog;
pub use edge::EdgeColumn;
pub use empty::empty_state;
pub use field::{EditorHandle, TextEditor, TextField, field, help};
pub use file::OpenFile;
pub use find::{FindBar, FindHandle};
pub use fold::FoldHeading;
pub use key_list::{
    KeptIndex, KeyList, Keys, ROW_KEYS, RowAction, RowCommand, RowGesture, RowIds, RowIndex,
};
pub use key_table::{Chord, Held, KeyRow};
pub use link::{Link, link};
pub use list::{Listed, Row, selected_look, selected_mark, two_line_row, unsaved_mark};
pub use list_input::{ListCommand, ListCursor, ListEffect};
pub use list_place::{ListPlace, ListPlaces, PlaceKey, RowKey, kept_column};
pub(crate) use markdown::TileProse;
pub use markdown::{Markdown, markdown};
pub use menu::{Dropdown, LayerMenu, MenuButton, MenuItem, Popover, StatusMenu, raised};
pub use nav::{NavItem, NavToggle};
pub use note_editor::{
    Attached, EditAnswer, LinkSource, Made, MadeFile, MadeKind, NewImage, NewNote, NoteEditor,
    NoteHandle, NoteKey, NoteLink, NoteLinks, NoteRead,
};
pub use outcome::{Message, Tone};
pub use panes::{FormLayout, ListDetail, ListSize, Pane};
pub use picker::{Answer, Pick, Picker, PickerRow, PickerSource};
pub use portrait::portrait;
pub use quiet_section::QuietSection;
pub use roll_link::RollNumber;
pub use save_row::{APPLIES_AT_ONCE, SaveRow};
pub use scroll::scroll_column;
pub use section::Section;
pub use status::{Status, manual_save_row, searching, status, status_link};
pub use stepper::Stepper;
pub use tabs::Segmented;
pub use text::{
    Heading, body_text, gap, group_heading, heading, icon, label, marked, rule, ruled_heading,
    secondary_text, text,
};
pub use title::{page_header, page_header_with};
pub use tooltip::WithTooltip;
pub use undo_key::{Undo, UndoScope};
pub use value_block::{HeadingNote, HeadingRow, ValueBlock};
pub use virtual_list::{measured_column, placed_rows, uniform_column};

use gpui::{ParentElement, SharedString, Styled};

pub use gpui_base::{h_flex, v_flex};

/// A horizontal flex container with the default cross-axis alignment.
pub fn flex_row() -> gpui::Div {
    gpui::div().flex().flex_row()
}

/// A horizontal row that wraps and centers the items on each line.
pub fn wrapping_row() -> gpui::Div {
    flex_row().flex_wrap().items_center()
}

/// Request a redraw after layout. The harness can draw the new layout
/// without firing unrelated display callbacks or advancing the clock.
pub(crate) fn refresh_next_frame(window: &gpui::Window) {
    #[cfg(test)]
    probe::REDRAW.set(true);
    window.on_next_frame(|window, _| window.refresh());
}

/// An overlay that measures its parent during layout without taking up space of its own.
pub(crate) fn on_prepaint(
    observe: impl FnOnce(gpui::Bounds<gpui::Pixels>, &mut gpui::Window, &mut gpui::App) + 'static,
) -> gpui::Canvas<()> {
    covering_canvas(gpui::canvas(observe, |_, _, _, _| {}))
}

/// An overlay for drawing or registering input over its parent during paint.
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

/// Stop a press in a control before the surrounding row starts its own click.
/// A release outside the control then activates neither one.
pub(crate) fn row_control<E: gpui::InteractiveElement>(element: E) -> E {
    element.on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// A click handler as the kit takes it.
pub type OnClick = std::rc::Rc<dyn Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App)>;

/// A click that updates a view and requests a new frame.
pub fn clicked<V: 'static>(
    cx: &gpui::Context<V>,
    change: impl Fn(&mut V) + 'static,
) -> impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static {
    on_edit(cx, move |view, _| change(view))
}

/// Apply the value from a control to the view, then request a new frame.
pub fn on_edit<V: 'static, E: ?Sized>(
    cx: &gpui::Context<V>,
    change: impl Fn(&mut V, &E) + 'static,
) -> impl Fn(&E, &mut gpui::Window, &mut gpui::App) + 'static {
    cx.listener(move |view, event, _, cx| {
        change(view, event);
        cx.notify();
    })
}

/// Change the view and request a new frame for an action with no value.
pub fn on_act<V: 'static>(
    cx: &gpui::Context<V>,
    change: impl Fn(&mut V) + 'static,
) -> impl Fn(&mut gpui::Window, &mut gpui::App) + 'static {
    on_window_act(cx, move |view, _, cx| {
        change(view);
        cx.notify();
    })
}

/// Use when a key needs the window or might do nothing. The handler decides
/// whether to request a frame. For an unconditional edit, use [`on_act`].
pub fn on_window_act<V: 'static>(
    cx: &gpui::Context<V>,
    act: impl Fn(&mut V, &mut gpui::Window, &mut gpui::Context<V>) + 'static,
) -> impl Fn(&mut gpui::Window, &mut gpui::App) + 'static {
    let listener = cx.listener(move |view, _: &(), window, cx| act(view, window, cx));
    move |window, cx| listener(&(), window, cx)
}

/// A handler with no event (Escape in a dialog, Enter in a field).
pub type OnAct = std::rc::Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>;

/// A drop-down passes the chosen value. Fixed, positional segments use their index.
pub type OnSelect<K> = std::rc::Rc<dyn Fn(&K, &mut gpui::Window, &mut gpui::App)>;
pub type OnIndex = OnSelect<usize>;

/// Give a control its role and label in the app. Tests can find it by that same label.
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

/// A test-only name for bounds and clicks, such as an id or a second name for one control.
/// Use `named_target` for the control's accessible name.
pub fn target<E: ParentElement>(element: E, test_name: impl Into<SharedString>) -> E {
    target_as(element, test_name, None)
}

#[allow(unused_variables)]
fn target_as<E: ParentElement>(
    element: E,
    name: impl Into<SharedString>,
    role: Option<gpui::Role>,
) -> E {
    #[cfg(test)]
    let element = element.child(probe::Mark::Target(name.into(), role));
    element
}

/// An element that opens a panel or a section: its expanded state for assistive technology and,
/// for tests, the same state as the target `<name> (open)`.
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

/// Tests only: note that `element` lays out `words`, so a test can check that they are laid out
/// in view (`harness::Shell::texts`): recorded in the paint pass, only the part inside the clip
/// of every scroll view and pane around it, and not under a later dialog's backdrop
/// (`covered`). It proves layout in view, not ink: a check that the DM can see the words also
/// reads the pixels (`Shell::screenshot`). Each caller adds the text child itself and calls this
/// under `#[cfg(test)]`, so a normal build has no probe child and no copy.
#[cfg(test)]
pub(crate) fn shown_text<E: ParentElement>(element: E, words: &str) -> E {
    element.child(probe::Mark::Text(words.to_owned().into()))
}

/// Tests only: mark `element` (a dialog's backdrop) as a layer that covers what was painted
/// before it, for `shown_text`'s records. Its caller calls it under `#[cfg(test)]`.
#[cfg(test)]
pub(crate) fn covered<E: ParentElement>(element: E) -> E {
    element.child(probe::Mark::Cover)
}

/// A window closed: what each part kept for it (layers, rows of tabs, panes, targets, Undo keys,
/// focus) goes. The one place for it: GPUI runs it for every close (`gui::init`).
pub fn window_closed(id: gpui::WindowId, cx: &mut gpui::App) {
    layer::forget(id, cx);
    tabs::forget(id, cx);
    pane_step::forget(id, cx);
    find::forget(id, cx);
    undo_key::forget(id, cx);
    focus::forget(id, cx);
}

/// The parts that still keep something for the window `id`: for tests.
#[cfg(test)]
pub(crate) fn kept_for(id: gpui::WindowId, cx: &gpui::App) -> Vec<&'static str> {
    [
        ("layer", layer::keeps(id, cx)),
        ("tabs", tabs::keeps(id, cx)),
        ("pane_step", pane_step::keeps(id, cx)),
        ("find", find::keeps(id, cx)),
        ("undo_key", undo_key::keeps(id, cx)),
        ("focus", focus::keeps(id, cx)),
    ]
    .into_iter()
    .filter_map(|(part, keeps)| keeps.then_some(part))
    .collect()
}

/// The harness's record of named targets and where they were last laid out.
#[cfg(test)]
pub(crate) mod probe {
    pub(crate) mod layout;
    mod query;
    pub(crate) use query::Query;

    use gpui::{Bounds, Pixels, SharedString};
    use std::cell::RefCell;

    thread_local! {
        /// The targets of the last frame, in paint order. One thread per test (each test's app
        /// runs on its own thread), so no test sees another's targets.
        static TARGETS: RefCell<Vec<Target>> = const { RefCell::new(Vec::new()) };
        /// Visible text and its clipped bounds in paint order.
        static PAINTED: RefCell<Vec<Target>> = const { RefCell::new(Vec::new()) };
        /// The window that drew the last frame, by its number on this thread (`window`). A test
        /// may hold two windows on its thread, each in its own app, where both have the same
        /// `WindowId`; a shell that reads the records first draws its own window when another
        /// drew last (`Shell::own_frame`), so it never reads the other window's targets.
        static DRAWN: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
        /// The number of the next window on this thread.
        static NEXT_WINDOW: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
        /// The control with the keyboard in the last frame (`focus::tab_stop`): its bounds and
        /// the part of the window it can be seen in.
        static FOCUSED: std::cell::Cell<Option<(Bounds<Pixels>, Bounds<Pixels>)>> =
            const { std::cell::Cell::new(None) };
    }

    thread_local! {
        /// The reveals built in the last frame (`focus::tab_stop`): one in the frame a key moves
        /// the keyboard, none in a frame where it stayed.
        static REVEALS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        /// The reveals built on this thread since it began, over every frame.
        static ALL_REVEALS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        /// The scroll moves made for asks in the last frame (`scroll::show`), and the most in
        /// one frame since `most_scroll_moves` last read it.
        static MOVES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        static MOST_MOVES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// Count a scroll's move for an ask (`scroll::show`).
    pub(crate) fn note_scroll_move() {
        let moves = MOVES.with(|moves| {
            moves.set(moves.get() + 1);
            moves.get()
        });
        MOST_MOVES.with(|most| most.set(most.get().max(moves)));
    }

    /// The most moves for asks in one frame since the last call: one resolve per frame.
    pub(crate) fn most_scroll_moves() -> usize {
        MOST_MOVES.with(|most| most.replace(0))
    }

    /// Count a reveal built in this frame (`focus::tab_stop`).
    pub(crate) fn note_reveal() {
        REVEALS.with(|count| count.set(count.get() + 1));
        ALL_REVEALS.with(|count| count.set(count.get() + 1));
    }

    /// The reveals built in the last frame, and on this thread over every frame.
    pub(crate) fn reveals() -> (usize, usize) {
        (
            REVEALS.with(std::cell::Cell::get),
            ALL_REVEALS.with(std::cell::Cell::get),
        )
    }

    /// Note the control with the keyboard (`focus::tab_stop`), as it is laid out.
    pub(crate) fn note_focused(bounds: Bounds<Pixels>, view: Bounds<Pixels>) {
        FOCUSED.with(|focused| focused.set(Some((bounds, view))));
    }

    /// The control with the keyboard in the last frame, and the part of the window it can be
    /// seen in; `None` when no Tab stop of `focus::tab_stop` has it.
    pub(crate) fn focused() -> Option<(Bounds<Pixels>, Bounds<Pixels>)> {
        FOCUSED.with(std::cell::Cell::get)
    }

    /// A number for a new window's root, its own on this thread.
    pub(crate) fn window() -> u64 {
        NEXT_WINDOW.with(|next| {
            let window = next.get();
            next.set(window + 1);
            window
        })
    }

    /// An invisible child filling the parent's inner bounds. A probe needs
    /// only its name, without a canvas's boxed callbacks or retained style.
    pub(super) enum Mark {
        Target(SharedString, Option<gpui::Role>),
        Text(SharedString),
        Cover,
    }

    impl gpui::Element for Mark {
        type RequestLayoutState = ();
        type PrepaintState = ();

        fn id(&self) -> Option<gpui::ElementId> {
            Some("splat-probe".into())
        }
        fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
            None
        }

        fn request_layout(
            &mut self,
            _: Option<&gpui::GlobalElementId>,
            _: Option<&gpui::InspectorElementId>,
            window: &mut gpui::Window,
            cx: &mut gpui::App,
        ) -> (gpui::LayoutId, ()) {
            let mut style = gpui::Style {
                position: gpui::Position::Absolute,
                ..Default::default()
            };
            style.inset.top = gpui::px(0.).into();
            style.inset.left = gpui::px(0.).into();
            style.size.width = gpui::relative(1.).into();
            style.size.height = gpui::relative(1.).into();
            (window.request_layout(style, [], cx), ())
        }

        fn prepaint(
            &mut self,
            id: Option<&gpui::GlobalElementId>,
            _: Option<&gpui::InspectorElementId>,
            bounds: Bounds<Pixels>,
            _: &mut (),
            window: &mut gpui::Window,
            _: &mut gpui::App,
        ) {
            if let Self::Target(name, role) = self {
                let view = window.content_mask().bounds;
                TARGETS.with_borrow_mut(|targets| {
                    targets.push(Target {
                        role: *role,
                        path: id.unwrap().clone(),
                        name: name.clone(),
                        bounds,
                        view,
                    })
                });
            }
        }

        fn paint(
            &mut self,
            id: Option<&gpui::GlobalElementId>,
            _: Option<&gpui::InspectorElementId>,
            bounds: Bounds<Pixels>,
            _: &mut (),
            _: &mut (),
            window: &mut gpui::Window,
            _: &mut gpui::App,
        ) {
            match self {
                Self::Target(..) => (),
                Self::Text(words) => {
                    let seen = bounds.intersect(&window.content_mask().bounds);
                    if seen.size.width > gpui::px(0.0) && seen.size.height > gpui::px(0.0) {
                        PAINTED.with_borrow_mut(|painted| {
                            painted.push(Target {
                                name: words.clone(),
                                path: id.unwrap().clone(),
                                role: None,
                                bounds: seen,
                                view: seen,
                            })
                        });
                    }
                }
                // A cover hides only earlier text. Leave later text alone.
                Self::Cover => PAINTED.with_borrow_mut(|painted| {
                    painted.retain(|part| !bounds.intersects(&part.bounds))
                }),
            }
        }
    }

    /// The text the last frame painted where it is seen: inside its clip and under no later
    /// cover. In paint order, with the seen part of its bounds.
    pub(crate) fn texts() -> Vec<(String, Bounds<Pixels>)> {
        PAINTED.with_borrow(|painted| {
            painted
                .iter()
                .map(|part| (part.name.to_string(), part.bounds))
                .collect()
        })
    }

    pub(crate) fn has_text(matches: impl Fn(&str) -> bool) -> bool {
        PAINTED.with_borrow(|parts| parts.iter().any(|part| matches(&part.name)))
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

    /// A target of the last frame: its name, where it was laid out, and the part of the window
    /// its scroll views and clips let the DM see (its content mask).
    #[derive(PartialEq)]
    struct Target {
        role: Option<gpui::Role>,
        path: gpui::GlobalElementId,
        name: SharedString,
        bounds: Bounds<Pixels>,
        view: Bounds<Pixels>,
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
            || MOVES.get() > 0
            || TARGETS.with_borrow(|now| LAST_TARGETS.with_borrow(|last| now != last))
            || PAINTED.with_borrow(|now| LAST_PAINTED.with_borrow(|last| now != last))
    }

    /// Forget the last frame's targets: `window` draws a frame now (the root does this as each
    /// frame starts).
    pub(crate) fn clear(window: u64) {
        layout::clear();
        REDRAW.set(false);
        TARGETS.with(|now| LAST_TARGETS.with(|last| now.swap(last)));
        PAINTED.with(|now| LAST_PAINTED.with(|last| now.swap(last)));
        TARGETS.with_borrow_mut(Vec::clear);
        PAINTED.with_borrow_mut(Vec::clear);
        FOCUSED.with(|focused| focused.set(None));
        REVEALS.with(|count| count.set(0));
        MOVES.with(|moves| moves.set(0));
        DRAWN.with(|drawn| drawn.set(Some(window)));
    }

    /// The window whose frame the records are of.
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

    /// Visit each target in paint order, including repeated names in the same pane.
    pub(crate) fn for_each_target(mut visit: impl FnMut(&str, Bounds<Pixels>)) {
        TARGETS.with_borrow(|targets| {
            for target in targets {
                visit(&target.name, target.bounds);
            }
        });
    }

    /// Every target laid out under `name` in the last frame, in paint order (one name in two
    /// panes: World's reader and Lookup's).
    pub(crate) fn find_all(name: &str) -> Vec<Bounds<Pixels>> {
        TARGETS.with(|targets| {
            targets
                .borrow()
                .iter()
                .filter(|target| target.name.as_ref() == name)
                .map(|target| target.bounds)
                .collect()
        })
    }

    /// A partial label still has to identify one target.
    pub(crate) fn unique_name(mut matches: impl FnMut(&str) -> bool) -> Option<String> {
        TARGETS.with_borrow(|parts| {
            query::unique(parts, |part| matches(&part.name)).map(|part| part.name.to_string())
        })
    }

    /// Every name laid out in the last frame (for a test's failure message).
    pub(crate) fn names() -> Vec<String> {
        TARGETS.with(|targets| {
            targets
                .borrow()
                .iter()
                .map(|target| target.name.to_string())
                .collect()
        })
    }
}
