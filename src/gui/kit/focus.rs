use super::reveal::Align;
use crate::gui::theme::{FOCUS_WIDTH, RADIUS_CONTROL, S, XS, colors};
use gpui::{
    App, Bounds, Div, ElementId, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    Pixels, Stateful, Styled, WeakFocusHandle, Window,
};
use std::time::{Duration, Instant};

/// Letters that follow each other within this time are one word.
const WORD: Duration = Duration::from_secs(1);

/// Letters that find a row. `note_focus` ends the word when the keyboard leaves the row that they
/// found, or when the DM uses the mouse. Any other key in the list ends it too.
struct Word {
    letters: String,
    until: Instant,
    on: Option<WeakFocusHandle>,
}

/// Goes to the row whose words start with the letters typed now, or whose name after its kind does,
/// as in `Package · Ashen`. One letter again and again goes through its rows. A space is a letter only
/// while a row goes on with it, as `Ashen Marches` does. The answer is whether the key was a letter.
pub fn type_ahead<S: AsRef<str>>(
    key: &gpui::Keystroke,
    at: usize,
    rows: &[FocusHandle],
    words: impl Fn(usize) -> S,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let go = |row: usize, window: &mut Window, cx: &mut App| {
        if let Some(row) = rows.get(row) {
            window.focus(row, cx);
        }
    };
    typed_row(key, at, rows.len(), words, go, window, cx)
}

/// The same for rows that are not drawn: `go` gets the row.
pub(super) fn typed_row<S: AsRef<str>>(
    key: &gpui::Keystroke,
    at: usize,
    count: usize,
    words: impl Fn(usize) -> S,
    go: impl FnOnce(usize, &mut Window, &mut App),
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let kept = super::layer::of(window, cx).focus.word.take();
    let name = if key.key == "space" { " " } else { &key.key };
    let mut chars = key.key_char.as_deref().unwrap_or(name).chars();
    let typed = chars.next().filter(|c| c.is_alphanumeric() || *c == ' ');
    let Some(typed) = typed.filter(|_| chars.next().is_none()) else {
        return false;
    };
    let letter: String = typed.to_lowercase().collect();
    let now = cx.background_executor().now();
    let before = kept.filter(|word| now < word.until && word.letters != letter);
    let find = |typed: &str, from: usize| {
        let starts = |&row: &usize| {
            let words = words(row).as_ref().to_lowercase();
            let named = words.split_once(" · ").map(|(_, name)| name);
            let mut starts = [Some(words.as_str()), named].into_iter().flatten();
            starts.any(|words| {
                let words = words.trim_start_matches(|c: char| !c.is_alphanumeric());
                words.starts_with(typed)
            })
        };
        (from..count + from)
            .map(|step| (at + step) % count)
            .find(starts)
    };
    let word = before.map(|word| word.letters + &letter);
    let whole = word.and_then(|word| Some((find(&word, 0)?, word)));
    if typed == ' ' && whole.is_none() {
        return false;
    }
    let (row, letters) = whole.unwrap_or_else(|| (find(&letter, 1).unwrap_or(at), letter));
    go(row, window, cx);
    super::layer::of(window, cx).focus.word = Some(Word {
        letters,
        until: now + WORD,
        on: window.focused(cx).map(|focus| focus.downgrade()),
    });
    true
}

