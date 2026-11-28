//! A text link (`design::link`, `small_link`, `wrapped_link`): accent words with an underline that
//! turn to the focus colour on hover, for a move to another place (`Open this session`, `Show all
//! events`, a note's name, a file). A link never changes data; an act that does is a quiet
//! `Button`. Its target is at least `XL` wide and `MIN_TARGET` high, so two short links side by
//! side never share a press area.
use super::{OnClick, button::element_name, target, tooltip::tip};
use crate::gui::theme::{FOCUS_WIDTH, MIN_TARGET, RADIUS_CONTROL, Type, TypeExt, XL, colors};
use gpui::{
    App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::*,
};
use std::rc::Rc;

/// A link of `Body` words on one line (`.small()` for `Small`, `.wrap()` for words of unknown
/// length).
///
/// ```ignore
/// kit::Link::new("open-session", "Open this session")
///     .on_click(cx.listener(|root, _, _, cx| { …; cx.notify() }))
/// ```
#[derive(IntoElement)]
pub struct Link {
    id: ElementId,
    words: SharedString,
    ty: Type,
    wrap: bool,
    hint: Option<SharedString>,
    name: Option<SharedString>,
    on_click: Option<OnClick>,
    /// The caller's focus handle, the reveal it carries while it takes the keyboard, and its
    /// harness name while it shows the ring (`keyboard`).
    keyboard: Option<(
        gpui::FocusHandle,
        Option<gpui::AnyElement>,
        Option<SharedString>,
    )>,
}

/// The press under way on a reader target: where it went down, and whether it can still be a
/// click. One record for the window, as one pointer presses at a time.
#[derive(Default)]
struct Held(Option<(gpui::Point<gpui::Pixels>, bool)>);

impl gpui::Global for Held {}

/// GPUI's drag threshold (`elements/div.rs`): a press that goes farther is not a click.
const CLICK_LIMIT: f32 = 2.0;

fn within(from: gpui::Point<gpui::Pixels>, to: gpui::Point<gpui::Pixels>) -> bool {
    let moved = to - from;
    (f32::from(moved.x).powi(2) + f32::from(moved.y).powi(2)).sqrt() <= CLICK_LIMIT
}

/// A reader target (a link, a roll number, a tile, a figure): its mouse-down starts a press
/// (`press_started`), which `is_press` decides on at the release.
pub trait PressTarget: InteractiveElement + Sized {
    fn press_target(self) -> Self {
        self.on_mouse_down(gpui::MouseButton::Left, |event, _, cx| {
            press_started(event, cx);
        })
    }
}

impl<T: InteractiveElement + Sized> PressTarget for T {}

/// A press goes down on a reader target: it is recorded. A double or triple click on a target is
/// one click: only its first press can act.
pub fn press_started(event: &gpui::MouseDownEvent, cx: &mut App) {
    if event.button != gpui::MouseButton::Left {
        return;
    }
    cx.set_global(Held(Some((event.position, event.click_count <= 1))));
}

/// The press under way stops being a click: the words under it changed.
pub fn cancel_press(cx: &mut App) {
    if let Some(held) = cx.try_global::<Held>()
        && held.0.is_some()
    {
        cx.set_global(Held(None));
    }
}

/// Whether a click on a reader target acts, decided over the whole press: a key (Enter, Space)
/// or a tap acts; a mouse click acts only when its press went down on a target as the first
/// click of its count, never moved more than the click limit from where it went down (also if it
/// came back), never left the window, and came up as a single click (`press_watch` follows it).
/// So a drag, a double or triple click past its first, and a press whose words changed follow no
/// link, roll no dice, arm no tile and open no figure. One rule for every reader target.
pub fn is_press(event: &ClickEvent, cx: &mut App) -> bool {
    match event {
        ClickEvent::Mouse(mouse) => {
            let held = cx.try_global::<Held>().and_then(|held| held.0);
            cx.set_global(Held(None));
            held.is_some_and(|(at, clean)| {
                clean && mouse.up.click_count <= 1 && within(at, mouse.up.position)
            })
        }
        ClickEvent::Keyboard(_) | ClickEvent::Touch(_) => true,
    }
}

