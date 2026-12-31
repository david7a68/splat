use gpui::{
    AnyElement, App, Bounds, ElementId, FocusHandle, InteractiveElement, IntoElement, KeyContext,
    ParentElement, Pixels, SharedString, Styled, WeakFocusHandle, Window, div,
};
use std::collections::HashMap;

const STOP_ID: &str = "pane-stop";
const READER: &str = "ListReader";
const PAGE_FORM: &str = "PageForm";
/// The fight and its compact controls above the side panel.
pub(crate) const RUN_PAGE: &str = "RunPage";
pub(crate) const RUN_REFERENCE: &str = "RunReference";
/// A link in running words. An editor around it takes no words while the link has the keyboard.
pub(super) const TEXT_LINK: &str = "TextLink";
/// `Button::no_return`.
pub(super) const NO_RETURN: &str = "NoReturn";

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
/// Enough for a form in a form, with the Tab stops of each.
const TRAIL: usize = 32;

#[derive(Clone)]
pub(crate) struct Origin {
    focus: FocusHandle,
    field: Option<ElementId>,
    writing: bool,
    /// The DM moved the keyboard here. It did not come from an act, as to the first field of a form.
    walked: bool,
    /// The DM pressed it while they wrote in the text before it.
    lent: bool,
    /// A form or a dialog is around it.
    form: bool,
    /// A text, or a link in one: the next letters or Enter would act on words that the DM left.
    text: bool,
}

impl Origin {
    pub(crate) fn control(control: &FocusHandle) -> Self {
        Self {
            focus: control.clone(),
            field: None,
            writing: false,
            walked: false,
            lent: false,
            form: false,
            text: false,
        }
    }

    /// None for a control that never gets the keyboard back by itself.
    pub(crate) fn here(window: &Window, cx: &App) -> Option<Self> {
        holder(window, cx).map(|focus| Self {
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
            walked: false,
            lent: false,
            form: super::field::has_own_escape(window)
                || in_page_form(window)
                || super::layer::raised_drawn(window, cx),
            text: in_text(window),
            focus,
        })
    }

    pub(crate) fn writing(&self) -> bool {
        self.writing
    }

    /// A mouse press can move focus to a panel button before the click opens it.
    pub(crate) fn fight_field(window: &Window, cx: &App) -> Option<Self> {
        if super::field::in_context(RUN_PAGE, window) && super::field::typing(window) {
            return Self::here(window, cx).filter(|here| here.writing && here.field.is_some());
        }
        match &super::layer::get(window, cx)?.panes.writing {
            Some(Writing::Fight(here)) if here.field.is_some() => Some(here.clone()),
            _ => None,
        }
    }

    pub(crate) fn resume(self, page: &FocusHandle, window: &Window, cx: &mut App) {
        drawn(window, cx, |d| {
            d.back.push((page.clone(), self.focus, self.field))
        });
    }
}

pub(crate) fn in_text(window: &Window) -> bool {
    super::field::typing(window) || super::field::in_context(TEXT_LINK, window)
}

/// The control with the keyboard, for a layer that gives it back itself. None for a control that
/// never gets the keyboard back by itself.
pub(crate) fn holder(window: &Window, cx: &App) -> Option<FocusHandle> {
    window.focused(cx).filter(|_| !no_return(window, cx))
}

