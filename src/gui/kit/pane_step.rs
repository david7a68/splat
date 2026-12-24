use gpui::{
    AnyElement, App, Bounds, ElementId, FocusHandle, InteractiveElement, IntoElement, KeyContext,
    ParentElement, Pixels, SharedString, Styled, WeakFocusHandle, Window, div,
};
use std::collections::HashMap;

const STOP_ID: &str = "pane-stop";
const READER: &str = "ListReader";
const PAGE_FORM: &str = "PageForm";
/// A link in running words. An editor around it takes no words while the link has the keyboard.
pub(super) const TEXT_LINK: &str = "TextLink";

/// Enter in the list goes to the first Tab stop inside the new reader.
pub fn reader<E: InteractiveElement>(element: E) -> E {
    element.key_context(READER)
}

pub(super) fn enter_reader(window: &Window, cx: &mut App) {
    request(READER.into(), window, cx);
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PaneStop(SharedString);

impl PaneStop {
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
        context.set(STOP_ID, self.0.clone());
        context.extend(&KeyContext::parse(own).unwrap_or_default());
        let scope = self.clone();
        let region = super::on_paint(move |at, window, cx| {
            drawn(window, cx, |drawn| {
                drawn.regions.push((scope.0.clone(), at))
            });
        });
        surface.key_context(context).relative().child(region)
    }
}

const WALK: usize = 4096;

#[derive(Clone)]
pub(crate) struct Origin {
    focus: FocusHandle,
    field: Option<ElementId>,
    writing: bool,
}

impl Origin {
    pub(crate) fn control(control: &FocusHandle) -> Self {
        Self {
            focus: control.clone(),
            field: None,
            writing: false,
        }
    }

    pub(crate) fn here(window: &Window, cx: &App) -> Option<Self> {
        window.focused(cx).map(|focus| Self {
            field: super::layer::get(window, cx).and_then(|layer| {
                layer
                    .panes
                    .fields
                    .iter()
                    .find_map(|(id, field)| (field.focus == focus).then(|| id.clone()))
            }),
            // A restored form can open before the first frame has a key context.
            writing: focus.is_rendered(window)
                && super::field::typing(window)
                && !super::field::in_context(TEXT_LINK, window),
            focus,
        })
    }

    pub(crate) fn writing(&self) -> bool {
        self.writing
    }

    fn trigger(window: &Window, cx: &mut App) -> Option<Self> {
        if !window.last_input_was_keyboard()
            && let Some(origin) = drawn(window, cx, |drawn| drawn.writing.take())
        {
            return Some(origin);
        }
        Self::here(window, cx)
    }

    pub(crate) fn resume(self, page: &FocusHandle, window: &Window, cx: &mut App) {
        drawn(window, cx, |d| {
            d.back.push((page.clone(), self.focus, self.field))
        });
    }
}

/// A picker inside the form takes Escape first. The next Escape belongs to
/// the whole form, including the control that opened the picker.
pub(crate) fn form(
    mut context: KeyContext,
    leave: impl Fn(&mut Window, &mut App) + 'static,
) -> gpui::Div {
    use crate::gui::keys::{AppKey, is};
    context.add("OwnEscape");
    super::v_flex()
        .key_context(context)
        // Fields handle Escape on key down. A form action runs before that.
        .on_key_down(move |event, window, cx| {
            if is(AppKey::Escape, event, cx) {
                leave(window, cx);
                cx.stop_propagation();
            }
        })
}

/// A form that takes the place of what the page showed. From its fields Ctrl+Z names a change first
/// and asks, because the DM cannot see what it takes back.
pub(crate) fn page_form(
    mut context: KeyContext,
    leave: impl Fn(&mut Window, &mut App) + 'static,
) -> gpui::Div {
    context.add(PAGE_FORM);
    form(context, leave)
}

/// The same rule for the form of a saved object, which has no Escape of its own.
pub(crate) fn saved_page_form() -> gpui::Div {
    super::v_flex().key_context(PAGE_FORM)
}

pub(super) fn in_page_form(window: &Window) -> bool {
    super::field::in_context(PAGE_FORM, window)
}

/// One return path for a new form the DM left with Escape.
pub(crate) fn held_form(
    id: impl Into<ElementId>,
    kind: &str,
    name: &str,
    show: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let name = match name.trim() {
        "" => "Untitled",
        words => words,
    };
    let show = super::Link::new(id, "Show")
        .name(format!("Show the {kind}"))
        .on_click(show);
    held_row(&format!("Unsaved {kind}"), name, show)
}

