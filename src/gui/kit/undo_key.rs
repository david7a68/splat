use super::Button;
use crate::design::ResultOrder;
use gpui::{
    App, Bounds, ElementId, FocusHandle, InteractiveElement, IntoElement, KeyContext,
    ParentElement, Pixels, RenderOnce, SharedString, Styled, Window,
};
use std::rc::Rc;

pub const KEY: &str = "Ctrl+Z";

const SCOPE: &str = "UndoScope";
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

    fn context(&self) -> KeyContext {
        let mut context = KeyContext::default();
        context.add(SCOPE);
        context.set(SCOPE_ID, self.0.clone());
        context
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
        let mut context = self.context();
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
    labelled: Option<ElementId>,
    rendered: bool,
    pressed: Option<UndoScope>,
}

fn drawn<R>(window: &Window, cx: &mut App, act: impl FnOnce(&mut Drawn) -> R) -> R {
    act(&mut super::layer::of(window, cx).undo)
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Keyboard {
    Field,
    Layer,
    Claimed,
    Scope(UndoScope),
    Nowhere,
}

pub(super) fn layer_open(window: &Window, cx: &mut App) -> bool {
    super::menu::any_open(window, cx)
        || super::dialog::any_open(window, cx)
        || super::find::layer_drawn(window, cx)
}

fn keyboard(page: &FocusHandle, window: &Window, cx: &mut App) -> Keyboard {
    if super::dialog::any_open(window, cx) {
        return Keyboard::Layer;
    }
    let stack = window.context_stack();
    if super::field::typing(window)
        || super::find::bar_has_keyboard(window)
        || stack.iter().any(|context| context.contains("Input"))
    {
        return Keyboard::Field;
    }
    if stack.iter().any(|context| context.contains(CLAIM)) {
        return Keyboard::Claimed;
    }
    if layer_open(window, cx) {
        return super::menu::undo_scope(window, cx).map_or(Keyboard::Layer, Keyboard::Scope);
    }
    let scope = stack.iter().rev().find_map(scope_named);
    match scope {
        Some(scope) => Keyboard::Scope(UndoScope(scope)),
        None if page.is_focused(window) => drawn(window, cx, |drawn| drawn.pressed.clone())
            .map_or(Keyboard::Nowhere, Keyboard::Scope),
        None => Keyboard::Nowhere,
    }
}

fn target(drawn: &Drawn, keyboard: &Keyboard) -> Option<usize> {
    let Keyboard::Scope(scope) = keyboard else {
        return None;
    };
    drawn
        .lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.scope == *scope)
        .max_by_key(|(at, line)| (line.order, *at))
        .map(|(at, _)| at)
}

fn chosen(page: &FocusHandle, window: &Window, cx: &mut App) -> Option<usize> {
    if drawn(window, cx, |drawn| {
        drawn.lines.is_empty() || !drawn.rendered
    }) {
        return None;
    }
    let keyboard = keyboard(page, window, cx);
    drawn(window, cx, |drawn| target(drawn, &keyboard))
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
                // The first frame cannot ask where the keyboard is: the next one chooses.
                let first = !drawn.rendered && !drawn.lines.is_empty();
                let moved = drawn.labelled != id || first;
                drawn.labelled = id;
                drawn.rendered = true;
                moved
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
        .is_some_and(|labelled| labelled == id)
}

pub(super) fn scope_named(context: &KeyContext) -> Option<SharedString> {
    context
        .contains(SCOPE)
        .then(|| context.get(SCOPE_ID).cloned())
        .flatten()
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
    reserve_key: bool,
}

impl Undo {
    pub fn new(
        scope: &UndoScope,
        order: Option<ResultOrder>,
        button: Button,
        press: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self::with_press(scope, order, button, Rc::new(press))
    }

    pub(super) fn with_press(
        scope: &UndoScope,
        order: Option<ResultOrder>,
        button: Button,
        press: Press,
    ) -> Self {
        Self {
            button: look(button),
            scope: scope.clone(),
            order,
            press: Some(press),
            label: true,
            reserve_key: false,
        }
    }

    pub fn blocked(mut self, reason: Option<impl Into<SharedString>>) -> Self {
        if let Some(reason) = reason {
            self.button = self.button.blocked(Some(reason));
            self.press = None;
        }
        self
    }

    pub(super) fn reserve_key(mut self, reserve: bool) -> Self {
        self.reserve_key = reserve;
        self
    }

    pub fn fixed_width(mut self) -> Self {
        self.label = false;
        self
    }
}

impl super::outcome::Placement for Undo {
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
        if self.label && !button.has_key() {
            let shown = shows_key(&id, window, cx);
            if shown || self.reserve_key {
                button = button.key_when(KEY, shown);
            }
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

/// The Undo that a Ctrl+Z presses. A held key acts once.
pub fn key_down(
    event: &gpui::KeyDownEvent,
    page: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) -> Option<Option<Press>> {
    if event.is_held {
        return Some(None);
    }
    let at = chosen(page, window, cx)?;
    super::menu::close_open_popup(window, cx);
    window.refresh();
    Some(drawn(window, cx, |drawn| drawn.lines[at].press.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(order: Option<u64>, scope: &str) -> Line {
        Line {
            id: ElementId::Name(format!("{scope}-{order:?}").into()),
            scope: UndoScope(scope.to_owned().into()),
            order: order.map(ResultOrder::numbered),
            press: None,
        }
    }

    /// The keyboard's scope gets its own newest Undo, never a newer one of another scope; an
    /// Undo that is no kept result is older than every result; a field, a layer, a claim and no
    /// scope get none.
    #[test]
    fn the_key_presses_the_newest_undo_of_the_keyboards_scope() {
        let drawn = Drawn {
            lines: vec![
                line(Some(1), "list"),
                line(Some(2), "detail"),
                line(Some(3), "list"),
                line(None, "detail"),
                line(Some(4), "tile"),
            ],
            ..Drawn::default()
        };
        let pressed =
            |keyboard: Keyboard| target(&drawn, &keyboard).map(|at| drawn.lines[at].order);
        let scope = |name: &str| Keyboard::Scope(UndoScope(name.to_owned().into()));
        assert_eq!(pressed(scope("list")), Some(Some(ResultOrder::numbered(3))));
        assert_eq!(
            pressed(scope("detail")),
            Some(Some(ResultOrder::numbered(2)))
        );
        assert_eq!(pressed(scope("other")), None);
        for keyboard in [
            Keyboard::Field,
            Keyboard::Layer,
            Keyboard::Claimed,
            Keyboard::Nowhere,
        ] {
            assert_eq!(pressed(keyboard), None);
        }
    }
}
