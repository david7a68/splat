use super::layer;
use crate::gui::theme::{
    HAIRLINE_WIDTH, RADIUS_LAYER, READER_MEASURE, S, TOOLTIP_WIDTH, Type, XS, colors,
};
pub use crate::lookup::card::Destination;
use crate::lookup::card::{Card, LINK_MANY, LINK_MISSING};
use gpui::{
    AnyElement, App, Bounds, ElementId, FocusHandle, IntoElement, ParentElement, Pixels,
    ScrollHandle, Stateful, Styled, Task, Window, div, prelude::*,
};
use std::rc::Rc;
use std::time::Duration;

pub const WAIT: Duration = Duration::from_millis(500);

/// What a card describes.
#[derive(Clone, Debug, PartialEq)]
pub enum Subject {
    Link(Destination),
    Spell {
        name: String,
        display: std::sync::Arc<crate::library::reader::SpellDisplay>,
        preview: super::spell::Preview,
    },
}

/// The window's one card. It opens when the pointer or the keyboard rests on a link.
#[derive(Default)]
pub(super) struct Cards {
    active: Option<Preview>,
    /// The link was drawn in this frame.
    link_now: bool,
}

struct Preview {
    link: ElementId,
    to: Subject,
    by_key: bool,
    /// The boxes of the link and the card that the pointer is in.
    under: Vec<ElementId>,
    phase: Phase,
}

enum Phase {
    Waiting { _timer: Task<()> },
    Shown(Shown, Option<u64>),
    Hidden,
}

/// A card on screen.
#[derive(Clone)]
pub struct Shown {
    card: Rc<Card>,
    link: ElementId,
    to: Subject,
    scroll: ScrollHandle,
}

impl Shown {
    fn spell(&self) -> Option<&crate::library::reader::SpellDisplay> {
        match &*self.card {
            Card::Object(facts) => facts.spell.as_ref(),
            _ => None,
        }
    }
}

fn generation(cx: &App) -> Option<u64> {
    super::markdown::link_index_of(cx).map(|index| index.generation())
}

impl Preview {
    fn show(&mut self, cx: &App) {
        #[cfg(test)]
        BUILDS.set(BUILDS.get() + 1);
        let card = match &self.to {
            Subject::Link(to) => super::markdown::link_index_of(cx).and_then(|i| i.card(to)),
            Subject::Spell { name, display, .. } => Some(Card::Object(
                crate::lookup::card::Facts::for_spell(name.clone(), (**display).clone()),
            )),
        };
        let scroll = self
            .shown()
            .map_or_else(ScrollHandle::new, |shown| shown.scroll.clone());
        self.phase = card.map_or(Phase::Hidden, |card| {
            let shown = Shown {
                card: Rc::new(card),
                link: self.link.clone(),
                to: self.to.clone(),
                scroll,
            };
            Phase::Shown(shown, generation(cx))
        });
    }

    fn shown(&self) -> Option<&Shown> {
        match &self.phase {
            Phase::Shown(shown, _) => Some(shown),
            _ => None,
        }
    }
}

