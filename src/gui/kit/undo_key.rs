//! Ctrl+Z for an object's Undo: the key presses the newest kept result's Undo that is drawn now
//! where the keyboard is, as a press on that line's Undo does.
//!
//! **One owner.** A kept line (`kit::messages`) tells this part, as it paints, where its Undo is,
//! its result's order and its press; a `kit::Pane` tells it where the pane is. [`target`] is the
//! one function that picks the line, for the key ([`key_down`]) and for the line that shows the
//! key ([`shows_key`]). A page adds no key handler: it gets the key by drawing its results with
//! `kit::messages`, and a line that is not painted cannot be pressed.
//!
//! **Where the keyboard is** ([`Keyboard`]):
//! - a text field or a note editor: the field's own Ctrl+Z (its edit history), never a result;
//! - a menu, a dialog or another raised layer: nothing;
//! - a control inside a `kit::Pane`: that pane's lines only, never another pane's;
//! - the page itself (no control has the keyboard), or a control of the page outside every pane:
//!   the page's lines;
//! - anywhere else (the rail, a side panel outside its panes): nothing;
//! - a place whose page keeps Ctrl+Z for itself (the run's one Undo while it runs, `owned`):
//!   nothing, so one press never acts twice.
//!
//! The lines and panes are kept per window, by its handle, and each frame paints them again
//! ([`begin_frame`]). The search runs on the key press, over the lines painted in the last frame
//! (a footer's few results), and once per frame for the key's label: nothing grows with the
//! campaign.
use crate::design::ResultOrder;
use gpui::{
    AnyWindowHandle, App, Bounds, FocusHandle, IntoElement, KeyContext, Pixels, SharedString,
    Styled, Window,
};
use std::collections::HashMap;
use std::rc::Rc;

/// The key, as a line that it presses shows it.
pub const KEY: &str = "Ctrl+Z";

/// The key context of every `kit::Pane`, with its id under [`PANE_ID`].
const PANE: &str = "SplatPane";
const PANE_ID: &str = "pane";

/// The press of one line's Undo: what a click on its button does.
pub(super) type Press = Rc<dyn Fn(&mut Window, &mut App)>;

/// One painted kept line with an Undo.
struct Line {
    order: ResultOrder,
    /// Where its line was painted.
    at: Bounds<Pixels>,
    /// Its press; `None` while its Undo waits (the button says why).
    press: Option<Press>,
}

/// What one window painted in its last frame.
#[derive(Default)]
struct Drawn {
    lines: Vec<Line>,
    panes: Vec<(SharedString, Bounds<Pixels>)>,
    /// Whether the page shown keeps Ctrl+Z for itself (`begin_frame`).
    owned: bool,
    /// The line whose Undo shows the key (`shows_key`), as the last paint chose it (`end_frame`).
    labelled: Option<ResultOrder>,
    /// Whether the window has a drawn frame: before it, where the keyboard is cannot be asked.
    rendered: bool,
}

#[derive(Default)]
struct Windows(HashMap<AnyWindowHandle, Drawn>);

impl gpui::Global for Windows {}

fn drawn<R>(window: &Window, cx: &mut App, act: impl FnOnce(&mut Drawn) -> R) -> R {
    let handle = window.window_handle();
    act(cx.default_global::<Windows>().0.entry(handle).or_default())
}

/// Where the keyboard is, for Ctrl+Z.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Keyboard {
    /// A text field: its own history.
    Field,
    /// A menu, a dialog or another raised layer is open.
    Layer,
    /// The page shown keeps the key (`owned`).
    Owned,
    /// A control in the pane with this id.
    Pane(SharedString),
    /// The page, outside every pane.
    Page,
    /// Somewhere no result is pressed (the rail).
    Elsewhere,
}