/// Follows the press under way through the whole window (the root draws it once): a move past
/// the click limit, or the pointer leaving the window, ends its chance to be a click.
pub fn press_watch() -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        |_, _, window, _| {
            window.on_mouse_event(|event: &gpui::MouseMoveEvent, phase, _, cx| {
                if phase.capture()
                    && let Some(Held(Some((at, true)))) = cx.try_global::<Held>()
                    && !within(*at, event.position)
                {
                    let at = *at;
                    cx.set_global(Held(Some((at, false))));
                }
            });
            window.on_mouse_event(|_: &gpui::MouseExitEvent, phase, _, cx| {
                if phase.capture()
                    && let Some(Held(Some((at, true)))) = cx.try_global::<Held>()
                {
                    let at = *at;
                    cx.set_global(Held(Some((at, false))));
                }
            });
        },
    )
    .absolute()
    .size_0()
}

/// `link(id, "Show file").on_click(…)`: the same as `Link::new`.
pub fn link(id: impl Into<ElementId>, words: impl Into<SharedString>) -> Link {
    Link::new(id, words)
}

impl Link {
    pub fn new(id: impl Into<ElementId>, words: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            words: words.into(),
            ty: Type::Body,
            wrap: false,
            hint: None,
            name: None,
            on_click: None,
            keyboard: None,
        }
    }

    /// `Small` words (a link in a row's detail or a message's file line).
    pub fn small(mut self) -> Self {
        self.ty = Type::Small;
        self
    }

    /// The words wrap at the column's edge (`design::wrapped_link`): a note's name, a path, a
    /// check's line, whose length the app does not choose.
    pub fn wrap(mut self) -> Self {
        self.wrap = true;
        self
    }

    /// Words on hover (a path).
    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// The accessible name, when it says more than the words. The harness finds the link by it
    /// too.
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// A link whose keyboard its reader keeps: `focus` is its tab stop (in place of the
    /// link's own), `reveal` brings it into the reader's view in the frame it takes the keyboard,
    /// and `ring` names it for the harness while it shows the ring.
    pub fn keyboard(
        mut self,
        focus: gpui::FocusHandle,
        reveal: Option<gpui::AnyElement>,
        ring: Option<SharedString>,
    ) -> Self {
        self.keyboard = Some((focus, reveal, ring));
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Link {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let c = colors();
        let name = self.name.clone().unwrap_or_else(|| self.words.clone());
        let mut link = div()
            .id(self.id.clone())
            .flex()
            .items_center()
            .min_h(MIN_TARGET)
            .min_w(XL)
            .rounded(RADIUS_CONTROL)
            .ty(self.ty)
            .text_color(c.accent)
            .underline()
            .cursor_pointer()
            .hover(|s| s.text_color(c.focus))
            .role(gpui::Role::Link)
            .focus_visible(|s| s.border(FOCUS_WIDTH).border_color(c.focus))
            .aria_label(name.clone());
        let mut ring = None;
        link = match self.keyboard {
            Some((focus, reveal, named)) => {
                ring = named;
                link.track_focus(&focus).children(reveal)
            }
            None => link.focusable().tab_stop(true),
        };
        link = if self.wrap {
            // GPUI measures a text's smallest width as its whole line, so in a row a wrapped
            // link's words would never give way: the link and its words may shrink to the room
            // left beside the row's other parts, and the words wrap there.
            link.min_w_0()
                .flex_shrink_1()
                .child(div().min_w_0().child(self.words.clone()))
        } else {
            link.flex_none()
                .whitespace_nowrap()
                .child(self.words.clone())
        };
        let mut link = {
            let shown = link;
            #[cfg(test)]
            let shown = super::shown_text(shown, &self.words);
            shown
        };
        if let Some(hint) = self.hint {
            link = link.tooltip(tip(hint));
        }
        if let Some(on_click) = self.on_click {
            link = link.press_target().on_click(move |event, window, cx| {
                if is_press(event, cx) {
                    on_click(event, window, cx);
                }
            });
        }
        let link = match self.name.filter(|name| *name != self.words) {
            Some(name) => target(link, name),
            None => link,
        };
        let link = target(link, self.words);
        let link = match ring {
            Some(ring) => target(link, ring),
            None => link,
        };
        target(link, element_name(&self.id))
    }
}