/// Cuts the content that is too wide. The ring and the ground of a link or a button at the text edge
/// start `XS` before its words, so the cut does too.
pub fn cut_past_ring<E: Styled>(element: E) -> E {
    element.ml(-XS).pl(XS).overflow_x_hidden()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ring {
    Border,
    Reading,
    OnAccent,
    Edge,
    None,
}

impl Ring {
    pub(super) fn stroke(self) -> Div {
        let c = colors();
        match self {
            // A reader starts at its text edge. Keep the stroke in the gutter.
            Self::Reading => stroke(c.focus).w_auto().left(-XS).right_0(),
            Self::OnAccent => stroke(c.on_accent),
            _ => stroke(c.focus),
        }
    }
}

#[derive(Default)]
pub(super) struct Seen {
    last: Option<WeakFocusHandle>,
    restored: Option<WeakFocusHandle>,
    arrived: bool,
    due: bool,
    again: bool,
    page_ask: Option<(Bounds<Pixels>, Align)>,
    word: Option<Word>,
    in_view: Option<WeakFocusHandle>,
    /// Last clear bottom edge while the focused one-line field was in view.
    field_bottom: Option<Pixels>,
    /// The press that goes on now does not move the keyboard.
    pub(super) stays: bool,
}

pub fn note_focus(window: &Window, cx: &mut App) {
    let now = window.focused(cx);
    let seen = &mut super::layer::of(window, cx).focus;
    let moved = match (&seen.last, &now) {
        (Some(last), Some(now)) => last != now,
        (None, None) => false,
        _ => true,
    };
    let again = std::mem::take(&mut seen.again);
    seen.last = now.as_ref().map(FocusHandle::downgrade);
    if moved {
        seen.field_bottom = None;
    }
    seen.arrived = moved && now.is_some();
    let restored = seen.restored.take() == seen.last;
    seen.due = (seen.arrived && !restored || again) && window.last_input_was_keyboard();
    let keyboard = window.last_input_was_keyboard();
    seen.word.take_if(|word| !keyboard || word.on != seen.last);
    seen.page_ask = None;
    seen.in_view = None;
}

/// Returning to a control keeps the pane's place. A list still shows its active row.
pub fn restored(focus: &FocusHandle, window: &Window, cx: &mut App) {
    #[cfg(feature = "test-support")]
    super::probe::note_landed("back");
    super::layer::of(window, cx).focus.restored = Some(focus.downgrade());
}

pub(super) fn arrived(focus: &FocusHandle, window: &Window, cx: &App) -> bool {
    focus.is_focused(window)
        && super::layer::get(window, cx).is_some_and(|state| state.focus.arrived)
}

/// A jump must reveal its new control even when a mouse click sent it there.
pub fn jump(focus: &FocusHandle, window: &mut Window, cx: &mut App) {
    window.focus(focus, cx);
    super::layer::of(window, cx).focus.due = true;
}

pub(super) fn show_again(window: &mut Window, cx: &mut App) {
    super::layer::of(window, cx).focus.again = true;
    window.refresh();
}

pub(super) fn note_page_ask(ask: (Bounds<Pixels>, Align), window: &Window, cx: &mut App) {
    super::layer::of(window, cx).focus.page_ask = Some(ask);
}

/// A part of `area` asks in this frame to be in view.
pub fn page_asks_in(area: Bounds<Pixels>, window: &Window, cx: &App) -> bool {
    let ask = super::layer::get(window, cx).and_then(|state| state.focus.page_ask);
    ask.is_some_and(|(bounds, _)| area.intersects(&bounds))
}

pub(super) fn take_page_ask(
    target: Bounds<Pixels>,
    window: &Window,
    cx: &mut App,
) -> Option<Align> {
    let seen = &mut super::layer::of(window, cx).focus;
    let (_, align) = seen.page_ask.filter(|(bounds, _)| *bounds == target)?;
    seen.page_ask = None;
    Some(align)
}

pub fn due(focus: &FocusHandle, window: &Window, cx: &App) -> bool {
    focus.is_focused(window) && super::layer::get(window, cx).is_some_and(|state| state.focus.due)
}

pub fn own_handle(id: &ElementId, window: &mut Window, cx: &mut App) -> FocusHandle {
    window
        .use_keyed_state(
            ElementId::NamedChild(std::sync::Arc::new(id.clone()), "focus".into()),
            cx,
            |window, cx| {
                window.with_global_id(id.clone(), |key, window| {
                    super::pane_step::control(key, window, cx)
                })
            },
        )
        .read(cx)
        .clone()
}

pub fn own_stop(id: &ElementId, window: &mut Window, cx: &mut App) -> FocusHandle {
    own_handle(id, window, cx).tab_stop(true)
}

/// On this frame, give this stop the keyboard only if the whole control fits.
/// The caller supplies the usual initial focus as a fallback.
pub fn restore_if_visible(focus: &FocusHandle, window: &Window, cx: &mut App) {
    super::layer::of(window, cx).focus.in_view = Some(focus.downgrade());
}

pub fn tab_stop<E>(element: E, focus: &FocusHandle, ring: Ring, window: &Window, cx: &App) -> E
where
    E: InteractiveElement + Styled + ParentElement,
{
    let shown = focus.is_focused(window) && window.last_input_was_keyboard();
    let due = due(focus, window, cx);
    let element = tab_stop_due(element, focus, if shown { ring } else { Ring::None }, due);
    let element = match shown {
        true => element.child(super::results::keep_clear_of_keyboard(due)),
        false => element,
    };
    let restore = super::layer::get(window, cx)
        .and_then(|layer| layer.focus.in_view.as_ref())
        .is_some_and(|wanted| wanted == focus);
    let element = if restore {
        let focus = focus.clone();
        element.child(super::on_prepaint(move |bounds, window, cx| {
            if super::fully_visible(bounds, window) {
                window.focus(&focus, cx);
                restored(&focus, window, cx);
                super::refresh_next_frame(window);
            }
        }))
    } else {
        element
    };
    // Tests: where the control with the keyboard is, each frame (`probe::focused`).
    #[cfg(feature = "test-support")]
    let element = if focus.is_focused(window) {
        element.child(probe_focused())
    } else {
        element
    };
    element
}

#[cfg(feature = "test-support")]
pub(crate) fn probe_focused() -> impl IntoElement {
    super::on_prepaint(|bounds, window, _| {
        super::probe::note_focused(bounds, window.content_mask().bounds)
    })
}

pub fn stop(element: Stateful<Div>, id: ElementId, focus: Option<FocusHandle>, ring: Ring) -> Stop {
    Stop {
        element,
        id,
        focus,
        ring,
    }
}

#[derive(IntoElement)]
pub struct Stop {
    element: Stateful<Div>,
    id: ElementId,
    focus: Option<FocusHandle>,
    ring: Ring,
}

impl gpui::RenderOnce for Stop {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = match self.focus {
            Some(focus) => focus,
            None => own_stop(&self.id, window, cx),
        };
        tab_stop(self.element, &focus, self.ring, window, cx)
    }
}

