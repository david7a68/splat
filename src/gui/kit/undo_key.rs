use super::Button;
use crate::design::ResultOrder;
use gpui::{
    App, Bounds, ElementId, FocusHandle, InteractiveElement, IntoElement, KeyContext,
    ParentElement, Pixels, RenderOnce, SharedString, Styled, Window,
};
use std::rc::Rc;

pub const KEY: &str = "Ctrl+Z";

const SCOPE_ID: &str = "undo-scope";
const CLAIM: &str = "UndoClaimed";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UndoScope(SharedString);

impl UndoScope {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self(id.into().to_string().into())
    }

    pub fn name(&self) -> &SharedString {
        &self.0
    }

    pub fn surface<E: InteractiveElement + ParentElement + Styled>(&self, surface: E) -> E {
        self.surface_in(surface, "")
    }

    pub(crate) fn column(&self) -> gpui::Div {
        self.surface(super::v_flex())
    }

    pub fn surface_in<E: InteractiveElement + ParentElement + Styled>(
        &self,
        surface: E,
        own: &str,
    ) -> E {
        let mut context = KeyContext::default();
        context.set(SCOPE_ID, self.0.clone());
        context.extend(&KeyContext::parse(own).unwrap_or_default());
        let scope = self.clone();
        let region = super::on_paint(move |at, window, cx| {
            drawn(window, cx, |drawn| drawn.regions.push((scope, at)));
        });
        surface.key_context(context).relative().child(region)
    }
}

pub type Press = Rc<dyn Fn(&mut Window, &mut App)>;

struct Line {
    id: ElementId,
    scope: UndoScope,
    order: Option<ResultOrder>,
    press: Option<Press>,
}

#[derive(Default)]
pub(super) struct Drawn {
    lines: Vec<Line>,
    regions: Vec<(UndoScope, Bounds<Pixels>)>,
    /// The Undo that shows the key. `None` before the first frame ends.
    labelled: Option<Option<ElementId>>,
    pressed: Option<UndoScope>,
    held: bool,
}

fn drawn<R>(window: &Window, cx: &mut App, act: impl FnOnce(&mut Drawn) -> R) -> R {
    act(&mut super::layer::of(window, cx).undo)
}

pub(super) fn layer_open(window: &Window, cx: &mut App) -> bool {
    super::menu::any_open(window, cx)
        || super::dialog::any_open(window, cx)
        || super::find::layer_drawn(window, cx)
}

/// The scope whose Undo the key presses: none in a field, in a layer without a scope, and
/// where a part claims the key.
fn keyboard(page: &FocusHandle, window: &Window, cx: &mut App) -> Option<UndoScope> {
    let stack = window.context_stack();
    let has = |name| stack.iter().any(|context| context.contains(name));
    if super::dialog::any_open(window, cx)
        || super::field::typing(window)
        || super::find::bar_has_keyboard(window)
        || has("Input")
        || has(CLAIM)
    {
        return None;
    }
    if layer_open(window, cx) {
        return super::menu::undo_scope(window, cx);
    }
    let scope = stack.iter().rev().find_map(scope_named).map(UndoScope);
    scope.or_else(|| {
        page.is_focused(window)
            .then(|| pressed(window, cx))
            .flatten()
    })
}

fn newest(lines: &[Line], scope: &UndoScope) -> Option<usize> {
    let own = lines.iter().enumerate();
    own.filter(|(_, line)| line.scope == *scope)
        .max_by_key(|(at, line)| (line.order, *at))
        .map(|(at, _)| at)
}

fn chosen(page: &FocusHandle, window: &Window, cx: &mut App) -> Option<usize> {
    // The first frame cannot ask where the keyboard is: the next one chooses.
    if drawn(window, cx, |drawn| {
        drawn.lines.is_empty() || drawn.labelled.is_none()
    }) {
        return None;
    }
    let scope = keyboard(page, window, cx)?;
    drawn(window, cx, |drawn| newest(&drawn.lines, &scope))
}

pub fn begin_frame(window: &Window, cx: &mut App) {
    drawn(window, cx, |drawn| {
        drawn.lines.clear();
        drawn.regions.clear();
    });
}

