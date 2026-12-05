//! The card of a link to a campaign or Library object: after the pointer rests on the link, or
//! the keyboard comes to it, for `WAIT`, a small raised card shows the object the link opens: its
//! name and kind, its main facts and its first line (`lookup::card`). A link that opens nothing
//! says why, in the Reader's words. Escape hides it; it hides when the pointer leaves, the
//! keyboard moves on, or a press lands anywhere.
//!
//! The card belongs to the link parts: `kit::Link::opens` and every link the Reader's Markdown
//! draws call [`attach`]. No page draws a card or decides what a link's hover shows.
//!
//! Cost: a link gives only its subject (`Subject`); nothing is read before the wait ends, and
//! the card's words are made once per show, from one look-up in the index. The card opens on
//! the kit's layer (`kit::layer`): under the link, or above it near the window's bottom, inside
//! the link's room (clear of a pane's scroll bar and of splitters), never over the link. It
//! takes no press and no part of Ctrl+F's find.
use super::layer;
use crate::gui::theme::{HAIRLINE_WIDTH, RADIUS_LAYER, S, TOOLTIP_WIDTH, Type, XS, colors};
pub use crate::lookup::card::Subject;
use crate::lookup::card::{Card, LINK_MANY, LINK_MISSING};
use gpui::{
    App, ElementId, FocusHandle, IntoElement, ParentElement, Stateful, Styled, Task, Window,
    WindowId, div, prelude::*,
};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

/// How long the pointer rests on a link, or the keyboard stays on it, before its card shows.
pub const WAIT: Duration = Duration::from_millis(500);

/// What brought the card: it ends when that leaves the link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    Pointer,
    Keyboard,
}

/// Which link a card is for, and the box of it the card opens from (a wrapped link has one box
/// per line: the card opens from the one the pointer is on, so it covers none of the others).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct At {
    pub link: ElementId,
    pub anchor: ElementId,
}

/// The card of one window. One link at a time has it.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Idle,
    /// The wait runs for this link.
    Waiting {
        at: At,
        cause: Cause,
        subject: Subject,
    },
    /// The card shows, with what it says.
    Shown {
        at: At,
        cause: Cause,
        card: Rc<Card>,
    },
    /// Escape hid it: it stays hidden while the same link keeps the pointer or the keyboard.
    Hidden { link: ElementId, cause: Cause },
}

/// What happens to a window's card.
#[derive(Debug)]
pub enum Move {
    /// The pointer rests on a link, or the keyboard came to it.
    Enter {
        at: At,
        cause: Cause,
        subject: Subject,
    },
    /// The pointer left the link's box `at.anchor`, or the keyboard left the link.
    Leave {
        at: At,
        cause: Cause,
    },
    /// The wait for `link` ended; `build` makes its card.
    Waited {
        link: ElementId,
    },
    Escape,
    /// A press anywhere, or the link was followed.
    Press,
}

/// What the caller does after a move.
#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    Nothing,
    /// Start the wait (and drop any other).
    Wait,
    /// Make the card of the waiting subject.
    Build,
    /// The drawn card changed: draw again.
    Redraw,
}

