//! The card of a link to a campaign or Library object: after the pointer rests on the link, or
//! the keyboard stays on it, for `WAIT`, a small raised card shows where the link goes
//! (`lookup::card::Destination`, the value its press opens): the object's name and kind, its
//! main facts and its first line, or a spell’s full description.
//!
//! The card belongs to the link parts: an object link (`kit::Link::object`) and every note link
//! and bold name the Reader's Markdown draws call [`prepare`], [`hook`] and [`layer`]. No page
//! draws a card or decides what a link's hover shows.
//!
//! The window owns the card (`Owner`, a field of the window's root): its state, its wait, and
//! what the last frame drew. The card ends when its link is not drawn, when the card could not
//! be drawn (its link scrolled out of its room), when the window stops being the active one,
//! when its link's destination changes, when the pointer or the keyboard leaves the link and
//! its spell card, at an outside press, while a menu is open, and at Escape. Escape is taken only
//! for a card the last frame drew.
//!
//! A spell tile already knows its rules, including any changes for this cast. It supplies
//! that display directly and keeps its own press, keyboard handling and action hint.
//!
//! Cost: a link gives only its destination; nothing is read from the index before the wait
//! ends, and the card's words are made once per show. The card opens on the kit's layer
//! (`kit::layer::passive`) from the link's whole box (every line of a wrapped link), so it
//! covers no part of the link: under it, or above it near the room's bottom, inside its room.
//! A spell can scroll within that room. The card takes no part in Ctrl+F's find.
use super::layer;
use crate::gui::theme::{
    HAIRLINE_WIDTH, RADIUS_LAYER, READER_MEASURE, S, TOOLTIP_WIDTH, Type, XS, colors,
};
pub use crate::lookup::card::Destination;
use crate::lookup::card::{Card, LINK_MANY, LINK_MISSING};
use gpui::{
    AnyElement, App, Bounds, ElementId, FocusHandle, IntoElement, ParentElement, Pixels,
    ScrollHandle, Stateful, Styled, Task, Window, WindowId, div, prelude::*,
};
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::Duration;

/// How long the pointer rests on a link, or the keyboard stays on it, before its card shows.
pub const WAIT: Duration = Duration::from_millis(500);

/// A link resolves once after the wait. A tile keeps the exact spell from its sheet or
/// creature, even when another source has the same name.
#[derive(Clone, Debug, PartialEq)]
pub enum Subject {
    Link(Destination),
    Spell {
        name: String,
        display: std::sync::Arc<crate::library::reader::SpellDisplay>,
        preview: super::spell::Preview,
    },
}

/// What brought the card: it ends when that leaves the link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    Pointer,
    Keyboard,
}

/// The card of one window. One link at a time has it. `under`: the link's boxes the pointer is
/// on (a wrapped link has one per line); a card the pointer brought ends at the next frame once
/// it is on none, so the pointer moving from one line of the link to the next keeps it, whether
/// it leaves the one before it comes to the other or after.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Idle,
    /// The wait runs for this link.
    Waiting {
        link: ElementId,
        cause: Cause,
        to: Subject,
        under: Vec<ElementId>,
    },
    /// The card shows, with what it says. `checked`: a frame has started since it was made, so
    /// whether the last frame drew it counts.
    Shown {
        link: ElementId,
        cause: Cause,
        to: Subject,
        card: Rc<Card>,
        under: Vec<ElementId>,
        checked: bool,
    },
    /// Escape or a press hid it: it stays hidden while the same link keeps the pointer or the
    /// keyboard.
    Hidden {
        link: ElementId,
        cause: Cause,
        under: Vec<ElementId>,
    },
}

