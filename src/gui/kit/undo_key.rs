//! Ctrl+Z for an object's Undo, and the one Undo control.
//!
//! **The rule.** Ctrl+Z presses an Undo only when the control that has the keyboard and the Undo
//! share one explicit [`UndoScope`]. No shared scope, no act: the Undo is still there for the
//! mouse and for Tab. A missed key is a gap; a wrong Undo is a fault, so nothing here is derived
//! from "the nearest pane" or "else the page".
//!
//! **Scopes are given, never found.** A focus surface (a pane, a tile, a panel, a band) takes
//! part only through [`UndoScope::surface`], and an Undo only as an [`Undo`] control, which
//! takes its scope when it is made; `kit::messages` takes the scope of its lines the same way. A
//! result drawn far from its surface (a DM screen tile's result in the page's shared footer)
//! keeps its surface's scope.
//!
//! **Where the keyboard is** ([`Keyboard`]):
//! - a text field, a note editor or an open find bar: its own Ctrl+Z (its edit history), never a
//!   result;
//! - a menu explicitly continuing a surface: that surface; all other raised layers: nothing;
//! - a surface that claims the key for itself ([`UndoScope::surface_claimed`]: the run's one Undo while it runs):
//!   nothing here, so one press never acts twice;
//! - a control inside a scope's surface: the newest Undo of that scope;
//! - the page itself (no control has it): the scope of the surface the DM last pressed in, while
//!   the press landed in one; else nothing.
//!
//! **The press is the button's.** An [`Undo`] registers its button as it renders: its element id,
//! its scope, its result's order and its press. Scrolling does not change their order. A press
//! while the newest Undo is out of view brings it into view first. The next press calls
//! that same press; the label (`Ctrl+Z` after the words) goes by the button's element id, so two
//! views of one result never both show it. The root checks at the key that the page and the
//! modal state are still those the frame was drawn for (`key_down`'s `view`), and a held key acts
//! once until it comes up.
//!
//! The lines, surfaces and the last press's scope are kept per window, by its handle. The search
//! runs on the key press and once per painted frame that has an Undo, over the Undo buttons
//! in the layout (a footer's few results): nothing grows with the campaign.
use super::Button;
use crate::design::ResultOrder;
use gpui::{
    AnyWindowHandle, App, Bounds, ElementId, FocusHandle, InteractiveElement, IntoElement,
    KeyContext, ParentElement, Pixels, RenderOnce, SharedString, Styled, Window,
};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// The key, as the Undo it presses shows it.
pub const KEY: &str = "Ctrl+Z";

/// The key context of a scope's surface, with the scope under [`SCOPE_ID`].
const SCOPE: &str = "UndoScope";
const SCOPE_ID: &str = "undo-scope";
/// The key context of a surface that claims Ctrl+Z for itself ([`UndoScope::surface_claimed`]).
const CLAIM: &str = "UndoClaimed";

/// The scope a focus surface and its Undo controls share. Made from the id of the place or
/// object it names (a pane's id, a tile's, a panel's), and given to both.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UndoScope(SharedString);

impl UndoScope {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self(id.into().to_string().into())
    }

    /// The id it was made from: its pane's name for F6 (`kit::pane_step`).
    pub fn name(&self) -> &SharedString {
        &self.0
    }

    fn context(&self) -> KeyContext {
        let mut context = KeyContext::default();
        context.add(SCOPE);
        context.set(SCOPE_ID, self.0.clone());
        context
    }

    /// Make `surface` this scope's focus surface: a control inside it that has the keyboard, and
    /// a press on its blank room, reach this scope's Undo controls. It becomes `relative`.
    ///
    /// An element has one key context, and this sets it: a surface with a key context of its
    /// own names it with [`UndoScope::surface_in`], never with a later `key_context`.
    pub fn surface<E: InteractiveElement + ParentElement + Styled>(&self, surface: E) -> E {
        self.surface_in(surface, "")
    }

    /// A vertical focus surface. Size and spacing are set by the caller.
    pub(crate) fn column(&self) -> gpui::Div {
        self.surface(super::v_flex())
    }

    /// [`UndoScope::surface`] for a surface with its own key context `own` (`"World"`): the
    /// surface's context names both.
    pub fn surface_in<E: InteractiveElement + ParentElement + Styled>(
        &self,
        surface: E,
        own: &str,
    ) -> E {
        self.surface_claimed(surface, own, false)
    }

    /// [`UndoScope::surface_in`] for a surface whose own key handler claims Ctrl+Z while
    /// `claims` (the run's one Undo while it runs): then no Undo control takes the key or shows
    /// it there, and the surface's handler acts alone.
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