pub(crate) fn held_row(what: &str, name: &str, show: super::Link) -> AnyElement {
    use crate::gui::{icons, kit, theme};
    let c = theme::colors();
    let status = kit::Status::new(icons::DRAFT, what.to_owned(), c.document.unsaved);
    let row = kit::wrapping_row()
        .gap(theme::S)
        .pb(theme::S)
        .child(kit::status(&status))
        .child(kit::body_text(name.to_owned()).truncate())
        .child(
            kit::h_flex()
                .items_center()
                .gap(theme::S)
                .child(kit::text(theme::Type::Body, c.muted, "·"))
                .child(show),
        );
    kit::target(row, format!("{what}: {name}")).into_any_element()
}

/// A form that takes the keyboard for a while.
#[derive(Default)]
pub(crate) struct Detour<K> {
    open: Option<(K, Option<Origin>)>,
    control: Option<Origin>,
}

impl<K: PartialEq> Detour<K> {
    /// The control that the form stands in for. A DM who was writing goes back to the words first.
    pub(crate) fn stands_for(&mut self, control: &FocusHandle) {
        self.control = Some(Origin::control(control));
    }

    pub(crate) fn show(
        &mut self,
        owner: K,
        open: bool,
        page: &FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.open.as_ref().is_some_and(|(key, _)| *key != owner) {
            self.open = None;
            self.control = None;
        }
        if open {
            self.open
                .get_or_insert_with(|| (owner, Origin::trigger(window, cx)));
        } else if let Some((_, origin)) = self.open.take() {
            let mut back = [self.control.take(), origin];
            back.sort_by_key(|to| !to.as_ref().is_some_and(|to| to.writing));
            for to in back.into_iter().flatten() {
                to.resume(page, window, cx);
            }
        }
    }
}

enum Home {
    Control(FocusHandle),
    Action(super::OnAct),
}

type Caret = (std::ops::Range<usize>, bool);

struct Field {
    focus: WeakFocusHandle,
    caret: Caret,
}

#[derive(Default)]
pub(super) struct Drawn {
    back: Vec<(FocusHandle, FocusHandle, Option<ElementId>)>,
    home: Option<Home>,
    /// The page's list in this frame. Escape goes back to it.
    list: Option<FocusHandle>,
    /// The list opened a reader for the keyboard, and this frame draws it.
    entering: bool,
    next: Option<ElementId>,
    preview: Option<ElementId>,
    // A return can outlive the element, for example a value button replaced by its field.
    controls: HashMap<gpui::GlobalElementId, WeakFocusHandle>,
    fields: HashMap<ElementId, Field>,
    writing: Option<Origin>,
    regions: Vec<(SharedString, Bounds<Pixels>)>,
    pressed: Option<SharedString>,
    left_at: HashMap<SharedString, WeakFocusHandle>,
}

/// An action can name a new control in this window. A missing target
/// expires at the end of the draw, before the next input.
pub(crate) fn request(id: ElementId, window: &Window, cx: &mut App) {
    drawn(window, cx, |d| d.next = Some(id));
}

/// The list that opened this visit after a pause. The window consumes it after the draw.
pub(super) fn preview(list: ElementId, window: &Window, cx: &mut App) {
    drawn(window, cx, |d| d.preview = Some(list));
}

pub(crate) fn take_preview(window: &Window, cx: &mut App) -> Option<ElementId> {
    drawn(window, cx, |d| d.preview.take())
}

pub(super) fn requested(id: &ElementId, window: &Window, cx: &mut App) -> bool {
    drawn(window, cx, |d| d.next.take_if(|next| next == id).is_some())
}

/// All controls, including measured rows, have been built by paint. A deferred
/// callback from a previous frame can run after the next input.
pub(crate) fn end_frame() -> impl IntoElement {
    super::on_paint(|_, window, cx| {
        drawn(window, cx, |d| (d.next, d.entering) = (None, false));
    })
}

pub(crate) fn begin_frame(window: &Window, cx: &mut App) {
    drawn(window, cx, |d| {
        d.back.clear();
        d.regions.clear();
        d.home = None;
        d.list = None;
        d.controls.retain(|_, handle| handle.upgrade().is_some());
        d.fields.retain(|_, field| field.focus.upgrade().is_some());
    });
}