/// What happens to a window's card.
#[derive(Debug)]
pub enum Move {
    /// The pointer came to the box `at` of the link, or the keyboard came to the link.
    Enter {
        link: ElementId,
        at: ElementId,
        cause: Cause,
        to: Subject,
    },
    /// The pointer left the box `at` of the link, or the keyboard left the link.
    Leave {
        link: ElementId,
        at: ElementId,
        cause: Cause,
    },
    /// The wait for `link` ended.
    Waited { link: ElementId },
    /// The card was made for the waiting link or refreshed for a changed note.
    Made { card: Card },
    /// Escape: `drawn` when the last frame drew the card.
    Escape { drawn: bool },
    /// A press of any button, anywhere, or the link was followed.
    Press,
    /// A frame starts: whether the last frame drew the card's link and the card, and whether
    /// the window is the active one.
    Frame {
        link_drawn: bool,
        card_drawn: bool,
        active: bool,
    },
}

/// What the caller does after a move.
#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    Nothing,
    /// Start the wait (and drop any other).
    Wait,
    /// Make the card of the waiting destination.
    Build,
    /// The drawn card changed or went: draw again.
    Redraw,
    /// Escape was taken.
    Taken,
}

impl State {
    fn link(&self) -> Option<&ElementId> {
        match self {
            Self::Idle => None,
            Self::Waiting { link, .. } | Self::Shown { link, .. } | Self::Hidden { link, .. } => {
                Some(link)
            }
        }
    }

    fn cause(&self) -> Option<Cause> {
        match self {
            Self::Idle => None,
            Self::Waiting { cause, .. }
            | Self::Shown { cause, .. }
            | Self::Hidden { cause, .. } => Some(*cause),
        }
    }

    fn under_mut(&mut self) -> Option<&mut Vec<ElementId>> {
        match self {
            Self::Idle => None,
            Self::Waiting { under, .. }
            | Self::Shown { under, .. }
            | Self::Hidden { under, .. } => Some(under),
        }
    }

    /// The pointer brought the card and is on no box of its link.
    fn left(&self) -> bool {
        match self {
            Self::Idle => false,
            Self::Waiting { cause, under, .. }
            | Self::Shown { cause, under, .. }
            | Self::Hidden { cause, under, .. } => *cause == Cause::Pointer && under.is_empty(),
        }
    }

    fn hidden(&self) -> Self {
        match self {
            Self::Waiting {
                link, cause, under, ..
            }
            | Self::Shown {
                link, cause, under, ..
            } => Self::Hidden {
                link: link.clone(),
                cause: *cause,
                // The hidden card has no hover box left to report a leave.
                under: under
                    .iter()
                    .filter(|at| **at != spell_body())
                    .cloned()
                    .collect(),
            },
            other => other.clone(),
        }
    }