/// The key context `own` (empty for none).
fn with(own: &str) -> KeyContext {
    if own.is_empty() {
        KeyContext::default()
    } else {
        KeyContext::parse(own).unwrap_or_default()
    }
}

/// The press of one Undo: what a click on its button does.
pub type Press = Rc<dyn Fn(&mut Window, &mut App)>;

/// One Undo button in the layout, even when its pane clips it.
struct Line {
    id: ElementId,
    scope: UndoScope,
    /// Its result's order; `None` (an Undo that is not a kept result) is older than every result.
    order: Option<ResultOrder>,
    /// Its press; `None` while it waits (the button says why).
    press: Option<Press>,
    visible: bool,
}

const REMINDER: Duration = Duration::from_secs(3);

/// Scroll once, then explain the second press beside this exact result.
struct Reveal {
    id: ElementId,
    scope: UndoScope,
    order: Option<ResultOrder>,
    scroll: bool,
    at: Instant,
}

/// What one window painted in its last frame, and its key state.
#[derive(Default)]
struct Drawn {
    lines: Vec<Line>,
    /// Each scope's surface, where it was painted.
    regions: Vec<(UndoScope, Bounds<Pixels>)>,
    /// The Undo button that shows the key (`shows_key`), as the last paint chose it.
    labelled: Option<ElementId>,
    reveal: Option<Reveal>,
    /// Whether the window has a drawn frame: before it, where the keyboard is cannot be asked.
    rendered: bool,
    /// The scope of the innermost surface the DM's last press landed in (`end_frame`), for the
    /// page's keyboard.
    pressed: Option<UndoScope>,
    /// Ctrl+Z is down and was heard: a held key acts once.
    held: bool,
    /// The view the frame was drawn for (`begin_frame`).
    view: u64,
}

#[derive(Default)]
struct Windows(HashMap<AnyWindowHandle, Drawn>);

impl gpui::Global for Windows {}

/// The window closed (`kit::window_closed`): its entry goes.
pub(super) fn forget(id: gpui::WindowId, cx: &mut App) {
    if cx.has_global::<Windows>() {
        cx.global_mut::<Windows>()
            .0
            .retain(|handle, _| handle.window_id() != id);
    }
}

/// Whether the app keeps an entry for the window `id`: for tests.
#[cfg(test)]
pub(super) fn keeps(id: gpui::WindowId, cx: &App) -> bool {
    cx.try_global::<Windows>()
        .is_some_and(|map| map.0.keys().any(|handle| handle.window_id() == id))
}

fn drawn<R>(window: &Window, cx: &mut App, act: impl FnOnce(&mut Drawn) -> R) -> R {
    let handle = window.window_handle();
    act(cx.default_global::<Windows>().0.entry(handle).or_default())
}

/// Where the keyboard is, for Ctrl+Z.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Keyboard {
    /// A text field, a note editor or a find bar: its own history.
    Field,
    /// A menu, a dialog or another raised layer is open.
    Layer,
    /// A surface's own key handler takes it ([`UndoScope::surface_claimed`]).
    Claimed,
    /// A control of this scope's surface, or the page after a press in that surface.
    Scope(UndoScope),
    /// No scope: nothing is pressed.
    Nowhere,
}

/// A menu, a dialog or another raised layer is open.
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
    // Find also counts a painted menu as a raised layer. Resolve the
    // menu's explicit owner before applying the general layer rule.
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

/// The newest Undo of the keyboard's scope. Its visibility affects the press, never the choice.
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

/// The Undo Ctrl+Z presses now, by its index in the last paint's lines. With no Undo painted it
/// asks nothing.
fn chosen(page: &FocusHandle, window: &Window, cx: &mut App) -> Option<usize> {
    if drawn(window, cx, |drawn| {
        drawn.lines.is_empty() || !drawn.rendered
    }) {
        return None;
    }
    let keyboard = keyboard(page, window, cx);
    drawn(window, cx, |drawn| target(drawn, &keyboard))
}