impl State {
    fn link(&self) -> Option<&ElementId> {
        match self {
            Self::Idle => None,
            Self::Waiting { at, .. } | Self::Shown { at, .. } => Some(&at.link),
            Self::Hidden { link, .. } => Some(link),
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

    /// The one function for the card's moves.
    pub fn step(&mut self, change: Move) -> Effect {
        let shown = matches!(self, Self::Shown { .. });
        let (next, effect) = match change {
            Move::Enter { at, cause, subject } => {
                if self.link() == Some(&at.link) {
                    // The pointer moved to another line of the same link: the card opens from it.
                    return match self {
                        Self::Waiting {
                            at: now,
                            cause: Cause::Pointer,
                            ..
                        } if cause == Cause::Pointer => {
                            *now = at;
                            Effect::Nothing
                        }
                        Self::Shown {
                            at: now,
                            cause: Cause::Pointer,
                            ..
                        } if cause == Cause::Pointer => {
                            *now = at;
                            Effect::Redraw
                        }
                        _ => Effect::Nothing,
                    };
                }
                (Self::Waiting { at, cause, subject }, Effect::Wait)
            }
            Move::Leave { at, cause } => {
                let anchored = match self {
                    Self::Waiting { at: now, .. } | Self::Shown { at: now, .. } => {
                        cause == Cause::Keyboard || now.anchor == at.anchor
                    }
                    _ => true,
                };
                if self.link() != Some(&at.link) || self.cause() != Some(cause) || !anchored {
                    return Effect::Nothing;
                }
                (Self::Idle, Effect::Nothing)
            }
            Move::Waited { link } => match self {
                Self::Waiting { at, .. } if at.link == link => return Effect::Build,
                _ => return Effect::Nothing,
            },
            Move::Escape => match self {
                Self::Waiting { at, cause, .. } | Self::Shown { at, cause, .. } => (
                    Self::Hidden {
                        link: at.link.clone(),
                        cause: *cause,
                    },
                    Effect::Nothing,
                ),
                _ => return Effect::Nothing,
            },
            // A press follows the link (or lands elsewhere): its card stays hidden until the
            // pointer or the keyboard lets the link go, so it does not come back over the place
            // the press opened.
            Move::Press => match self {
                Self::Waiting { at, cause, .. } | Self::Shown { at, cause, .. } => (
                    Self::Hidden {
                        link: at.link.clone(),
                        cause: *cause,
                    },
                    Effect::Nothing,
                ),
                _ => return Effect::Nothing,
            },
        };
        *self = next;
        if shown && !matches!(effect, Effect::Wait) {
            Effect::Redraw
        } else {
            effect
        }
    }

    /// The wait ended and `card` was made for the waiting link.
    fn show(&mut self, card: Card) {
        if let Self::Waiting { at, cause, .. } = self {
            *self = Self::Shown {
                at: at.clone(),
                cause: *cause,
                card: Rc::new(card),
            };
        }
    }
}

/// Each window's card, and the wait it runs.
#[derive(Default)]
struct Cards(HashMap<WindowId, (State, Option<Task<()>>)>);

impl gpui::Global for Cards {}

#[cfg(test)]
thread_local! {
    /// How many cards were made (a test reads it: a link that is only drawn, or a wait that has
    /// not ended, makes none).
    pub(crate) static BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The state of this window's card.
pub fn state(window: &Window, cx: &App) -> State {
    cx.try_global::<Cards>()
        .and_then(|cards| cards.0.get(&window.window_handle().window_id()))
        .map(|(state, _)| state.clone())
        .unwrap_or_default()
}

/// Move this window's card, and act on what the move asks.
fn moved(change: Move, window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    let effect = cx
        .default_global::<Cards>()
        .0
        .entry(id)
        .or_default()
        .0
        .step(change);
    match effect {
        Effect::Nothing => {}
        Effect::Redraw => window.refresh(),
        Effect::Wait => {
            let Some(State::Waiting { at, .. }) = cx.global::<Cards>().0.get(&id).map(|e| &e.0)
            else {
                return;
            };
            let link = at.link.clone();
            let task = window.spawn(cx, async move |cx| {
                cx.background_executor().timer(WAIT).await;
                cx.update(|window, cx| moved(Move::Waited { link }, window, cx))
                    .ok();
            });
            if let Some(entry) = cx.default_global::<Cards>().0.get_mut(&id) {
                entry.1 = Some(task);
            }
        }
        Effect::Build => {
            let subject = match cx.global::<Cards>().0.get(&id).map(|e| &e.0) {
                Some(State::Waiting { subject, .. }) => subject.clone(),
                _ => return,
            };
            let Some(card) = build(&subject, cx) else {
                moved(Move::Press, window, cx);
                return;
            };
            if let Some(entry) = cx.default_global::<Cards>().0.get_mut(&id) {
                entry.0.show(card);
                entry.1 = None;
            }
            window.refresh();
        }
    }
}

/// The card of `subject`, from the app's link index: one look-up.
fn build(subject: &Subject, cx: &App) -> Option<Card> {
    #[cfg(test)]
    BUILDS.with(|count| count.set(count.get() + 1));
    let ctx = cx.try_global::<super::markdown::Host>()?.0.clone();
    let index = ctx.get(crate::requests::LINK_INDEX)?;
    index.card(subject)
}

/// The root's Escape: hide a card that shows, and take the key (true). A card still waiting is
/// let go and the key goes on: the DM did not see it.
pub fn escape(window: &mut Window, cx: &mut App) -> bool {
    let state = state(window, cx);
    moved(Move::Escape, window, cx);
    matches!(state, State::Shown { .. })
}

/// A press on the link (it is followed): its card goes.
pub fn pressed(window: &mut Window, cx: &mut App) {
    moved(Move::Press, window, cx);
}

/// What one link's boxes draw of the card in this frame (`prepare`), for `hook`.
#[derive(Clone, Default)]
pub struct Drawn(Option<(Cause, ElementId, Rc<Card>)>);

/// A link's side of its card, once per link per frame (in render): the keyboard on the link
/// (`focus`) starts the wait for `subject`'s card, and the keyboard gone ends it. What its boxes
/// draw of the card follows.
pub fn prepare(
    link: &ElementId,
    subject: &Subject,
    focus: Option<&FocusHandle>,
    window: &mut Window,
    cx: &mut App,
) -> Drawn {
    let keyboard =
        focus.is_some_and(|focus| focus.is_focused(window)) && window.last_input_was_keyboard();
    let now = state(window, cx);
    let ours = now.link() == Some(link);
    if keyboard && !ours {
        moved(
            Move::Enter {
                at: At {
                    link: link.clone(),
                    anchor: link.clone(),
                },
                cause: Cause::Keyboard,
                subject: subject.clone(),
            },
            window,
            cx,
        );
    } else if !keyboard && ours && now.cause() == Some(Cause::Keyboard) {
        moved(
            Move::Leave {
                at: At {
                    link: link.clone(),
                    anchor: link.clone(),
                },
                cause: Cause::Keyboard,
            },
            window,
            cx,
        );
    }
    match state(window, cx) {
        State::Shown { at, cause, card } if at.link == *link => {
            Drawn(Some((cause, at.anchor, card)))
        }
        _ => Drawn(None),
    }
}

/// One box of the link (`at.anchor` is the box's own id; `last` for a wrapped link's last line,
/// where the keyboard's card opens): the pointer that rests on it starts the wait for
/// `subject`'s card, a press ends the card, and the card shows from this box on the kit's layer.
pub fn hook(
    element: Stateful<gpui::Div>,
    at: At,
    last: bool,
    subject: Subject,
    drawn: &Drawn,
) -> Stateful<gpui::Div> {
    let card = drawn.0.as_ref().and_then(|(cause, anchor, card)| {
        let here = match cause {
            Cause::Pointer => *anchor == at.anchor,
            Cause::Keyboard => last,
        };
        here.then(|| card.clone())
    });
    let element = element
        .on_hover(move |hovered, window, cx| {
            let change = if *hovered {
                Move::Enter {
                    at: at.clone(),
                    cause: Cause::Pointer,
                    subject: subject.clone(),
                }
            } else {
                Move::Leave {
                    at: at.clone(),
                    cause: Cause::Pointer,
                }
            };
            moved(change, window, cx);
        })
        .on_mouse_down(gpui::MouseButton::Left, |_, window, cx| {
            pressed(window, cx);
        });
    match card {
        // The layer takes the box as its trigger.
        Some(card) => element.child(layer::passive(
            &ElementId::Name("link-card".into()),
            move |widest, tallest| card_box(&card, widest, tallest).into_any_element(),
        )),
        None => element,
    }
}

/// The card's box: the name in `Strong`, the kind in muted `Small`, each fact on its own line
/// (`Label: value`) and the first line in `Small`; or the words of a link that opens nothing.
fn card_box(card: &Card, widest: gpui::Pixels, tallest: gpui::Pixels) -> gpui::Div {
    let c = colors();
    let card_words = |ty: Type, color, words: String| super::text(ty, color, words);
    let base = div()
        .flex()
        .flex_col()
        .gap(XS / 2.0)
        .max_w(TOOLTIP_WIDTH.min(widest))
        .max_h(tallest)
        .overflow_hidden()
        .px(S)
        .py(XS)
        .bg(c.raised)
        .border(HAIRLINE_WIDTH)
        .border_color(c.rule)
        .rounded(RADIUS_LAYER);
    let base = super::target(base, "Link card");
    match card {
        Card::Many => base.child(card_words(Type::Small, c.text, LINK_MANY.to_owned())),
        Card::Missing => base.child(card_words(Type::Small, c.text, LINK_MISSING.to_owned())),
        Card::Object(facts) => base
            .child(card_words(Type::Strong, c.text, facts.name.clone()))
            .child(card_words(Type::Small, c.muted, facts.kind.clone()))
            .children(facts.facts.iter().map(|(label, value)| {
                card_words(
                    Type::Small,
                    c.text,
                    super::fact::words(label, [value.as_str()]),
                )
            }))
            .when(!facts.line.is_empty(), |base| {
                base.child(card_words(Type::Small, c.text, facts.line.clone()))
            }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(link: &str, anchor: &str) -> At {
        At {
            link: ElementId::Name(link.to_owned().into()),
            anchor: ElementId::Name(anchor.to_owned().into()),
        }
    }

    fn enter(link: &str, anchor: &str, cause: Cause) -> Move {
        Move::Enter {
            at: at(link, anchor),
            cause,
            subject: Subject::Entry(uuid::Uuid::nil()),
        }
    }

    /// The card's moves, one link at a time: a rest waits, the wait shows, Escape hides until
    /// the link is let go, and only what brought the card (the pointer on its box, or the
    /// keyboard) ends it.
    #[test]
    fn the_card_moves_one_link_at_a_time() {
        let mut card = State::Idle;
        assert_eq!(card.step(enter("a", "a0", Cause::Pointer)), Effect::Wait);
        assert_eq!(
            card.step(Move::Waited {
                link: at("b", "b").link
            }),
            Effect::Nothing,
            "another link's wait ended"
        );
        // The pointer moves to the link's next line: still one wait, from that line.
        assert_eq!(card.step(enter("a", "a1", Cause::Pointer)), Effect::Nothing);
        assert_eq!(
            card.step(Move::Leave {
                at: at("a", "a0"),
                cause: Cause::Pointer
            }),
            Effect::Nothing,
            "leaving the line it left does not end it"
        );
        assert_eq!(
            card.step(Move::Waited {
                link: at("a", "a").link
            }),
            Effect::Build
        );
        card.show(Card::Missing);
        assert!(
            matches!(&card, State::Shown { at: now, .. } if now.anchor == at("a", "a1").anchor)
        );
        assert_eq!(
            card.step(Move::Leave {
                at: at("a", "a1"),
                cause: Cause::Keyboard
            }),
            Effect::Nothing,
            "the keyboard did not bring it"
        );
        assert_eq!(card.step(Move::Escape), Effect::Redraw);
        assert_eq!(
            card.step(enter("a", "a1", Cause::Pointer)),
            Effect::Nothing,
            "a hidden card stays hidden on its link"
        );
        assert_eq!(
            card.step(Move::Leave {
                at: at("a", "a1"),
                cause: Cause::Pointer
            }),
            Effect::Nothing
        );
        assert_eq!(card, State::Idle);
        // Another link takes the card from the one waiting; a press ends it.
        assert_eq!(card.step(enter("a", "a0", Cause::Keyboard)), Effect::Wait);
        assert_eq!(card.step(enter("b", "b0", Cause::Pointer)), Effect::Wait);
        assert_eq!(card.step(Move::Press), Effect::Nothing);
        assert_eq!(
            card.step(enter("b", "b0", Cause::Pointer)),
            Effect::Nothing,
            "a pressed link shows no card until it is let go"
        );
        assert_eq!(
            card.step(Move::Leave {
                at: at("b", "b0"),
                cause: Cause::Pointer
            }),
            Effect::Nothing
        );
        assert_eq!(card, State::Idle);
    }
}