    /// The one function for the card's moves.
    pub fn step(&mut self, change: Move) -> Effect {
        let shown = matches!(self, Self::Shown { .. });
        let (next, effect) = match change {
            Move::Enter {
                link,
                at,
                cause,
                to,
            } => {
                if self.link() == Some(&link) {
                    let same = match &*self {
                        Self::Waiting { to: now, .. } | Self::Shown { to: now, .. } => *now == to,
                        _ => true,
                    };
                    if same {
                        // Moving between keyboard and pointer on the same link
                        // keeps its wait, scroll position or Escape dismissal.
                        match self {
                            Self::Waiting { cause: owner, .. }
                            | Self::Shown { cause: owner, .. }
                            | Self::Hidden { cause: owner, .. } => *owner = cause,
                            Self::Idle => unreachable!(),
                        }
                        // Another box of the same link, or the same link again.
                        if cause == Cause::Pointer
                            && let Some(under) = self.under_mut()
                            && !under.contains(&at)
                        {
                            under.push(at);
                        }
                        return Effect::Nothing;
                    }
                }
                let under = match cause {
                    Cause::Pointer => vec![at],
                    Cause::Keyboard => Vec::new(),
                };
                (
                    Self::Waiting {
                        link,
                        cause,
                        to,
                        under,
                    },
                    Effect::Wait,
                )
            }
            Move::Leave { link, at, cause } => {
                if self.link() != Some(&link) {
                    return Effect::Nothing;
                }
                match cause {
                    // Ended at the next frame, unless the pointer is on another box of it.
                    Cause::Pointer => {
                        if let Some(under) = self.under_mut() {
                            under.retain(|now| *now != at);
                        }
                        return if self.left() {
                            Effect::Redraw
                        } else {
                            Effect::Nothing
                        };
                    }
                    Cause::Keyboard if self.cause() == Some(Cause::Keyboard) => {
                        (Self::Idle, Effect::Nothing)
                    }
                    Cause::Keyboard => return Effect::Nothing,
                }
            }
            Move::Waited { link } => {
                return match self {
                    Self::Waiting { link: now, .. } if *now == link => Effect::Build,
                    _ => Effect::Nothing,
                };
            }
            Move::Made { card } => match self {
                Self::Waiting {
                    link,
                    cause,
                    to,
                    under,
                }
                | Self::Shown {
                    link,
                    cause,
                    to,
                    under,
                    ..
                } => (
                    Self::Shown {
                        link: link.clone(),
                        cause: *cause,
                        to: to.clone(),
                        card: Rc::new(card),
                        under: under.clone(),
                        checked: false,
                    },
                    Effect::Redraw,
                ),
                _ => return Effect::Nothing,
            },
            Move::Escape { drawn } => match self {
                Self::Shown { .. } if drawn => (self.hidden(), Effect::Taken),
                // A card the DM did not see: let go, and the key goes on.
                Self::Waiting { .. } | Self::Shown { .. } => (self.hidden(), Effect::Nothing),
                _ => return Effect::Nothing,
            },
            // A press follows the link (or lands elsewhere): its card stays hidden until the
            // pointer or the keyboard lets the link go, so it does not come back over the place
            // the press opened.
            Move::Press => match self {
                Self::Waiting { .. } | Self::Shown { .. } => (self.hidden(), Effect::Nothing),
                _ => return Effect::Nothing,
            },
            Move::Frame {
                link_drawn,
                card_drawn,
                active,
            } => {
                let ends = !active
                    || self.left()
                    || (self.link().is_some() && !link_drawn)
                    || matches!(self, Self::Shown { checked: true, .. } if !card_drawn);
                if ends {
                    (Self::Idle, Effect::Nothing)
                } else {
                    if let Self::Shown { checked, .. } = self {
                        *checked = true;
                    }
                    return Effect::Nothing;
                }
            }
        };
        *self = next;
        match effect {
            Effect::Nothing if shown => Effect::Redraw,
            effect => effect,
        }
    }
}

/// The window's card: its state, its wait, and what the frames drew. The window's root keeps it
/// (`Owner`); it goes with the window.
#[derive(Default)]
pub struct Cards {
    state: State,
    wait: Option<Task<()>>,
    /// Only index-backed cards need to be checked after a content refresh.
    generation: Option<u64>,
    /// A new scroll for each showing of a spell.
    spell: Option<ScrollHandle>,
    /// The card's link was drawn (or the pointer came to it) since the frame being drawn began,
    /// and in the frame before.
    link_now: bool,
    link_last: bool,
    /// The card was painted in the frame being drawn (between frames: the last frame), and in
    /// the frame before.
    card_now: bool,
    card_last: bool,
}

/// The window's card, as its root keeps it.
pub type Owner = Rc<RefCell<Cards>>;

thread_local! {
    /// The window being drawn and its card: the root sets it as its frame starts (`begin_frame`),
    /// so the links it draws find their window's card. A pointer only: the root owns the card.
    static DRAWING: RefCell<Option<(WindowId, Weak<RefCell<Cards>>)>> = const { RefCell::new(None) };
}