fn keyboard(page: &FocusHandle, owned: bool, window: &Window, cx: &mut App) -> Keyboard {
    if super::menu::any_open(cx)
        || super::dialog::any_open(cx)
        || super::find::layer_drawn(window, cx)
    {
        return Keyboard::Layer;
    }
    let stack = window.context_stack();
    if super::field::typing(window) || stack.iter().any(|context| context.contains("Input")) {
        return Keyboard::Field;
    }
    if owned && stack.iter().any(|context| context.contains(OWNER)) {
        return Keyboard::Owned;
    }
    let pane = stack
        .iter()
        .rev()
        .find(|context| context.contains(PANE))
        .and_then(|context| context.get(PANE_ID).cloned());
    match pane {
        Some(pane) => Keyboard::Pane(pane),
        None if page.contains_focused(window, cx) => Keyboard::Page,
        None => Keyboard::Elsewhere,
    }
}

/// The key context of the page that keeps Ctrl+Z while `owned` (the run's page, `RunPage`).
pub const OWNER: &str = "RunPage";

fn area(at: &Bounds<Pixels>) -> f32 {
    f32::from(at.size.width) * f32::from(at.size.height)
}

/// The line Ctrl+Z presses: the newest of those painted where the keyboard is. A line is in the
/// smallest pane that holds its centre; on the page, any painted line of the page.
fn target(drawn: &Drawn, keyboard: &Keyboard, page: Option<Bounds<Pixels>>) -> Option<usize> {
    let pane_of = |line: &Line| {
        let centre = line.at.center();
        drawn
            .panes
            .iter()
            .filter(|(_, at)| at.contains(&centre))
            .min_by(|(_, a), (_, b)| area(a).total_cmp(&area(b)))
            .map(|(id, _)| id)
    };
    let here = |line: &Line| match keyboard {
        Keyboard::Pane(pane) => pane_of(line) == Some(pane),
        Keyboard::Page => page.is_some_and(|page| page.contains(&line.at.center())),
        Keyboard::Field | Keyboard::Layer | Keyboard::Owned | Keyboard::Elsewhere => false,
    };
    drawn
        .lines
        .iter()
        .enumerate()
        .filter(|(_, line)| here(line))
        .max_by_key(|(_, line)| line.order)
        .map(|(at, _)| at)
}

/// The line Ctrl+Z presses now, by its index in the last paint's lines. With no line painted it
/// asks nothing.
fn chosen(page: &FocusHandle, window: &Window, cx: &mut App) -> Option<usize> {
    let (owned, empty) = drawn(window, cx, |drawn| {
        (drawn.owned, drawn.lines.is_empty() || !drawn.rendered)
    });
    if empty {
        return None;
    }
    let keyboard = keyboard(page, owned, window, cx);
    let region = super::find::page_bounds(window, cx);
    drawn(window, cx, |drawn| target(drawn, &keyboard, region))
}

/// The window starts a frame (its root calls this as it renders, before any page draws): the
/// last frame's lines and panes go. `owned`: the page shown keeps Ctrl+Z for itself now (the
/// run while it runs).
pub fn begin_frame(owned: bool, window: &Window, cx: &mut App) {
    drawn(window, cx, |drawn| {
        drawn.owned = owned;
        drawn.lines.clear();
        drawn.panes.clear();
    });
}

/// The window's last paint (its root's last child), when every line, pane, layer and open menu
/// of the frame is known: it chooses the line that shows the key. When that is another line than
/// the one this frame showed it on, one more frame shows it there; that frame chooses from the
/// same lines, so it asks for no other.
pub fn end_frame(page: FocusHandle) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        move |_, _, window, cx| {
            let order = chosen(&page, window, cx)
                .map(|at| drawn(window, cx, |drawn| drawn.lines[at].order));
            let moved = drawn(window, cx, |drawn| {
                // The first frame cannot ask where the keyboard is: the next one chooses.
                let first = !drawn.rendered && !drawn.lines.is_empty();
                let moved = drawn.labelled != order || first;
                drawn.labelled = order;
                drawn.rendered = true;
                moved
            });
            if moved {
                // A refresh while drawing is lost: ask for it in the next frame's turn.
                window.on_next_frame(|window, _| window.refresh());
            }
        },
    )
    .absolute()
    .size_0()
}