/// The window starts a frame (its root calls this as it renders, before any page draws): the
/// last frame's Undo buttons and surfaces go. `view` names what the frame shows (the page and
/// whether a modal is open): a key for another view acts on none of them.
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

/// The window's last paint (its root's last child), when every Undo, surface, layer and open
/// menu of the frame is known: it chooses the Undo that shows the key. When that is another one
/// than this frame showed it on, one more frame shows it there; that frame chooses from the same
/// buttons, so it asks for no other. It also hears each press, to keep the scope of the surface
/// it landed in.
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
                // A press on a menu or a dialog is not a press on the page: the scope stays
                // that of the last press there (the row whose menu it was).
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

/// Whether the Undo button `id` shows the key in this frame.
pub(crate) fn shows_key(id: &ElementId, window: &Window, cx: &App) -> bool {
    cx.try_global::<Windows>()
        .and_then(|windows| windows.0.get(&window.window_handle()))
        .and_then(|drawn| drawn.labelled.as_ref())
        .is_some_and(|labelled| labelled == id)
}

/// The scope that `context` names, when it is a scope's surface.
pub(super) fn scope_named(context: &KeyContext) -> Option<SharedString> {
    context
        .contains(SCOPE)
        .then(|| context.get(SCOPE_ID).cloned())
        .flatten()
}

/// The scope of the surface the DM's last press on the page landed in, for F6.
pub(super) fn pressed(window: &Window, cx: &mut App) -> Option<UndoScope> {
    drawn(window, cx, |drawn| drawn.pressed.clone())
}

/// A surface tells the window where it was painted.
fn region(scope: UndoScope) -> impl IntoElement {
    super::on_paint(move |at, window, cx| {
        let scope = scope.clone();
        drawn(window, cx, |drawn| drawn.regions.push((scope, at)));
    })
}

/// Keep the button in the order even if a scroll column skips its paint. Only a paint
/// in view permits a press. A reveal goes through the column that contains this result.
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

/// The Undo look: its icon before its words. Every Undo button has it, and only this part gives
/// it (the design lint's `undo-by-hand`).
pub(super) fn look(button: Button) -> Button {
    button.icon(crate::gui::icons::UNDO)
}

/// The one Undo control: a button with the Undo icon, in its scope, pressed by a click, by
/// Enter or Space with the keyboard on it, and by Ctrl+Z where the keyboard shares its scope. It
/// shows `Ctrl+Z` after its words while the key presses it, unless it shows a key of its own
/// (the run's `U`) or its caller measures it without one (`fixed_width`).
///
/// ```ignore
/// kit::Undo::new(&scope, None, kit::Button::quiet(id, "Undo remove loot"), |window, cx| …)
/// ```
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
    /// `order`: the result's order when it is a kept result (`Shown::outcome`), so the newest
    /// of a scope is pressed first.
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

    /// It waits, with `reason`: its button is blocked and the key takes nothing.
    pub fn blocked(mut self, reason: Option<impl Into<SharedString>>) -> Self {
        if let Some(reason) = reason {
            self.button = self.button.blocked(Some(reason));
            self.press = None;
        }
        self
    }

    /// Reserve the shortcut's space while a field temporarily owns Ctrl+Z.
    pub(super) fn reserve_key(mut self, reserve: bool) -> Self {
        self.reserve_key = reserve;
        self
    }

    /// Its caller measures it with no key after its words (the run's header): the key presses
    /// it, and it does not show `Ctrl+Z`.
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

    /// Leave the same gap beside a message as for the button alone.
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

/// Whether a key is for the view drawn now (`view`, as the root passes it to `begin_frame`). A
/// key for another view forgets the Undo buttons: they belong to the view gone.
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

/// The app table's Undo key (`gui::keys::AppKey::Undo`, Ctrl+Z: the caller asks the table) that
/// nothing on the keyboard's path took, in the view `view` (the root's page and modal state now). `None`: not this part's key. `Some(press)`: the part took
/// the key; `press` is the Undo's press to run (`None`: nothing to press, a held key, or an Undo
/// that waits, as its button does).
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

/// A key comes up: Z ends a held Ctrl+Z (`key_down`).
pub fn key_up(event: &gpui::KeyUpEvent, window: &Window, cx: &mut App) {
    if event.keystroke.key == "z" {
        drawn(window, cx, |drawn| drawn.held = false);
    }
}

/// The window lost or got the keyboard: a key held before it ends.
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