#[cfg(test)]
thread_local! {
    pub(crate) static BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub fn begin_frame(window: &mut Window, cx: &mut App) {
    let blocked = !window.is_window_active() || super::menu::any_open(window, cx);
    let cards = &mut layer::of(window, cx).cards;
    let drawn = std::mem::take(&mut cards.link_now);
    if blocked || !drawn {
        cards.active = None;
    }
    cards.active.take_if(|p| !p.by_key && p.under.is_empty());
}

#[cfg(test)]
pub(crate) fn shown_card(window: &Window, cx: &App) -> Option<Rc<Card>> {
    let active = layer::get(window, cx)?.cards.active.as_ref()?;
    Some(active.shown()?.card.clone())
}

fn enter(
    link: &ElementId,
    to: &Subject,
    at: Option<&ElementId>,
    window: &mut Window,
    cx: &mut App,
) {
    if super::menu::any_open(window, cx) {
        return;
    }
    let cards = &mut layer::of(window, cx).cards;
    cards.link_now = true;
    if let Some(p) = cards.active.as_mut().filter(|p| p.link == *link) {
        p.by_key = at.is_none();
        if let Some(at) = at.filter(|at| !p.under.contains(at)) {
            p.under.push(at.clone());
        }
        return;
    }
    if cards.active.take().is_some_and(|p| p.shown().is_some()) {
        window.refresh();
    }
    let timer = window.spawn(cx, async move |cx| {
        cx.background_executor().timer(WAIT).await;
        cx.update(|window, cx| {
            if super::menu::any_open(window, cx) {
                return;
            }
            if let Some(mut p) = layer::of(window, cx).cards.active.take() {
                p.show(cx);
                layer::of(window, cx).cards.active = Some(p);
                window.refresh();
            }
        })
        .ok();
    });
    layer::of(window, cx).cards.active = Some(Preview {
        link: link.clone(),
        to: to.clone(),
        by_key: at.is_none(),
        under: at.into_iter().cloned().collect(),
        phase: Phase::Waiting { _timer: timer },
    });
}

/// Hides the card until the pointer or the keyboard comes back. Returns whether one was shown.
pub fn escape(window: &mut Window, cx: &mut App) -> bool {
    let Some(p) = &mut layer::of(window, cx).cards.active else {
        return false;
    };
    let shown = p.shown().is_some();
    p.phase = Phase::Hidden;
    p.under.retain(|at| *at != spell_body());
    if shown {
        window.refresh();
    }
    shown
}

fn spell_scroll(window: &Window, cx: &App, by_key: bool) -> Option<ScrollHandle> {
    let active = layer::get(window, cx)?.cards.active.as_ref()?;
    let shown = active.shown().filter(|shown| shown.spell().is_some())?;
    (active.by_key || !by_key).then(|| shown.scroll.clone())
}

pub fn page_key(key: &gpui::Keystroke, window: &mut Window, cx: &App) -> bool {
    !key.modifiers.modified()
        && matches!(key.key.as_str(), "pageup" | "pagedown")
        && spell_scroll(window, cx, true)
            .is_some_and(|scroll| super::scroll::key_step(&scroll, &key.key, window))
}

pub fn pressed(window: &mut Window, cx: &mut App) {
    let at = window.mouse_position();
    if !spell_scroll(window, cx, false).is_some_and(|scroll| scroll.bounds().contains(&at)) {
        escape(window, cx);
    }
}

pub fn keyboard_on(focus: &FocusHandle, window: &Window) -> bool {
    focus.is_focused(window) && window.last_input_was_keyboard()
}

/// The card of a link that is being drawn, while the card is open.
pub fn prepare(
    link: &ElementId,
    to: &Subject,
    keyboard: bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<Shown> {
    if keyboard {
        enter(link, to, None, window, cx);
    }
    let cards = &mut layer::of(window, cx).cards;
    let mut p = cards.active.take_if(|p| p.link == *link)?;
    cards.link_now = true;
    if p.by_key && !keyboard {
        return None;
    }
    let changed = p.to != *to;
    if changed {
        p.to = to.clone();
    }
    if matches!(&p.phase, Phase::Shown(_, seen) if changed || *seen != generation(cx)) {
        p.show(cx);
    }
    let shown = p.shown().cloned();
    layer::of(window, cx).cards.active = Some(p);
    shown
}

/// Gives a control the card of what it opens.
pub fn with_card(
    element: Stateful<gpui::Div>,
    id: &ElementId,
    to: Subject,
    keyboard: bool,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<gpui::Div> {
    let shown = prepare(id, &to, keyboard, window, cx);
    hook(element, id.clone(), id.clone(), to).children(shown.map(|shown| layer(shown, None, false)))
}

fn spell_body() -> ElementId {
    "spell-card-body".into()
}

/// Opens the link's card while the pointer rests on the box `at`.
pub fn hook(
    element: Stateful<gpui::Div>,
    link: ElementId,
    at: ElementId,
    to: Subject,
) -> Stateful<gpui::Div> {
    element.on_hover(move |hovered, window, cx| {
        if *hovered {
            enter(&link, &to, Some(&at), window, cx);
        } else if let Some(p) = &mut layer::of(window, cx).cards.active
            && p.link == link
        {
            p.under.retain(|id| *id != at);
            if p.under.is_empty() && !p.by_key {
                window.refresh();
            }
        }
    })
}

pub fn layer(shown: Shown, over: Option<Bounds<Pixels>>, editable: bool) -> AnyElement {
    let base = div().absolute();
    let base = match over {
        Some(bounds) => base
            .left(bounds.left())
            .top(bounds.top())
            .w(bounds.size.width)
            .h(bounds.size.height),
        None => base.inset_0(),
    };
    let card = move |widest, tallest| card_box(shown, widest, tallest, editable).into_any_element();
    base.child(layer::passive(&"link-card".into(), card))
        .into_any_element()
}

fn card_box(shown: Shown, widest: Pixels, tallest: Pixels, editable: bool) -> gpui::Div {
    let c = colors();
    let small = |words: String| super::text(Type::Small, c.text, words);
    let edit = editable.then(|| super::secondary_text("Right-click for Edit label"));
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
        .rounded(RADIUS_LAYER);
    let base = super::target(base, "Link card");
    let short = base.max_w(TOOLTIP_WIDTH.min(widest));
    let facts = match &*shown.card {
        Card::Many => return short.child(small(LINK_MANY.into())).children(edit),
        Card::Missing => return short.child(small(LINK_MISSING.into())).children(edit),
        Card::Object(facts) => facts,
    };
    let name = super::text(Type::Strong, c.text, facts.name.clone());
    let kind = super::secondary_text(facts.kind.clone());
    if let Some(spell) = &facts.spell {
        let preview = match &shown.to {
            Subject::Spell { preview, .. } => preview.clone(),
            Subject::Link(_) => super::spell::Preview::read(None),
        };
        let hint = Some(preview.hint).filter(|hint| !hint.is_empty());
        let above = super::v_flex()
            .children(
                preview
                    .roll
                    .map(|roll| super::text(Type::Strong, c.text, roll)),
            )
            .children(hint.map(super::secondary_text));
        let heading = super::wrapping_row().gap_x(S).child(name).child(kind);
        let content = super::v_flex()
            .w_full()
            .gap(S)
            .child(heading.child(super::secondary_text(preview.press)))
            .child(super::spell::compact(
                "spell-card-text",
                spell,
                Some(above.into_any_element()),
                false,
            ))
            .children(edit);
        let content = super::scroll_column("spell-card-scroll", content).fit();
        let card = short
            .max_w(widest)
            .w(READER_MEASURE.min(widest))
            .child(content.tracked(&shown.scroll));
        // The pointer can go from the link into the card, to scroll it.
        let body = div().id(spell_body()).absolute().left_0().right_0();
        let body = body.top(-XS).bottom(-XS).occlude();
        let body = hook(body, shown.link, spell_body(), shown.to);
        return div().relative().child(body).child(card);
    }
    let values = facts.facts();
    let lines = if facts.kind == "Creature" {
        let words = |(label, value): &(String, String)| match label.as_str() {
            "Speed" => value.clone(),
            label => format!("{label} {value}"),
        };
        vec![values.iter().map(words).collect::<Vec<_>>().join(" · ")]
    } else {
        let words = |(label, value): &(String, String)| super::fact::words(label, [value.as_str()]);
        values.iter().map(words).collect()
    };
    let lines = lines.into_iter().filter(|line| !line.is_empty());
    let last = super::text::one_line(Type::Small, c.text, facts.line.clone());
    short
        .child(name)
        .child(kind)
        .children(lines.map(small))
        .children((!facts.line.is_empty()).then_some(last))
        .children(edit)
}