/// Reuse an opener while a visit or detour holds it. A key is the full path in this window.
pub(super) fn control(
    key: &gpui::GlobalElementId,
    window: &mut Window,
    cx: &mut App,
) -> FocusHandle {
    if let Some(handle) = drawn(window, cx, |d| {
        d.controls.get(key).and_then(WeakFocusHandle::upgrade)
    }) {
        return handle;
    }
    let handle = cx.focus_handle();
    drawn(window, cx, |d| {
        d.controls.insert(key.clone(), handle.downgrade());
    });
    handle
}

/// A field keeps its own id when a resize changes its path. Give the new
/// field any pending return, and the selection if the DM was typing in it.
pub(super) fn field(
    id: &ElementId,
    handle: &FocusHandle,
    caret: Caret,
    window: &Window,
    cx: &mut App,
) -> Option<Caret> {
    let holder = window.focused(cx);
    drawn(window, cx, |d| {
        let field = Field {
            focus: handle.downgrade(),
            caret,
        };
        for (_, target, name) in &mut d.back {
            if name.as_ref() == Some(id) {
                *target = handle.clone();
            }
        }
        let old = d.fields.insert(id.clone(), field)?;
        if old.focus == *handle {
            return None;
        }
        let holder = holder.filter(|holder| old.focus == *holder)?;
        d.back.push((holder, handle.clone(), None));
        Some(old.caret)
    })
}

/// A removed row leaves its successor in its place, or the previous row at the end.
pub(crate) fn neighbor(at: usize, count: usize) -> Option<usize> {
    count.checked_sub(1).map(|last| at.min(last))
}

/// The page's list, document, chosen tab or first tile, in this frame.
pub(crate) fn home(handle: FocusHandle, window: &Window, cx: &mut App) {
    drawn(window, cx, |d| {
        d.home.get_or_insert(Home::Control(handle));
    });
}

/// The page's list is its [`home`], and Escape from the rest of the page comes back to it.
pub(crate) fn list_home(list: FocusHandle, window: &Window, cx: &mut App) {
    drawn(window, cx, |d| d.list = Some(list.clone()));
    home(list, window, cx);
}

/// The last meaning of Escape: nothing else on the page took it.
pub(crate) fn to_list(page: &FocusHandle, window: &mut Window, cx: &mut App) -> bool {
    let list = drawn(window, cx, |d| d.list.clone());
    let list = list.filter(|list| page.contains(list, window) && !list.is_focused(window));
    let Some(list) = list.filter(|_| page.contains_focused(window, cx)) else {
        return false;
    };
    window.focus(&list, cx);
    true
}

/// A text that fits needs no stop to scroll it, but Enter in the list must find it.
pub(super) fn entering(window: &Window, cx: &mut App) -> bool {
    drawn(window, cx, |d| d.entering)
}

/// For a page that chooses which of its editors receives the keyboard.
pub(crate) fn home_action(
    act: impl Fn(&mut Window, &mut App) + 'static,
    window: &Window,
    cx: &mut App,
) {
    drawn(window, cx, |d| {
        d.home
            .get_or_insert_with(|| Home::Action(std::rc::Rc::new(act)));
    });
}

/// The act's own rendered control wins. Otherwise a closing form or a
/// returning visit can give the keyboard back. A missing opener is skipped.
pub(crate) fn back(window: &Window, cx: &mut App) -> Option<FocusHandle> {
    let now = window.focused(cx).filter(|focus| focus.is_rendered(window));
    let target = drawn(window, cx, |d| {
        d.back
            .iter()
            .find(|(owner, to, _)| {
                now.as_ref().is_none_or(|now| now == owner) && to.is_rendered(window)
            })
            .map(|(_, to, _)| to.clone())
    })?;
    super::focus::restored(&target, window, cx);
    Some(target)
}

/// Give an empty page its first Tab stop when its list or document is absent.
pub(crate) fn settle(page: &FocusHandle, window: &mut Window, cx: &mut App) {
    let page = page.clone();
    let before = window.focused(cx);
    let enter = requested(&READER.into(), window, cx);
    drawn(window, cx, |d| d.entering = enter);
    window.defer(cx, move |window, cx| {
        // An input or another control may already have taken the keyboard since this draw.
        let now = window.focused(cx);
        if now != before {
            return;
        }
        if let Some(target) = back(window, cx) {
            window.focus(&target, cx);
            return;
        }
        if super::layer::raised_drawn(window, cx) {
            return;
        }
        let start = now.filter(|now| *now != page && now.is_rendered(window));
        if !enter {
            if start.is_some() {
                return;
            }
            match drawn(window, cx, |d| d.home.take()) {
                Some(Home::Control(home)) if page.contains(&home, window) => {
                    return window.focus(&home, cx);
                }
                Some(Home::Action(act)) => return act(window, cx),
                _ => {}
            }
        }
        let mut first = None;
        for _ in 0..WALK {
            window.focus_next(cx);
            let Some(now) = window.focused(cx).filter(|now| first.as_ref() != Some(now)) else {
                break;
            };
            if page.contains(&now, window)
                && (!enter
                    || window
                        .context_stack()
                        .iter()
                        .any(|ctx| ctx.contains(READER)))
            {
                return;
            }
            first.get_or_insert(now);
        }
        if let Some(first) = start.or(first) {
            window.focus(&first, cx);
        }
    });
}