pub(crate) fn no_return(window: &Window, cx: &App) -> bool {
    // There is no key context before the first frame.
    let now = window.focused(cx);
    now.is_some_and(|now| now.is_rendered(window)) && super::field::in_context(NO_RETURN, window)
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

/// The way back to a new form that the DM left with Escape. It stands in the header of its page.
pub(crate) fn held_form(
    id: impl Into<ElementId>,
    kind: &str,
    name: &str,
    show: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> super::StatusLink {
    let work = format!("{kind} {name}").trim().to_owned();
    let words = format!("Unsaved {work}");
    let color = crate::gui::theme::colors().document.unsaved;
    let status = super::Status::new(crate::gui::icons::DRAFT, words, color);
    super::status_link(id, status)
        .draft_name(name)
        .hint(format!("Show the unsaved {work}"))
        .on_click(show)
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

enum Home {
    Control(FocusHandle),
    Action(super::OnAct),
}

type Caret = (std::ops::Range<usize>, bool);

struct Field {
    focus: WeakFocusHandle,
    caret: Caret,
    words: Option<SharedString>,
}

/// A page that opens and places the keyboard itself: see [`opens`].
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Opens {
    #[default]
    No,
    InThisFrame,
    /// A dialog is in front, or it closed and its keyboard is on the way back.
    BehindDialog,
}

enum Writing {
    Fight(Origin),
    Elsewhere,
}

#[derive(Default)]
pub(super) struct Drawn {
    back: Vec<(FocusHandle, FocusHandle, Option<ElementId>)>,
    home: Option<Home>,
    opens: Opens,
    /// The page's list in this frame. Escape goes back to it.
    list: Option<FocusHandle>,
    /// The list opened a reader for the keyboard, and this frame draws it.
    entering: bool,
    next: Option<ElementId>,
    preview: Option<ElementId>,
    // A return can outlive the element, for example a value button replaced by its field.
    controls: HashMap<gpui::GlobalElementId, WeakFocusHandle>,
    fields: HashMap<ElementId, Field>,
    writing: Option<Writing>,
    caret_moved: bool,
    /// Who had the keyboard at each input, the latest last.
    trail: Vec<Origin>,
    walks: bool,
    /// The key goes to a panel that can be open already, and Escape there comes back to here.
    returns_here: bool,
    /// The control that the DM left, and the page around it, until the keyboard is back.
    left: Option<(FocusHandle, FocusHandle)>,
    /// This place of the page holds the keyboard for a control that is not drawn yet, for example
    /// while a list loads again.
    waits: Option<FocusHandle>,
    regions: Vec<(SharedString, Bounds<Pixels>)>,
    pressed: Option<SharedString>,
    left_at: HashMap<SharedString, WeakFocusHandle>,
}

impl Drawn {
    /// The trail before the last act that moved the keyboard, and from it on.
    fn last_act(&self) -> (&[Origin], &[Origin]) {
        let at = self.trail.iter().rposition(|held| !held.walked);
        self.trail.split_at(at.unwrap_or(0))
    }

    fn stays(&self, held: &Origin, window: &Window) -> bool {
        let left = self.left.as_ref().map(|(_, control)| control);
        held.focus.is_rendered(window)
            && !left.is_some_and(|left| held.focus.contains(left, window))
    }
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
    note_holder(window, cx);
    drawn(window, cx, |d| {
        d.back.clear();
        d.regions.clear();
        d.home = None;
        d.list = None;
        d.caret_moved = false;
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

/// A field keeps its own id when a resize or a panel changes its path.
/// The opener can move twice while the panel holds the keyboard.
pub(super) fn field(
    id: &ElementId,
    handle: &FocusHandle,
    caret: Caret,
    words: Option<&SharedString>,
    window: &Window,
    cx: &mut App,
) -> Option<Caret> {
    let holder = window.focused(cx);
    drawn(window, cx, |d| {
        let mut opener = false;
        for (_, target, name) in &mut d.back {
            if name.as_ref() == Some(id) {
                *target = handle.clone();
                opener = true;
            }
        }
        for held in &mut d.trail {
            if held.field.as_ref() == Some(id) {
                held.focus = handle.clone();
                opener = true;
            }
        }
        let field = d.fields.entry(id.clone()).or_insert_with(|| Field {
            focus: handle.downgrade(),
            caret: caret.clone(),
            words: None,
        });
        let focused = holder.as_ref() == Some(handle);
        let previous_words = std::mem::replace(&mut field.words, words.cloned());
        if field.focus == *handle {
            d.caret_moved |= focused && field.caret != caret;
            field.caret = caret;
            return None;
        }
        let previous = std::mem::replace(&mut field.focus, handle.downgrade());
        if let Some(holder) = holder.filter(|holder| previous == *holder) {
            d.back.push((holder, handle.clone(), None));
        } else if focused || !opener || words.is_none() || previous_words.as_ref() != words {
            // An explicit focus request or replacement text has its own selection.
            field.caret = caret;
            return None;
        }
        Some(field.caret.clone())
    })
}

/// Whether the caret of the field with the keyboard moved since the last draw.
pub(super) fn caret_moved(window: &Window, cx: &mut App) -> bool {
    drawn(window, cx, |d| d.caret_moved)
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

/// The page that opens places the keyboard itself, in its first frame with no dialog in front.
pub(crate) fn opens(window: &Window, cx: &mut App) {
    drawn(window, cx, |d| d.opens = Opens::InThisFrame);
}

pub(crate) fn opening(window: &Window, cx: &mut App) -> bool {
    drawn(window, cx, |d| d.opens != Opens::No)
}

/// Notes who has the keyboard, at each frame and before each input. The button of an open menu
/// stands for the menu.
fn note_holder(window: &Window, cx: &mut App) {
    let menu = super::menu::any_open(window, cx).then(|| super::menu::opener(window, cx));
    let Some(now) = menu.unwrap_or_else(|| window.focused(cx)) else {
        return;
    };
    let walked = drawn(window, cx, |d| {
        let last = d.trail.last().map(|last| &last.focus);
        let known = Some(&now) == last
            || d.waits.as_ref() == Some(&now)
            || d.left.as_ref().is_some_and(|(page, _)| *page == now);
        (!known).then(|| std::mem::take(&mut d.walks))
    });
    let stays = |_: &bool| now.is_rendered(window) && !no_return(window, cx);
    let Some(walked) = walked.filter(stays) else {
        return;
    };
    let here = Origin::here(window, cx).filter(|here| here.focus == now);
    drawn(window, cx, |d| {
        let mut here = here.unwrap_or_else(|| Origin {
            walked: true,
            form: d.trail.last().is_some_and(|last| last.form),
            ..Origin::control(&now)
        });
        here.walked |= walked;
        // A press on a control only lends it the keyboard of a DM who is writing.
        let words = d.trail.last().is_some_and(|last| last.writing);
        here.lent = words && d.writing.is_some() && !here.writing;
        let returns_here = std::mem::take(&mut d.returns_here);
        if let Some(at) = d.trail.iter().position(|held| held.focus == now) {
            (here.walked, here.lent) = (d.trail[at].walked, d.trail[at].lent);
            match returns_here {
                true => drop(d.trail.remove(at)),
                false => d.trail.truncate(at),
            }
        } else if d.trail.len() == TRAIL {
            d.trail.remove(0);
        }
        d.trail.push(here);
    });
}

pub(crate) fn before_key(key: &gpui::Keystroke, window: &Window, cx: &mut App) {
    drawn(window, cx, |d| d.writing = None);
    note_holder(window, cx);
    let walks = matches!(&*key.key, "tab" | "up" | "down" | "left" | "right" | "f6");
    drawn(window, cx, |d| {
        (d.left, d.waits, d.walks, d.returns_here) = (None, None, walks, false)
    });
}

/// This key opens a panel, or goes to the open one. Escape there comes back to where the DM is now.
pub(crate) fn returns_here(window: &Window, cx: &mut App) {
    drawn(window, cx, |d| d.returns_here = true);
}

/// This key shows again what the DM left open, and moves them there.
pub(crate) fn walks(window: &Window, cx: &mut App) {
    drawn(window, cx, |d| d.walks = true);
}

/// A visit can restore focus by field id. Its page decides where typing
/// starts. Only moves on the same page carry the previous selection.
pub(crate) fn forget(window: &Window, cx: &mut App) {
    drawn(window, cx, |d| {
        d.trail.clear();
        d.fields.clear();
        d.writing = None;
        d.waits = None;
    });
}

/// The DM leaves a control that can stay, such as the field of a form: the control of `page` that
/// had the keyboard before it gets it back.
pub(crate) fn leave(page: &FocusHandle, window: &mut Window, cx: &mut App) {
    if let Some(here) = window.focused(cx) {
        drawn(window, cx, |d| d.left = Some((page.clone(), here)));
    }
    window.focus(page, cx);
}

/// The control with the keyboard went away, and the form around it. With `closed`, a whole panel or
/// a dialog went. The keyboard goes back to where it was before, or to the text where the DM wrote
/// when they pressed that control.
pub(crate) fn before_form(closed: bool, window: &Window, cx: &mut App) -> Option<FocusHandle> {
    found(window, cx, |d| {
        let (before, act) = d.last_act();
        let first = act.first().filter(|act| act.form || act.writing);
        let form = first.is_some_and(|act| !act.focus.is_rendered(window));
        let before = match (closed, form || d.left.is_some()) {
            (true, _) => &*d.trail,
            (_, true) => before,
            _ => return None,
        };
        let mut held = (0..before.len()).rev().flat_map(|at| {
            // A link can keep the keyboard until the DM walks into the panel. In that
            // case the link is the opener, even when the DM was writing before the click.
            let moved = closed && before.get(at + 1).is_some_and(|next| next.walked);
            let words = before[..at].last().filter(|_| before[at].lent && !moved);
            words.into_iter().chain([&before[at]])
        });
        held.find(|held| d.stays(held, window))
    })
}

/// The control with the keyboard went away, and no form. The one that an act took the keyboard from
/// gets it back, in the same `part` of the window. The next letters go into no text that the DM left.
pub(crate) fn before_act(part: &FocusHandle, window: &Window, cx: &mut App) -> Option<FocusHandle> {
    let near = |held: &&Origin| !held.text && part.contains(&held.focus, window);
    found(window, cx, |d| {
        let before = d.last_act().0.last();
        before.filter(near).filter(|held| d.stays(held, window))
    })
}

/// As `before_act`, else the latest one that is still drawn.
pub(crate) fn before_lost(
    part: &FocusHandle,
    window: &Window,
    cx: &mut App,
) -> Option<FocusHandle> {
    let near = |held: &&Origin| !held.text && part.contains(&held.focus, window);
    before_act(part, window, cx).or_else(|| {
        found(window, cx, |d| {
            let mut held = d.trail.iter().rev().filter(near);
            held.find(|held| d.stays(held, window))
        })
    })
}

fn found(
    window: &Window,
    cx: &mut App,
    held: impl FnOnce(&Drawn) -> Option<&Origin>,
) -> Option<FocusHandle> {
    let target = drawn(window, cx, |d| held(d).map(|held| held.focus.clone()))?;
    super::focus::restored(&target, window, cx);
    Some(target)
}

/// The closing button can stay on screen, as it does in the rail. Give the
/// opener the keyboard after layout, or its page if the opener is gone.
pub(crate) fn return_from_panel(
    from: Option<Origin>,
    page: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) {
    let owner = window.focused(cx).unwrap_or_else(|| page.clone());
    if let Some(here) = from {
        here.resume(&owner, window, cx);
    }
    Origin::control(page).resume(&owner, window, cx);
    window.defer(cx, move |window, cx| {
        if owner.is_focused(window)
            && let Some(target) = back(window, cx)
        {
            window.focus(&target, cx);
        }
    });
}

/// The act's own rendered control wins. Otherwise a closing form or a
/// returning visit can give the keyboard back. A missing opener is skipped.
pub(crate) fn back(window: &Window, cx: &mut App) -> Option<FocusHandle> {
    let now = window.focused(cx).filter(|focus| focus.is_rendered(window));
    let asks = |owner: &FocusHandle| now.as_ref().is_none_or(|now| now == owner);
    let (target, left) = drawn(window, cx, |d| {
        let mut back = d.back.iter();
        let target = back.find(|(owner, to, _)| asks(owner) && to.is_rendered(window));
        let left = d.left.as_ref().map(|(page, _)| page.clone());
        (target.map(|(_, to, _)| to.clone()), left)
    });
    let Some(target) = target else {
        let page = left.filter(asks)?;
        let before = before_form(false, window, cx);
        let before = before.or_else(|| before_lost(&page, window, cx));
        drawn(window, cx, |d| d.left = None);
        return before;
    };
    super::focus::restored(&target, window, cx);
    Some(target)
}

/// The page takes the keyboard of a control that went away, and keeps it until a control of the trail
/// is drawn again or the DM acts. A page that just opened has no trail.
fn wait_on(at: &FocusHandle, window: &Window, cx: &mut App) {
    drawn(window, cx, |d| {
        let gone = d
            .trail
            .last()
            .is_some_and(|last| !last.focus.is_rendered(window));
        d.waits = gone.then(|| at.clone());
    });
}

/// Give an empty page its first Tab stop when its list or document is absent.
pub(crate) fn settle(page: &FocusHandle, window: &mut Window, cx: &mut App) {
    let page = page.clone();
    // This page passes the keyboard on, so it is no place to go back to.
    drawn(window, cx, |d| d.trail.retain(|held| held.focus != page));
    let before = window.focused(cx);
    let enter = requested(&READER.into(), window, cx);
    drawn(window, cx, |d| d.entering = enter);
    window.defer(cx, move |window, cx| {
        let raised = super::layer::raised_drawn(window, cx);
        // An input or another control may already have taken the keyboard since this draw.
        let now = window.focused(cx);
        drawn(window, cx, |d| {
            d.opens = match d.opens {
                Opens::No => Opens::No,
                _ if raised => Opens::BehindDialog,
                Opens::BehindDialog if now != before => Opens::BehindDialog,
                _ => Opens::No,
            };
        });
        if now != before {
            return;
        }
        if let Some(target) = back(window, cx) {
            window.focus(&target, cx);
            return;
        }
        if raised {
            return;
        }
        let start = now.filter(|now| *now != page && now.is_rendered(window));
        let waits = !enter && start.is_some() && drawn(window, cx, |d| d.waits == start);
        if waits {
            let before = before_form(false, window, cx);
            if let Some(target) = before.or_else(|| before_lost(&page, window, cx)) {
                return window.focus(&target, cx);
            }
        }
        if !enter {
            if start.is_some() && !waits {
                return;
            }
            match drawn(window, cx, |d| d.home.take()) {
                Some(Home::Control(home)) if page.contains(&home, window) => {
                    if start.as_ref() != Some(&home) {
                        #[cfg(test)]
                        super::probe::note_landed("home");
                        wait_on(&home, window, cx);
                        window.focus(&home, cx);
                    }
                    return;
                }
                _ if waits => return,
                Some(Home::Action(act)) => {
                    #[cfg(test)]
                    super::probe::note_landed("home act");
                    return act(window, cx);
                }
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
                && !no_return(window, cx)
                && (!enter || super::field::in_context(READER, window))
            {
                #[cfg(test)]
                super::probe::note_landed(if enter { "reader" } else { "first" });
                return if !enter {
                    wait_on(&now, window, cx);
                };
            }
            first.get_or_insert(now);
        }
        if let Some(first) = start.or(first) {
            #[cfg(test)]
            super::probe::note_landed("first");
            window.focus(&first, cx);
        }
    });
}

pub(crate) fn before_press(event: &gpui::MouseDownEvent, window: &mut Window, cx: &mut App) {
    note_holder(window, cx);
    drawn(window, cx, |d| (d.waits, d.returns_here) = (None, false));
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
        let writing = Origin::here(window, cx)
            .filter(Origin::writing)
            .map(|here| {
                if super::field::in_context(RUN_PAGE, window) {
                    Writing::Fight(here)
                } else {
                    Writing::Elsewhere
                }
            });
        // Opening a spell and following its link are two presses in one visit.
        let reference = super::field::in_context(RUN_REFERENCE, window);
        drawn(window, cx, |d| {
            if !reference || !matches!(d.writing, Some(Writing::Fight(_))) {
                d.writing = writing;
            }
            d.walks = true;
        });
    }
}

/// A nested button can take the keyboard before its menu opens.
pub(super) fn writing_beside_fight(window: &Window, cx: &App) -> bool {
    super::layer::get(window, cx)
        .is_some_and(|layer| matches!(layer.panes.writing, Some(Writing::Elsewhere)))
}

/// The release is an act of the pressed control, and what it opens is no walk of the DM.
pub(crate) fn before_release(_: &gpui::MouseUpEvent, window: &mut Window, cx: &mut App) {
    note_holder(window, cx);
    drawn(window, cx, |d| d.walks = false);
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

pub(super) fn keyboard_pane_of(window: &Window) -> Option<SharedString> {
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
