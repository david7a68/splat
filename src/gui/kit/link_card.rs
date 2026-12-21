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

pub const WAIT: Duration = Duration::from_millis(500);

#[derive(Clone, Debug, PartialEq)]
pub enum Subject {
    Link(Destination),
    Spell {
        name: String,
        display: std::sync::Arc<crate::library::reader::SpellDisplay>,
        preview: super::spell::Preview,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    Pointer,
    Keyboard,
}

#[derive(Default)]
pub struct Cards {
    active: Option<Preview>,
    link_now: bool,
    card_now: bool,
}

struct Preview {
    link: ElementId,
    to: Subject,
    cause: Cause,
    under: Vec<ElementId>,
    phase: Phase,
}

enum Phase {
    Waiting {
        _timer: Task<()>,
    },
    Shown {
        card: Rc<Card>,
        scroll: Option<ScrollHandle>,
        generation: Option<u64>,
    },
    Hidden,
}

impl Preview {
    fn scroll(&self) -> Option<&ScrollHandle> {
        match &self.phase {
            Phase::Shown { scroll, .. } => scroll.as_ref(),
            _ => None,
        }
    }

    fn show(&mut self, cx: &App) {
        let index = super::markdown::link_index_of(cx);
        let generation = index.as_ref().map(|i| i.generation());
        if let Phase::Shown {
            generation: old, ..
        } = &self.phase
            && (*old == generation || matches!(self.to, Subject::Spell { .. }))
        {
            return;
        }
        let card = match &self.to {
            Subject::Link(to) => index.and_then(|i| i.card(to)),
            Subject::Spell { name, display, .. } => Some(Card::Object(
                crate::lookup::card::Facts::for_spell(name.clone(), (**display).clone()),
            )),
        };
        #[cfg(test)]
        BUILDS.set(BUILDS.get() + 1);
        let Some(card) = card else {
            self.phase = Phase::Hidden;
            return;
        };
        if let Phase::Shown {
            card: old,
            generation: seen,
            ..
        } = &mut self.phase
            && **old == card
        {
            *seen = generation;
            return;
        }
        let scroll =
            matches!(&card, Card::Object(facts) if facts.spell.is_some()).then(ScrollHandle::new);
        self.phase = Phase::Shown {
            card: Rc::new(card),
            scroll,
            generation,
        };
    }
}

pub type Owner = Rc<RefCell<Cards>>;

thread_local! {
    static DRAWING: RefCell<Option<(WindowId, Weak<RefCell<Cards>>)>> = const { RefCell::new(None) };
}

#[cfg(test)]
thread_local! {
    pub(crate) static BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn drawing(window: &Window) -> Option<Owner> {
    let id = window.window_handle().window_id();
    DRAWING.with(|drawing| {
        let drawing = drawing.borrow();
        let (window, owner) = drawing.as_ref()?;
        (*window == id).then(|| owner.upgrade()).flatten()
    })
}

pub fn begin_frame(owner: &Owner, window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    DRAWING.with(|drawing| *drawing.borrow_mut() = Some((id, Rc::downgrade(owner))));
    let mut cards = owner.borrow_mut();
    if !cards.link_now
        || !window.is_window_active()
        || super::menu::any_open(window, cx)
        || cards
            .active
            .as_ref()
            .is_some_and(|p| p.cause == Cause::Pointer && p.under.is_empty())
    {
        cards.active = None;
    }
    cards.link_now = false;
    cards.card_now = false;
}

#[cfg(test)]
#[derive(Debug, PartialEq)]
pub enum State {
    Idle,
    Waiting { cause: Cause },
    Shown { card: Rc<Card> },
    Hidden,
}

#[cfg(test)]
pub(crate) fn state(owner: &Owner) -> State {
    let cards = owner.borrow();
    let Some(p) = &cards.active else {
        return State::Idle;
    };
    match &p.phase {
        Phase::Waiting { .. } => State::Waiting { cause: p.cause },
        Phase::Shown { card, .. } => State::Shown { card: card.clone() },
        Phase::Hidden => State::Hidden,
    }
}

fn enter(
    owner: &Owner,
    link: &ElementId,
    to: &Subject,
    at: Option<&ElementId>,
    window: &mut Window,
    cx: &mut App,
) {
    if super::menu::any_open(window, cx) {
        return;
    }
    let mut cards = owner.borrow_mut();
    cards.link_now = true;
    let cause = if at.is_some() {
        Cause::Pointer
    } else {
        Cause::Keyboard
    };
    if let Some(p) = &mut cards.active
        && p.link == *link
        && p.to == *to
    {
        p.cause = cause;
        if let Some(at) = at
            && !p.under.contains(at)
        {
            p.under.push(at.clone());
        }
        return;
    }
    let weak = Rc::downgrade(owner);
    let timer = window.spawn(cx, async move |cx| {
        cx.background_executor().timer(WAIT).await;
        cx.update(|window, cx| {
            if let Some(owner) = weak.upgrade()
                && !super::menu::any_open(window, cx)
                && let Some(p) = &mut owner.borrow_mut().active
            {
                p.show(cx);
                window.refresh();
            }
        })
        .ok();
    });
    cards.active = Some(Preview {
        link: link.clone(),
        to: to.clone(),
        cause,
        under: at.into_iter().cloned().collect(),
        phase: Phase::Waiting { _timer: timer },
    });
    if cards.card_now {
        window.refresh();
    }
}

pub fn escape(owner: &Owner, window: &mut Window, _: &mut App) -> bool {
    let mut cards = owner.borrow_mut();
    let drawn = cards.card_now;
    let Some(p) = &mut cards.active else {
        return false;
    };
    let taken = drawn && matches!(p.phase, Phase::Shown { .. });
    p.phase = Phase::Hidden;
    p.under.retain(|at| *at != spell_body());
    if drawn {
        window.refresh();
    }
    taken
}

pub fn page_key(owner: &Owner, key: &gpui::Keystroke, window: &mut Window) -> bool {
    if key.modifiers.modified() || !matches!(key.key.as_str(), "pageup" | "pagedown") {
        return false;
    }
    let cards = owner.borrow();
    cards.card_now
        && cards
            .active
            .as_ref()
            .filter(|p| p.cause == Cause::Keyboard)
            .and_then(Preview::scroll)
            .is_some_and(|scroll| super::scroll::key_step(scroll, &key.key, window))
}

pub fn pressed(owner: &Owner, window: &mut Window, cx: &mut App) {
    if !owner
        .borrow()
        .active
        .as_ref()
        .and_then(Preview::scroll)
        .is_some_and(|scroll| scroll.bounds().contains(&window.mouse_position()))
    {
        escape(owner, window, cx);
    }
}

pub fn followed(window: &mut Window, cx: &mut App) {
    if let Some(owner) = drawing(window) {
        escape(&owner, window, cx);
    }
}

#[derive(Clone, Default)]
pub struct Drawn {
    owner: Option<Owner>,
    card: Option<Rc<Card>>,
}

pub fn keyboard_on(focus: &FocusHandle, window: &Window) -> bool {
    focus.is_focused(window) && window.last_input_was_keyboard()
}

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
    if keyboard {
        enter(&owner, link, to, None, window, cx);
    }
    let mut cards = owner.borrow_mut();
    let mut card = None;
    if cards.active.as_ref().is_some_and(|p| p.link == *link) {
        cards.link_now = true;
        let p = cards.active.as_mut().unwrap();
        if !keyboard && p.cause == Cause::Keyboard {
            cards.active = None;
        } else if p.to != *to {
            let at = p.under.first().cloned();
            drop(cards);
            enter(&owner, link, to, at.as_ref(), window, cx);
            return Drawn {
                owner: Some(owner),
                card: None,
            };
        } else if matches!(p.phase, Phase::Shown { .. }) {
            p.show(cx);
            if let Phase::Shown { card: shown, .. } = &p.phase {
                card = Some(shown.clone());
            }
        }
    }
    drop(cards);
    Drawn {
        owner: Some(owner),
        card,
    }
}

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
        && let Some(scroll) = owner.borrow().active.as_ref().and_then(Preview::scroll)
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
        if *hovered {
            enter(&owner, &link, &to, Some(&at), window, cx);
        } else if let Some(p) = &mut owner.borrow_mut().active
            && p.link == link
        {
            p.under.retain(|id| *id != at);
            if p.under.is_empty() && p.cause == Cause::Pointer {
                window.refresh();
            }
        }
    })
}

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
        && let Some(p @ Preview { link, to, .. }) = &owner.borrow().active
        && let Some(scroll) = p.scroll()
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
                    .child(super::secondary_text(action.label())),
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