pub(crate) fn before_press(event: &gpui::MouseDownEvent, window: &mut Window, cx: &mut App) {
    if !super::layer::open(window, cx) {
        drawn(window, cx, |d| {
            let area = |b: &Bounds<Pixels>| f32::from(b.size.width) * f32::from(b.size.height);
            d.pressed = d
                .regions
                .iter()
                .filter(|(_, b)| b.contains(&event.position))
                .min_by(|(_, a), (_, b)| area(a).total_cmp(&area(b)))
                .map(|(id, _)| id.clone());
        });
    }
    if !super::menu::any_open(window, cx) {
        let writing = Origin::here(window, cx).filter(Origin::writing);
        drawn(window, cx, |drawn| drawn.writing = writing);
    }
}

fn drawn<R>(window: &Window, cx: &mut App, act: impl FnOnce(&mut Drawn) -> R) -> R {
    act(&mut super::layer::of(window, cx).panes)
}

pub fn stop<E: InteractiveElement>(name: impl Into<SharedString>, element: E) -> E {
    let mut context = KeyContext::default();
    context.set(STOP_ID, name.into());
    element.key_context(context)
}

pub fn column(name: impl Into<SharedString>, content: impl IntoElement) -> AnyElement {
    stop(name, div().size_full())
        .child(content)
        .into_any_element()
}

/// A control between two panes, which a step passes by.
pub(super) fn between<E: InteractiveElement>(control: E) -> E {
    stop("", control)
}

fn keyboard_pane_of(window: &Window) -> Option<SharedString> {
    window
        .context_stack()
        .iter()
        .rev()
        .find_map(|context| context.get(STOP_ID).cloned())
}

#[cfg(test)]
pub(crate) fn keyboard_pane(window: &Window) -> Option<String> {
    keyboard_pane_of(window).map(|name| name.to_string())
}

/// The panes in the order of Tab, each with its first stop.
fn panes(window: &mut Window, cx: &mut App) -> Vec<(SharedString, FocusHandle)> {
    let start = window.focused(cx);
    window.blur(cx);
    let (mut first, mut panes) = (None, Vec::new());
    for _ in 0..WALK {
        window.focus_next(cx);
        let Some(now) = window.focused(cx).filter(|now| first.as_ref() != Some(now)) else {
            break;
        };
        first.get_or_insert_with(|| now.clone());
        if let Some(name) = keyboard_pane_of(window).filter(|name| !name.is_empty())
            && !panes.iter().any(|(pane, _)| *pane == name)
        {
            panes.push((name, now));
        }
    }
    match start {
        Some(start) => window.focus(&start, cx),
        None => window.blur(cx),
    }
    panes
}

/// Moves the keyboard to the next pane, to the control that last had it there.
pub fn step(forward: bool, page: &FocusHandle, window: &mut Window, cx: &mut App) {
    if super::layer::raised_drawn(window, cx) {
        return;
    }
    let here = keyboard_pane_of(window).or_else(|| {
        page.is_focused(window)
            .then(|| drawn(window, cx, |d| d.pressed.clone()))
            .flatten()
    });
    let left = here.clone().zip(window.focused(cx));
    let panes = panes(window, cx);
    let count = panes.len();
    let at = panes
        .iter()
        .position(|(name, _)| Some(name) == here.as_ref());
    let next = match at {
        Some(at) if forward => at + 1,
        Some(at) => at + count - 1,
        None if forward => 0,
        None => count.saturating_sub(1),
    };
    let Some((name, first)) = panes.get(next % count.max(1)) else {
        return;
    };
    if at == Some(next % count) {
        return;
    }
    let back = drawn(window, cx, |drawn| {
        if let Some((here, left)) = left {
            drawn.left_at.insert(here, left.downgrade());
        }
        drawn.left_at.get(name).and_then(WeakFocusHandle::upgrade)
    });
    let back = back.filter(|back| back.is_rendered(window));
    window.focus(back.as_ref().unwrap_or(first), cx);
}