#[cfg(test)]
thread_local! {
    /// How many cards were made (a test reads it: a link that is only drawn, or a wait that has
    /// not ended, makes none).
    pub(crate) static BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The card of the window being drawn.
fn drawing(window: &Window) -> Option<Owner> {
    let id = window.window_handle().window_id();
    DRAWING.with(|drawing| {
        let drawing = drawing.borrow();
        let (window, owner) = drawing.as_ref()?;
        (*window == id).then(|| owner.upgrade()).flatten()
    })
}

/// The root's frame starts: the card ends if the last frame did not draw its link or the card,
/// or the window is not the active one; and this window's links find `owner`.
pub fn begin_frame(owner: &Owner, window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    DRAWING.with(|drawing| *drawing.borrow_mut() = Some((id, Rc::downgrade(owner))));
    let change = {
        let mut cards = owner.borrow_mut();
        cards.link_last = std::mem::take(&mut cards.link_now);
        cards.card_last = std::mem::take(&mut cards.card_now);
        Move::Frame {
            link_drawn: cards.link_last,
            card_drawn: cards.card_last,
            active: window.is_window_active() && !super::menu::any_open(window, cx),
        }
    };
    moved(owner, change, window, cx);
}

/// The state of the window's card, for a test.
#[cfg(test)]
pub(crate) fn state(owner: &Owner) -> State {
    owner.borrow().state.clone()
}

/// Move the window's card, and act on what the move asks. Whether Escape was taken.
fn moved(owner: &Owner, change: Move, window: &mut Window, cx: &mut App) -> bool {
    // A link can become available under a still pointer when the index arrives
    // after a right press. Leave the open menu in sole charge of Escape.
    if matches!(change, Move::Enter { .. } | Move::Waited { .. })
        && super::menu::any_open(window, cx)
    {
        return false;
    }
    let effect = {
        let mut cards = owner.borrow_mut();
        // A link the pointer came to was drawn in the last frame.
        let entered = matches!(change, Move::Enter { .. });
        let made = matches!(change, Move::Made { .. });
        let effect = cards.state.step(change);
        if made || !matches!(cards.state, State::Shown { .. }) {
            cards.spell = match &cards.state {
                State::Shown { card, .. } => match &**card {
                    Card::Object(facts) => facts.spell.as_ref().map(|_| ScrollHandle::new()),
                    _ => None,
                },
                _ => None,
            };
        }
        if entered {
            cards.link_now = true;
        }
        if !matches!(cards.state, State::Waiting { .. }) {
            cards.wait = None;
        }
        effect
    };
    match effect {
        Effect::Nothing => {}
        Effect::Taken | Effect::Redraw => window.refresh(),
        Effect::Wait => {
            let Some(link) = owner.borrow().state.link().cloned() else {
                return false;
            };
            let weak = Rc::downgrade(owner);
            let task = window.spawn(cx, async move |cx| {
                cx.background_executor().timer(WAIT).await;
                cx.update(|window, cx| {
                    if let Some(owner) = weak.upgrade() {
                        moved(&owner, Move::Waited { link }, window, cx);
                    }
                })
                .ok();
            });
            owner.borrow_mut().wait = Some(task);
        }
        Effect::Build => {
            let to = match &owner.borrow().state {
                State::Waiting { to, .. } => to.clone(),
                _ => return false,
            };
            update_card(owner, &to, window, cx);
        }
    }
    effect == Effect::Taken
}

/// Resolve a link after the wait, then only when its index changes. A sync can
/// change the words without changing the destination. Keep the scroll on an
/// unrelated edit. A tile already supplied its particular cast or sheet spell.
fn update_card(owner: &Owner, to: &Subject, window: &mut Window, cx: &mut App) {
    let card = match to {
        Subject::Link(to) => {
            let index = super::markdown::link_index_of(cx);
            let generation = index.as_ref().map(|index| index.generation());
            {
                let mut cards = owner.borrow_mut();
                if matches!(cards.state, State::Shown { .. }) && cards.generation == generation {
                    return;
                }
                cards.generation = generation;
            }
            index.and_then(|index| index.card(to))
        }
        Subject::Spell { name, display, .. } => Some(Card::Object(
            crate::lookup::card::Facts::for_spell(name.clone(), (**display).clone()),
        )),
    };
    #[cfg(test)]
    BUILDS.with(|count| count.set(count.get() + 1));
    if let State::Shown { card: shown, .. } = &owner.borrow().state
        && card.as_ref() == Some(shown.as_ref())
    {
        return;
    }
    moved(
        owner,
        card.map_or(Move::Press, |card| Move::Made { card }),
        window,
        cx,
    );
}

/// The root's Escape, first of all (`EscapeOrder`): hide the card the last frame drew and take
/// the key. A card still waiting is let go and the key goes on.
pub fn escape(owner: &Owner, window: &mut Window, cx: &mut App) -> bool {
    // Between frames: what the frame drawn last painted.
    let drawn = owner.borrow().card_now;
    moved(owner, Move::Escape { drawn }, window, cx)
}

/// Let Page Up and Page Down scroll the spell on the focused link. Arrows,
/// Tab and Enter keep their usual work on the link or its list.
pub fn page_key(owner: &Owner, key: &gpui::Keystroke, window: &mut Window) -> bool {
    if key.modifiers.modified() || !matches!(key.key.as_str(), "pageup" | "pagedown") {
        return false;
    }
    let cards = owner.borrow();
    cards.card_now
        && cards.state.cause() == Some(Cause::Keyboard)
        && cards
            .spell
            .as_ref()
            .is_some_and(|scroll| super::scroll::key_step(scroll, &key.key, window))
}

/// Leave a press on a spell's scrollbar to the bar.
pub fn pressed(owner: &Owner, window: &mut Window, cx: &mut App) {
    if owner
        .borrow()
        .spell
        .as_ref()
        .is_some_and(|scroll| scroll.bounds().contains(&window.mouse_position()))
    {
        return;
    }
    moved(owner, Move::Press, window, cx);
}

/// A followed link, from a part that does not hold the card's owner.
pub fn followed(window: &mut Window, cx: &mut App) {
    if let Some(owner) = drawing(window) {
        moved(&owner, Move::Press, window, cx);
    }
}

/// What a link draws of its card in this frame (`prepare`), for `hook` and `layer`.
#[derive(Clone, Default)]
pub struct Drawn {
    owner: Option<Owner>,
    card: Option<Rc<Card>>,
}

/// Whether the keyboard is on the link whose tab stop is `focus`: it has the focus, by a key.
pub fn keyboard_on(focus: &FocusHandle, window: &Window) -> bool {
    focus.is_focused(window) && window.last_input_was_keyboard()
}

/// A link's side of its card, once per link per frame (in render): the keyboard on the link
/// (`keyboard`: its focus, `keyboard_on`, or an object row made active by an arrow key) starts
/// the wait for the card of `to`, and the keyboard gone ends it; a link whose destination
/// changed starts again.
pub fn prepare(
    link: &ElementId,
    to: &Subject,
    keyboard: bool,
    window: &mut Window,
    cx: &mut App,
) -> Drawn {
    let Some(owner) = drawing(window) else {
        return Drawn::default();
    };
    let (ours, cause, changed) = {
        let mut cards = owner.borrow_mut();
        let ours = cards.state.link() == Some(link);
        if ours {
            cards.link_now = true;
        }
        let changed = match &cards.state {
            State::Waiting { to: now, under, .. } | State::Shown { to: now, under, .. }
                if ours && now != to =>
            {
                // The box the pointer is on, for a card it brought.
                Some(under.first().cloned().unwrap_or_else(|| link.clone()))
            }
            _ => None,
        };
        (ours, cards.state.cause(), changed)
    };
    if (keyboard && (!ours || cause != Some(Cause::Keyboard))) || changed.is_some() {
        let (cause, at) = match changed {
            Some(at) => (cause.unwrap_or(Cause::Pointer), at),
            None => (Cause::Keyboard, link.clone()),
        };
        moved(
            &owner,
            Move::Enter {
                link: link.clone(),
                at,
                cause,
                to: to.clone(),
            },
            window,
            cx,
        );
        owner.borrow_mut().link_now = true;
    } else if !keyboard && ours && cause == Some(Cause::Keyboard) {
        moved(
            &owner,
            Move::Leave {
                link: link.clone(),
                at: link.clone(),
                cause: Cause::Keyboard,
            },
            window,
            cx,
        );
    }
    if ours && matches!(to, Subject::Link(_)) && matches!(owner.borrow().state, State::Shown { .. })
    {
        update_card(&owner, to, window, cx);
    }
    let card = match &owner.borrow().state {
        State::Shown {
            link: now, card, ..
        } if now == link => Some(card.clone()),
        _ => None,
    };
    Drawn {
        owner: Some(owner),
        card,
    }
}

/// The box `at` of the link `link` (a wrapped link has one per line; a one-box link's box is
/// the link): the pointer that comes to it starts the wait for the card of `to`; the pointer
/// that leaves it, for no other box of the link, ends the card at the next frame.
pub fn hook(
    element: Stateful<gpui::Div>,
    link: ElementId,
    at: ElementId,
    to: Subject,
    drawn: &Drawn,
) -> Stateful<gpui::Div> {
    let Some(owner) = drawn.owner.clone() else {
        return element;
    };
    let element = if drawn.card.is_some()
        && let Some(scroll) = &owner.borrow().spell
    {
        let scroll = scroll.clone();
        element.on_scroll(move |event, window, cx| {
            if scroll.max_offset().y > Pixels::ZERO {
                super::scroll::pan_by(
                    &scroll,
                    event.delta.pixel_delta(window.line_height()),
                    window,
                );
                cx.stop_propagation();
            }
        })
    } else {
        element
    };
    pointer_box(element, owner, link, at, to)
}

fn spell_body() -> ElementId {
    "spell-card-body".into()
}

fn pointer_box(
    element: Stateful<gpui::Div>,
    owner: Owner,
    link: ElementId,
    at: ElementId,
    to: Subject,
) -> Stateful<gpui::Div> {
    element.on_hover(move |hovered, window, cx| {
        let change = if *hovered {
            Move::Enter {
                link: link.clone(),
                at: at.clone(),
                cause: Cause::Pointer,
                to: to.clone(),
            }
        } else {
            Move::Leave {
                link: link.clone(),
                at: at.clone(),
                cause: Cause::Pointer,
            }
        };
        moved(&owner, change, window, cx);
    })
}

/// The card on the kit's layer, from `over`: the link's whole box in its parent's coordinates
/// (every line of a wrapped link), or the parent's own box (`None`). Nothing while the link has
/// no card.
pub fn layer(drawn: &Drawn, over: Option<Bounds<Pixels>>, editable: bool) -> Option<AnyElement> {
    let (owner, card) = (drawn.owner.clone()?, drawn.card.clone()?);
    let base = div().absolute();
    let base = match over {
        Some(bounds) => base
            .left(bounds.left())
            .top(bounds.top())
            .w(bounds.size.width)
            .h(bounds.size.height),
        None => base.top_0().left_0().size_full(),
    };
    Some(
        base.child(layer::passive(
            &ElementId::Name("link-card".into()),
            move |widest, tallest| {
                card_box(&card, &owner, widest, tallest, editable).into_any_element()
            },
        ))
        .into_any_element(),
    )
}

/// The card's box: the name in `Strong`, the kind in muted `Small`, each fact on its own line
/// (`Label: value`) and the first line cut with `…`. A spell's facts wrap above its whole
/// description. A link with no single destination says so. Report each paint to the window.
fn card_box(
    card: &Card,
    owner: &Owner,
    widest: Pixels,
    tallest: Pixels,
    editable: bool,
) -> gpui::Div {
    let c = colors();
    let painted = Rc::downgrade(owner);
    let base = super::v_flex()
        .relative()
        .whitespace_normal()
        .gap(XS / 2.0)
        .max_h(tallest)
        .overflow_hidden()
        .px(S)
        .py(XS)
        .bg(c.raised)
        .border(HAIRLINE_WIDTH)
        .border_color(c.rule)
        .rounded(RADIUS_LAYER)
        .child(
            gpui::canvas(
                |_, _, _| {},
                move |_, _, _, _| {
                    if let Some(owner) = painted.upgrade() {
                        owner.borrow_mut().card_now = true;
                    }
                },
            )
            .absolute()
            .size_0(),
        );
    let base = super::target(base, "Link card");
    let edit = |card: gpui::Div| {
        card.when(editable, |card| {
            card.child(super::secondary_text("Right-click for Edit label"))
        })
    };
    if let Card::Object(facts) = card
        && let Some(spell) = &facts.spell
        && let Cards {
            spell: Some(scroll),
            state: State::Shown { link, to, .. },
            ..
        } = &*owner.borrow()
    {
        let preview = match to {
            Subject::Spell { preview, .. } => Some(preview),
            Subject::Link(_) => None,
        };
        let action = preview.map_or(super::spell::Action::Read, |p| p.action);
        let content = super::v_flex()
            .w_full()
            .gap(S)
            .child(
                super::wrapping_row()
                    .gap_x(S)
                    .child(super::text(Type::Strong, c.text, facts.name.clone()))
                    .child(super::secondary_text(facts.kind.clone()))
                    .child(super::text(Type::Small, c.accent, action.label())),
            )
            .child(super::spell::compact(
                "spell-card-text",
                spell,
                super::spell::Mode::Preview(preview),
            ));
        let card = base
            .w(READER_MEASURE.min(widest))
            .child(super::scroll::fitting_column_with(
                "spell-card-scroll",
                scroll,
                edit(content),
            ));
        // The card and the small gap to its trigger are one more hover box
        // of the same link. Moving to the scrollbar keeps the original wait.
        let at = spell_body();
        let hover = div()
            .id(at.clone())
            .absolute()
            .left_0()
            .right_0()
            .top(-XS)
            .bottom(-XS)
            .occlude();
        let hover = pointer_box(hover, owner.clone(), link.clone(), at, to.clone());
        return div().relative().child(hover).child(card);
    }
    let base = base.max_w(TOOLTIP_WIDTH.min(widest));
    edit(match card {
        Card::Many => base.child(super::text(Type::Small, c.text, LINK_MANY)),
        Card::Missing => base.child(super::text(Type::Small, c.text, LINK_MISSING)),
        Card::Object(facts) => base
            .child(super::text(Type::Strong, c.text, facts.name.clone()))
            .child(super::text(Type::Small, c.muted, facts.kind.clone()))
            .when_else(
                facts.kind == "Creature",
                |base| {
                    let summary = facts
                        .facts()
                        .iter()
                        .map(|(label, value)| {
                            if label == "Speed" {
                                value.clone()
                            } else {
                                format!("{label} {value}")
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(" · ");
                    base.when(!summary.is_empty(), |base| {
                        base.child(super::text(Type::Small, c.text, summary))
                    })
                },
                |base| {
                    base.children(facts.facts().iter().map(|(label, value)| {
                        super::text(
                            Type::Small,
                            c.text,
                            super::fact::words(label, [value.as_str()]),
                        )
                    }))
                },
            )
            .when(!facts.line.is_empty(), |base| {
                base.child(super::text::one_line(
                    Type::Small,
                    c.text,
                    facts.line.clone(),
                ))
            }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(link: &str) -> ElementId {
        ElementId::Name(link.to_owned().into())
    }

    fn to(words: &str) -> Subject {
        Subject::Link(Destination::Nothing {
            words: words.to_owned(),
        })
    }

    /// The pointer or the keyboard comes to `link` (its box `link`).
    fn enter(link: &str, cause: Cause) -> Move {
        enter_at(link, link, cause)
    }

    fn enter_at(link: &str, at: &str, cause: Cause) -> Move {
        Move::Enter {
            link: id(link),
            at: id(at),
            cause,
            to: to(link),
        }
    }

    fn leave(link: &str, cause: Cause) -> Move {
        leave_at(link, link, cause)
    }

    fn leave_at(link: &str, at: &str, cause: Cause) -> Move {
        Move::Leave {
            link: id(link),
            at: id(at),
            cause,
        }
    }

    fn frame(link_drawn: bool, card_drawn: bool) -> Move {
        Move::Frame {
            link_drawn,
            card_drawn,
            active: true,
        }
    }

    /// The card's moves, one link at a time: a rest waits, the wait shows, the frames end a
    /// card whose link or box was not drawn, a pointer that moves between a link's boxes in
    /// either order keeps it, Escape takes only a drawn card, and a press hides it until the
    /// link is let go.
    #[test]
    fn the_card_moves_one_link_at_a_time() {
        let mut card = State::Idle;
        assert_eq!(card.step(enter("a", Cause::Pointer)), Effect::Wait);
        assert_eq!(
            card.step(Move::Waited { link: id("b") }),
            Effect::Nothing,
            "another link's wait ended"
        );
        // From one line of the link to the next: the next line's enter first, then the first
        // line's leave; and back, the leave first. One wait all along.
        assert_eq!(
            card.step(enter_at("a", "a1", Cause::Pointer)),
            Effect::Nothing
        );
        card.step(leave("a", Cause::Pointer));
        card.step(frame(true, false));
        assert!(matches!(&card, State::Waiting { under, .. } if *under == [id("a1")]));
        card.step(leave_at("a", "a1", Cause::Pointer));
        card.step(enter("a", Cause::Pointer));
        assert_eq!(card.step(frame(true, false)), Effect::Nothing);
        assert!(matches!(&card, State::Waiting { under, .. } if *under == [id("a")]));
        assert_eq!(card.step(Move::Waited { link: id("a") }), Effect::Build);
        assert_eq!(
            card.step(Move::Made {
                card: Card::Missing
            }),
            Effect::Redraw
        );
        assert_eq!(
            card.step(leave("a", Cause::Keyboard)),
            Effect::Nothing,
            "the keyboard did not bring it"
        );
        // Escape before the card was drawn goes on; then the frames: drawn, then not drawn.
        let mut seen = card.clone();
        assert_eq!(seen.step(Move::Escape { drawn: false }), Effect::Redraw);
        assert!(matches!(seen, State::Hidden { .. }));
        assert_eq!(
            card.step(frame(true, false)),
            Effect::Nothing,
            "made after the frame"
        );
        assert!(matches!(card, State::Shown { checked: true, .. }));
        let mut scrolled = card.clone();
        scrolled.step(frame(true, false));
        assert_eq!(scrolled, State::Idle, "a card its room did not draw ends");
        let mut gone = card.clone();
        gone.step(frame(false, true));
        assert_eq!(gone, State::Idle, "a card whose link was not drawn ends");
        let mut away = card.clone();
        away.step(Move::Frame {
            link_drawn: true,
            card_drawn: true,
            active: false,
        });
        assert_eq!(away, State::Idle, "the window stopped being the active one");
        let mut moved_on = card.clone();
        assert_eq!(
            moved_on.step(Move::Enter {
                link: id("a"),
                at: id("a"),
                cause: Cause::Pointer,
                to: to("elsewhere"),
            }),
            Effect::Wait,
            "a link whose destination changed starts again"
        );
        assert_eq!(card.step(Move::Escape { drawn: true }), Effect::Taken);
        assert_eq!(
            card.step(enter("a", Cause::Pointer)),
            Effect::Nothing,
            "a hidden card stays hidden on its link"
        );
        card.step(leave("a", Cause::Pointer));
        card.step(frame(true, false));
        assert_eq!(card, State::Idle);
        // Another link takes the card from the one waiting; a press hides it until let go.
        assert_eq!(card.step(enter("a", Cause::Keyboard)), Effect::Wait);
        assert_eq!(card.step(enter("b", Cause::Pointer)), Effect::Wait);
        assert_eq!(card.step(Move::Press), Effect::Nothing);
        assert_eq!(
            card.step(enter("b", Cause::Pointer)),
            Effect::Nothing,
            "a pressed link shows no card until it is let go"
        );
        card.step(leave("b", Cause::Pointer));
        card.step(frame(true, false));
        assert_eq!(card, State::Idle);
    }
}