pub fn end_frame(page: FocusHandle) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        move |_, _, window, cx| {
            let id = chosen(&page, window, cx)
                .map(|at| drawn(window, cx, |drawn| drawn.lines[at].id.clone()));
            let moved = drawn(window, cx, |drawn| {
                drawn.labelled.replace(id.clone()) != Some(id)
            });
            if moved {
                // A refresh while drawing is lost: ask for it in the next frame's turn.
                crate::gui::kit::refresh_next_frame(window);
            }
            window.on_mouse_event(|event: &gpui::MouseDownEvent, phase, window, cx| {
                if phase.capture() && !layer_open(window, cx) {
                    drawn(window, cx, |drawn| {
                        drawn.pressed = drawn
                            .regions
                            .iter()
                            .filter(|(_, at)| at.contains(&event.position))
                            .min_by(|(_, a), (_, b)| area(a).total_cmp(&area(b)))
                            .map(|(scope, _)| scope.clone());
                    });
                }
            });
        },
    )
    .absolute()
    .size_0()
}

fn area(at: &Bounds<Pixels>) -> f32 {
    f32::from(at.size.width) * f32::from(at.size.height)
}

pub(crate) fn shows_key(id: &ElementId, window: &Window, cx: &App) -> bool {
    super::layer::get(window, cx)
        .map(|layers| &layers.undo)
        .and_then(|drawn| drawn.labelled.as_ref())
        .is_some_and(|labelled| labelled.as_ref() == Some(id))
}

pub(super) fn scope_named(context: &KeyContext) -> Option<SharedString> {
    context.get(SCOPE_ID).cloned()
}

pub(super) fn pressed(window: &Window, cx: &mut App) -> Option<UndoScope> {
    drawn(window, cx, |drawn| drawn.pressed.clone())
}

pub(crate) fn look(button: Button) -> Button {
    button.icon(crate::gui::icons::UNDO)
}

#[derive(IntoElement)]
pub struct Undo {
    button: Button,
    scope: UndoScope,
    order: Option<ResultOrder>,
    press: Option<Press>,
    label: bool,
}

impl Undo {
    pub fn new(
        scope: &UndoScope,
        order: Option<ResultOrder>,
        button: Button,
        press: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            button: look(button),
            scope: scope.clone(),
            order,
            press: Some(Rc::new(press)),
            label: true,
        }
    }

    pub fn blocked(mut self, reason: Option<impl Into<SharedString>>) -> Self {
        if let Some(reason) = reason {
            self.button = self.button.blocked(Some(reason));
            self.press = None;
        }
        self
    }

    pub fn fixed_width(mut self) -> Self {
        self.label = false;
        self
    }
}

impl super::message::MessageAction for Undo {
    fn at_text_edge(mut self) -> Self {
        self.button = self.button.at_text_edge();
        self
    }

    fn hang(&self) -> gpui::Pixels {
        self.button.hang()
    }
}

impl RenderOnce for Undo {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.button.element_id().clone();
        let mut button = self.button;
        if self.label && shows_key(&id, window, cx) {
            button = button.key(KEY);
        }
        if let Some(press) = self.press.clone() {
            button = button.on_click(move |_, window, cx| press(window, cx));
        }
        let line = Line {
            id,
            scope: self.scope,
            order: self.order,
            press: self.press,
        };
        drawn(window, cx, |drawn| drawn.lines.push(line));
        button
    }
}

/// The Undo that a Ctrl+Z presses. A held key acts once: X11 sends its repeats as new presses.
pub fn key_down(
    event: &gpui::KeyDownEvent,
    page: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) -> Option<Option<Press>> {
    if event.is_held || drawn(window, cx, |drawn| std::mem::replace(&mut drawn.held, true)) {
        return Some(None);
    }
    let at = chosen(page, window, cx)?;
    super::menu::close_open_popup(window, cx);
    window.refresh();
    Some(drawn(window, cx, |drawn| drawn.lines[at].press.clone()))
}

/// A key came up, or the window is no longer active and cannot see it come up.
pub fn release(window: &Window, cx: &mut App) {
    drawn(window, cx, |drawn| drawn.held = false);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(kept: bool, scope: &str) -> Line {
        let mut acts = crate::design::Acts::<()>::default();
        acts.say("", "");
        let order = acts.newest_first().next().map(|act| act.id);
        Line {
            id: ElementId::Name(format!("{scope}-{order:?}").into()),
            scope: UndoScope(scope.to_owned().into()),
            order: order.filter(|_| kept),
            press: None,
        }
    }

    /// The keyboard's scope gets its own newest Undo, never a newer one of another scope; an
    /// Undo that is no kept result is older than every result.
    #[test]
    fn the_key_presses_the_newest_undo_of_the_keyboards_scope() {
        let lines = [
            line(true, "list"),
            line(true, "detail"),
            line(true, "list"),
            line(false, "detail"),
            line(true, "tile"),
        ];
        let pressed = |name: &str| newest(&lines, &UndoScope(name.to_owned().into()));
        assert_eq!(pressed("list"), Some(2));
        assert_eq!(pressed("detail"), Some(1));
        assert_eq!(pressed("other"), None);
    }
}