pub(super) fn stroke(color: gpui::Hsla) -> Div {
    gpui::div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .rounded(RADIUS_CONTROL)
        .border(FOCUS_WIDTH)
        .border_color(color)
}

pub fn tab_stop_due<E>(element: E, focus: &FocusHandle, ring: Ring, due: bool) -> E
where
    E: InteractiveElement + Styled + ParentElement,
{
    let mut element = element
        .track_focus(focus)
        .on_any_mouse_down(|_, window, cx| {
            // The control draws the press before this, and takes the keyboard after it.
            if super::layer::of(window, cx).focus.stays {
                window.prevent_default();
            }
        });
    if due {
        element = element.child(ask_to_be_seen());
    }
    match ring {
        Ring::Border | Ring::Reading | Ring::OnAccent => element.child(ring.stroke()),
        Ring::Edge => element.focus_visible(|s| s.border_color(colors().focus)),
        Ring::None => element,
    }
}

pub fn field_ask(focus: &FocusHandle, window: &Window, cx: &App) -> Option<impl IntoElement> {
    due(focus, window, cx).then(ask_to_be_seen)
}

/// A footer can shrink the column before the window notice takes its place above it.
/// Follow both moves, but let the DM scroll away from the field.
pub(super) fn keep_field_visible() -> impl IntoElement {
    super::on_prepaint(|mut field, window, cx| {
        let mut view = window.content_mask().bounds;
        // A result over the other column leaves this field clear.
        view.origin.x = field.left();
        view.size.width = field.size.width;
        let bottom = view.bottom() - super::results::over(view, window, cx);
        let seen = &mut super::layer::of(window, cx).focus;
        let covered = field.bottom() > bottom && seen.field_bottom.is_some_and(|old| bottom < old);
        let visible = field.top() >= view.top() && field.bottom() <= bottom;
        seen.field_bottom = (visible || covered).then_some(bottom);
        if covered {
            field.size.height += S;
            super::reveal::ask(field, Align::Least, window, cx);
        }
    })
}

fn ask_to_be_seen() -> impl IntoElement {
    #[cfg(feature = "test-support")]
    super::probe::note_reveal();
    super::on_prepaint(|bounds, window, cx| {
        if window.last_input_was_keyboard() {
            window.request_autoscroll(bounds);
        } else {
            super::reveal::ask(bounds, Align::Least, window, cx);
        }
    })
}