/// Whether the kept line of `order` shows the key in this frame.
pub(crate) fn shows_key(order: Option<ResultOrder>, window: &Window, cx: &App) -> bool {
    let labelled = cx
        .try_global::<Windows>()
        .and_then(|windows| windows.0.get(&window.window_handle()))
        .and_then(|drawn| drawn.labelled);
    order.is_some_and(|order| labelled == Some(order))
}

/// Tell the window where a kept line with an Undo was painted (`kit::messages`, over its
/// `kit::Message`), at each paint. A line out of view (scrolled away, clipped) is
/// not told, so the key never presses it.
pub(super) fn register(order: ResultOrder, press: Option<Press>) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        move |at, _, window, cx| {
            if !window.content_mask().bounds.intersects(&at) {
                return;
            }
            let press = press.clone();
            drawn(window, cx, |drawn| {
                drawn.lines.push(Line { order, at, press })
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// A pane's key context: the keyboard in it presses only its own lines.
pub(super) fn pane_context(id: &gpui::ElementId) -> KeyContext {
    let mut context = KeyContext::default();
    context.add(PANE);
    context.set(PANE_ID, id.to_string());
    context
}

/// Tell the window where the pane of `id` was painted, over its parent's bounds.
pub(super) fn register_pane(id: &gpui::ElementId) -> impl IntoElement {
    let id = SharedString::from(id.to_string());
    gpui::canvas(
        |_, _, _| {},
        move |at, _, window, cx| {
            let id = id.clone();
            drawn(window, cx, |drawn| drawn.panes.push((id, at)));
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Ctrl+Z (no Shift, no Alt) that nothing on the keyboard's path took: the newest Undo where the
/// keyboard is, pressed as its button is. True when a line took the key (a waiting Undo takes it
/// and does nothing, as its button does).
pub fn key_down(
    event: &gpui::KeyDownEvent,
    page: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let keys = &event.keystroke;
    if keys.key != "z" || !keys.modifiers.control || keys.modifiers.shift || keys.modifiers.alt {
        return false;
    }
    let Some(at) = chosen(page, window, cx) else {
        return false;
    };
    let press = drawn(window, cx, |drawn| drawn.lines[at].press.clone());
    if let Some(press) = press {
        press(window, cx);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px, size};

    fn line(order: u64, x: f32) -> Line {
        Line {
            order: ResultOrder::numbered(order),
            at: Bounds::new(point(px(x), px(10.0)), size(px(20.0), px(20.0))),
            press: None,
        }
    }

    fn at(x: f32, width: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(0.0)), size(px(width), px(100.0)))
    }

    /// The keyboard's pane gets its own newest line, never a newer one of another pane; the page
    /// gets its newest; a field, a layer and the run's own key get none.
    #[test]
    fn the_key_presses_the_newest_line_where_the_keyboard_is() {
        let drawn = Drawn {
            // A (order 1) and A2 (order 3) in the list, B (order 2) in the detail, newest of all
            // C (order 4) in a pane inside the detail.
            lines: vec![line(1, 10.0), line(2, 210.0), line(3, 40.0), line(4, 260.0)],
            panes: vec![
                ("list".into(), at(0.0, 200.0)),
                ("detail".into(), at(200.0, 200.0)),
                ("inner".into(), at(250.0, 50.0)),
            ],
            owned: false,
            labelled: None,
            rendered: true,
        };
        let page = Some(at(0.0, 400.0));
        let order =
            |keyboard: Keyboard| target(&drawn, &keyboard, page).map(|at| drawn.lines[at].order);
        assert_eq!(
            order(Keyboard::Pane("list".into())),
            Some(ResultOrder::numbered(3))
        );
        assert_eq!(
            order(Keyboard::Pane("detail".into())),
            Some(ResultOrder::numbered(2))
        );
        assert_eq!(
            order(Keyboard::Pane("inner".into())),
            Some(ResultOrder::numbered(4))
        );
        assert_eq!(order(Keyboard::Pane("other".into())), None);
        assert_eq!(order(Keyboard::Page), Some(ResultOrder::numbered(4)));
        for keyboard in [
            Keyboard::Field,
            Keyboard::Layer,
            Keyboard::Owned,
            Keyboard::Elsewhere,
        ] {
            assert_eq!(order(keyboard), None);
        }
    }
}
