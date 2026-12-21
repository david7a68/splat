use super::Button;
use crate::design::ResultOrder;
use gpui::{
    AnyWindowHandle, App, Bounds, ElementId, FocusHandle, InteractiveElement, IntoElement,
    KeyContext, ParentElement, Pixels, RenderOnce, SharedString, Styled, Window,
};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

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
        self.surface_claimed(surface, own, false)
    }

    pub fn surface_claimed<E: InteractiveElement + ParentElement + Styled>(
        &self,
        surface: E,
        own: &str,
        claims: bool,
    ) -> E {
        let mut context = self.context();
        context.extend(&with(own));
        if claims {
            context.add(CLAIM);
        }
        surface
            .key_context(context)
            .relative()
            .child(region(self.clone()))
            .child(super::pane_step::region(self.0.clone()))
    }
}

fn with(own: &str) -> KeyContext {
    if own.is_empty() {
        KeyContext::default()
    } else {
        KeyContext::parse(own).unwrap_or_default()
    }
}

pub type Press = Rc<dyn Fn(&mut Window, &mut App)>;

struct Line {
    id: ElementId,
    scope: UndoScope,
    order: Option<ResultOrder>,
    press: Option<Press>,
    visible: bool,
}

const REMINDER: Duration = Duration::from_secs(3);

struct Reveal {
    id: ElementId,
    scope: UndoScope,
    order: Option<ResultOrder>,
    scroll: bool,
    at: Instant,
}

#[derive(Default)]
struct Drawn {
    lines: Vec<Line>,
    regions: Vec<(UndoScope, Bounds<Pixels>)>,
    labelled: Option<ElementId>,
    reveal: Option<Reveal>,
    rendered: bool,
    pressed: Option<UndoScope>,
    held: bool,
    view: u64,
}

#[derive(Default)]
struct Windows(HashMap<AnyWindowHandle, Drawn>);

impl gpui::Global for Windows {}

pub(super) fn forget(id: gpui::WindowId, cx: &mut App) {
    if cx.has_global::<Windows>() {
        cx.global_mut::<Windows>()
            .0
            .retain(|handle, _| handle.window_id() != id);
    }
}

#[cfg(test)]
pub(super) fn keeps(id: gpui::WindowId, cx: &App) -> bool {
    cx.try_global::<Windows>()
        .is_some_and(|map| map.0.keys().any(|handle| handle.window_id() == id))
}

fn drawn<R>(window: &Window, cx: &mut App, act: impl FnOnce(&mut Drawn) -> R) -> R {
    let handle = window.window_handle();
    act(cx.default_global::<Windows>().0.entry(handle).or_default())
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

pub fn begin_frame(view: u64, window: &Window, cx: &mut App) {
    drawn(window, cx, |drawn| {
        if drawn.view != view {
            drawn.reveal = None;
        }
        drawn.view = view;
        drawn.lines.clear();
        drawn.regions.clear();
    });
    super::pane_step::begin_frame(window, cx);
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
                if let Some(request) = &mut drawn.reveal {
                    request.scroll = false;
                    if id.as_ref() != Some(&request.id) || request.at.elapsed() >= REMINDER {
                        drawn.reveal = None;
                    }
                }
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
    cx.try_global::<Windows>()
        .and_then(|windows| windows.0.get(&window.window_handle()))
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

fn region(scope: UndoScope) -> impl IntoElement {
    super::on_paint(move |at, window, cx| {
        let scope = scope.clone();
        drawn(window, cx, |drawn| drawn.regions.push((scope, at)));
    })
}

fn register(
    id: ElementId,
    scope: UndoScope,
    order: Option<ResultOrder>,
    press: Option<Press>,
    window: &Window,
    cx: &mut App,
) -> impl IntoElement {
    let (index, reveal, remind) = drawn(window, cx, |drawn| {
        let index = drawn.lines.len();
        let request = drawn
            .reveal
            .as_ref()
            .filter(|request| request.id == id && request.scope == scope && request.order == order);
        let reveal = request.is_some_and(|request| request.scroll);
        let remind = press.is_some()
            && request.is_some_and(|request| !request.scroll && request.at.elapsed() < REMINDER);
        drawn.lines.push(Line {
            id,
            scope,
            order,
            press,
            visible: false,
        });
        (index, reveal, remind)
    });
    let marker = gpui::canvas(
        move |bounds, window, cx| {
            if reveal {
                super::reveal::ask(bounds, super::reveal::Align::Least, window, cx);
            }
        },
        move |at, (), window, cx| {
            let visible = window.content_mask().bounds.contains(&at.center());
            drawn(window, cx, |drawn| drawn.lines[index].visible = visible);
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();
    gpui::div().absolute().inset_0().child(marker).children(
        remind.then(|| {
            super::tooltip::anchored("undo-reminder", "Press Ctrl+Z again to undo.".into())
        }),
    )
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
        button.mark(register(id, self.scope, self.order, self.press, window, cx))
    }
}

fn same_view(view: u64, window: &Window, cx: &mut App) -> bool {
    drawn(window, cx, |drawn| {
        let same = drawn.view == view;
        if !same {
            drawn.lines.clear();
            drawn.labelled = None;
        }
        same
    })
}

pub fn key_down(
    event: &gpui::KeyDownEvent,
    page: &FocusHandle,
    view: u64,
    window: &mut Window,
    cx: &mut App,
) -> Option<Option<Press>> {
    // A held key acts once, until it comes up (`key_up`).
    if event.is_held || drawn(window, cx, |drawn| std::mem::replace(&mut drawn.held, true)) {
        return Some(None);
    }
    if !same_view(view, window, cx) {
        return None;
    }
    let at = chosen(page, window, cx)?;
    if super::menu::any_open(window, cx) {
        super::menu::close_open_popup(window, cx);
    }
    let (press, reveal) = drawn(window, cx, |drawn| {
        let line = &drawn.lines[at];
        if line.visible {
            drawn.reveal = None;
            return (line.press.clone(), false);
        }
        drawn.reveal = Some(Reveal {
            id: line.id.clone(),
            scope: line.scope.clone(),
            order: line.order,
            scroll: true,
            at: Instant::now(),
        });
        (None, true)
    });
    if reveal {
        window
            .spawn(cx, async move |cx| {
                cx.background_executor().timer(REMINDER).await;
                let _ = cx.update(|window, _| window.refresh());
            })
            .detach();
    }
    if press.is_none() {
        window.refresh();
    }
    Some(press)
}

pub fn key_up(event: &gpui::KeyUpEvent, window: &Window, cx: &mut App) {
    if event.keystroke.key == "z" {
        drawn(window, cx, |drawn| drawn.held = false);
    }
}

pub fn activation(window: &Window, cx: &mut App) {
    drawn(window, cx, |drawn| drawn.held = false);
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
            visible: true,
        }
    }

    /// The keyboard's scope gets its own newest Undo, never a newer one of another scope; an
    /// Undo that is no kept result is older than every result; a field, a layer, a claim and no
    /// scope get none.
    #[test]
    fn the_key_presses_the_newest_undo_of_the_keyboards_scope() {
        let mut drawn = Drawn {
            lines: vec![
                line(Some(1), "list"),
                line(Some(2), "detail"),
                line(Some(3), "list"),
                line(None, "detail"),
                line(Some(4), "tile"),
            ],
            ..Drawn::default()
        };
        // Scrolling the newest result away cannot give its shortcut to an older one.
        drawn.lines[2].visible = false;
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
