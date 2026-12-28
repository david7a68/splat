use super::markdown::{Host, hash};
use super::{focus, target};
use crate::encounter_run::RollOwner;
use crate::gui::theme::{
    Density, FOCUS_WIDTH, HAIRLINE_WIDTH, MIN_TARGET, RADIUS_CONTROL, S, Type, TypeExt, TypeFace,
    XS, colors,
};
use crate::rolls::{self, ArmedAction, ArmedView};
use crate::state_context::{Slot, StateContext};
use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _,
};
use splat::content::dice_text::RollLink;
use std::{rc::Rc, sync::Arc};

/// A press belongs to its control and its roll: after a read the control can hold another roll.
type Pressed = (gpui::WeakFocusHandle, RollLink);
const PRESSED: Slot<Pressed> = Slot::new("number-pressed");
const SHOWN: Slot<(Pressed, SharedString)> = Slot::new("number-shown");
const ANSWER: Slot<Arc<rolls::NumberPreview>> = Slot::new("roll-answer");

type Offer = (Rc<rolls::Ask>, Option<RollOwner>);

/// Keep the roll owner in every phase. Only a running fight has Amount.
#[derive(Clone, Copy)]
pub(crate) struct Fight {
    pub owner: RollOwner,
    pub running: bool,
}

#[derive(Default)]
pub(super) struct RollMenu {
    fight: Option<Fight>,
    opened: Option<Offer>,
    heading: Option<gpui::FocusHandle>,
}

impl RollMenu {
    fn offer(&self, ask: &Rc<rolls::Ask>) -> Offer {
        let owner = self.fight.map(|fight| fight.owner);
        (ask.clone(), owner.filter(|_| ask.roller.is_some()))
    }
}

pub(crate) fn pressed(ctx: &StateContext, key: &gpui::FocusHandle, link: &RollLink) {
    ctx.set(PRESSED, (key.downgrade(), link.clone()));
}

/// `rolled`: the last roll outside a fight. `live`: the last roll of a number in the fight.
pub(crate) fn show(
    ctx: &StateContext,
    rolled: Option<Arc<rolls::NumberPreview>>,
    live: Option<&rolls::Rolled>,
    fight: Option<Fight>,
    window: &mut Window,
    cx: &mut App,
) {
    let open = super::menu::any_open(window, cx);
    let rolls = &mut super::layer::of(window, cx).rolls;
    rolls.fight = fight;
    if !open {
        rolls.opened = None;
        rolls.heading.take_if(|handle| !handle.is_focused(window));
    }
    // A long answer can wrap. Reveal against the actual height once, then leave the wheel alone.
    if window.last_input_was_keyboard()
        && let Some(answer) = &rolled
        && !ctx
            .get(ANSWER)
            .is_some_and(|last| Arc::ptr_eq(&last, answer))
    {
        focus::show_again(window, cx);
    }
    let live = live.filter(|_| rolled.is_none());
    if let Some(key) = ctx.take(PRESSED) {
        ctx.put(SHOWN, live.map(|roll| (key, roll.line().into())));
    } else if live.is_none() {
        ctx.take(SHOWN);
    }
    ctx.put(ANSWER, rolled);
}

/// A roll can give the fight its keys without giving Enter to Amount or the roster.
pub(crate) fn fight_heading(name: gpui::Div, armed: bool, window: &Window, cx: &App) -> gpui::Div {
    let heading = super::layer::get(window, cx).and_then(|layer| layer.rolls.heading.as_ref());
    let Some(heading) = heading else { return name };
    // The fight must take Escape before a panel beside it can close.
    let name = name.when(armed, |name| name.key_context("OwnEscape"));
    // The ring clears the letters without moving them.
    let name = name.relative().mx(-XS).px(XS);
    focus::tab_stop(name, heading, focus::Ring::Border, window, cx)
}

/// A press or a key belongs to no pane until a pane takes it. A menu acts for the pane that
/// opened it.
pub(crate) fn leave_place(ctx: &StateContext, window: &Window, cx: &App) {
    if !super::menu::any_open(window, cx) {
        rolls::set_place(ctx, None);
    }
}

/// A roll in this pane has its answer at the pane's foot. The innermost pane takes it.
pub(super) fn place<E: InteractiveElement>(pane: E, id: &ElementId) -> E {
    let key = hash(id);
    let here = move |cx: &App| {
        if let Some(host) = cx.try_global::<Host>() {
            rolls::set_place(&host.0, Some(key));
        }
    };
    pane.capture_any_mouse_down(move |_, _, cx| here(cx))
        .capture_key_down(move |_, _, cx| here(cx))
}

const ROLL: &str = "RollLink";

/// When Tab reaches a roll near the foot, leave room for its first answer. The pane still draws
/// to the bottom, and pressing the roll does not move it.
pub(super) fn first_answer_room(pane: &super::PaneStop, window: &Window) -> gpui::Pixels {
    if window.last_input_was_keyboard()
        && super::field::in_context(ROLL, window)
        && super::pane_step::keyboard_pane_of(window).as_ref() == Some(pane.name())
    {
        super::IconButton::SIZE + XS * 2. + HAIRLINE_WIDTH
    } else {
        gpui::Pixels::ZERO
    }
}

/// The last roll in this pane: whose and what, its totals and its dice.
pub(super) fn answer(
    pane: &ElementId,
    window: &mut Window,
    cx: &mut App,
) -> Option<gpui::Stateful<gpui::Div>> {
    let ctx = cx.try_global::<Host>()?.0.clone();
    let roll = ctx.get(ANSWER);
    let roll = roll.filter(|roll| roll.place == Some(hash(pane)));
    let natural = roll.as_ref().and_then(|roll| roll.natural);
    let turn = super::d20::turn((pane.clone(), "die"), natural, window, cx);
    let roll = roll?;
    let c = colors();
    let name = format!("{} · {}", roll.entry, roll.name);
    let mut words = super::wrapping_row()
        .flex_1()
        .min_w_0()
        .gap_x(S)
        .child(super::text(Type::Small, c.muted, name).max_w_full());
    for (at, (total, dice)) in roll.totals.iter().enumerate() {
        let total = super::text(Type::Strong, c.text, total.clone()).max_w_full();
        let die = natural.filter(|_| at == 0);
        let die = die.map(|natural| super::d20::die(natural.face, turn));
        words = words
            .children(die)
            .child(total)
            .child(super::text(Type::Small, c.muted, dice.clone()).max_w_full());
    }
    let close = ElementId::from((pane.clone(), "hide-roll"));
    let close = super::IconButton::new(close, crate::gui::icons::CLOSE, "Hide roll").on_click(
        move |_, window, _| {
            rolls::hide_answer(&ctx);
            window.refresh();
        },
    );
    let line = super::flex_row()
        .id(ElementId::from((pane.clone(), "roll-result")))
        .role(gpui::Role::Label)
        .aria_label(roll.detail.clone())
        .flex_none()
        .w_full()
        .items_center()
        .gap(S)
        .py(XS)
        .px(FOCUS_WIDTH + HAIRLINE_WIDTH)
        .border_t(HAIRLINE_WIDTH)
        .border_color(c.hairline)
        .child(super::icon(crate::gui::icons::DICE, Type::Small, c.muted))
        .child(words)
        .child(close);
    Some(target(target(line, "Roll result"), roll.detail.clone()))
}

pub(crate) fn dismiss(ctx: &StateContext, window: &mut Window) {
    if ctx.take(SHOWN).is_some() {
        window.refresh();
    }
}

pub(crate) fn result(
    ctx: Option<&StateContext>,
    focus: &gpui::FocusHandle,
    link: &RollLink,
) -> Option<gpui::Div> {
    let ctx = ctx?.clone();
    let ((key, rolled), words) = ctx.get(SHOWN)?;
    (key == *focus && rolled == *link).then(|| {
        let away = move |window: &mut Window| dismiss(&ctx, window);
        super::tooltip::pressable("number-result".into(), words, "Roll result", away)
    })
}

pub(crate) fn armed_hint(view: &ArmedView) -> gpui::Div {
    let c = colors();
    super::flex_row()
        .items_start()
        .w_full()
        .gap(XS)
        .child(super::icon(crate::gui::icons::ARMED, Type::Small, c.accent))
        .child(
            super::text(Type::Small, c.text, view.status.clone())
                .min_h(Type::Small.line_px() * 2.0)
                .flex_1()
                .min_w_0(),
        )
}

/// The words give the id: a double click on `Roll damage` does not press `Reroll damage`, which
/// comes to its place.
pub(crate) fn armed_actions(
    view: &ArmedView,
    id: impl Fn(&str) -> ElementId,
    mut bind: impl FnMut(super::Button, ArmedAction) -> super::Button,
) -> gpui::Div {
    super::button::line(view.actions.iter().map(|&(words, action)| {
        let button = if action.continues() {
            super::Button::secondary(id(words), words).reserve_label("Reroll damage")
        } else {
            super::Button::quiet(id(words), words)
        };
        bind(button.density(Density::Read), action)
    }))
}

#[derive(IntoElement)]
struct Modes {
    id: ElementId,
    ask: Rc<rolls::Ask>,
    keyboard: Option<gpui::FocusHandle>,
    inspired: bool,
}

impl RenderOnce for Modes {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if !super::menu::is_open(&self.id, window, cx) {
            return gpui::Empty.into_any_element();
        }
        // A re-read can put another attack at this same button. A new turn can
        // leave the same attack in view. Neither inherits the previous menu.
        let rolls = &super::layer::of(window, cx).rolls;
        if rolls.opened != Some(rolls.offer(&self.ask)) {
            // The menu vanishes just as if the attack left the sheet.
            return gpui::Empty.into_any_element();
        }
        let mut menu = super::LayerMenu::new(self.id);
        for (at, (words, mode, inspired)) in rolls::mode_choices("Roll", self.inspired)
            .into_iter()
            .enumerate()
        {
            let ask = rolls::Ask {
                mode,
                inspired,
                ..(*self.ask).clone()
            };
            let keyboard = self.keyboard.clone();
            let mut item = super::MenuItem::new(words);
            item = match mode {
                rolls::Mode::Advantage if !inspired => item.key("Shift+click"),
                rolls::Mode::Disadvantage => item.key("Ctrl+click"),
                _ => item,
            };
            if at == 0 {
                item = item.heading_before(rolls::link_label(&ask.link).to_owned());
            }
            let item = item
                .on_click(move |_, window, cx| send(ask.clone(), keyboard.as_ref(), window, cx));
            menu = menu.item(item);
        }
        div()
            .absolute()
            .bottom_0()
            .left_0()
            .w_full()
            .child(menu)
            .into_any_element()
    }
}

pub(crate) fn bind(
    element: gpui::Stateful<gpui::Div>,
    owner: ElementId,
    ask: rolls::Ask,
    keyboard: Option<gpui::FocusHandle>,
    inspired: bool,
) -> gpui::Stateful<gpui::Div> {
    let element = element.when(ask.roller.is_none(), |el| el.key_context(ROLL));
    let element = element.on_click(press(ask.clone(), keyboard.clone()));
    modes(element.relative(), owner, ask, keyboard, inspired)
}

pub(crate) fn press(
    click: rolls::Ask,
    control: Option<gpui::FocusHandle>,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
    move |_, window, cx| {
        super::link_card::escape(window, cx);
        let mut ask = click.clone();
        let keys = window.modifiers();
        ask.hold(keys.shift, keys.control || keys.platform);
        send(ask, control.as_ref(), window, cx);
    }
}

fn send(ask: rolls::Ask, control: Option<&gpui::FocusHandle>, window: &mut Window, cx: &mut App) {
    if let Some(host) = cx.try_global::<Host>() {
        if let Some(key) = control {
            pressed(&host.0, key, &ask.link);
        }
        ask.send(&host.0);
        window.refresh();
    }
}

pub(crate) fn button(button: super::Button, ask: rolls::Ask, inspired: bool) -> gpui::Div {
    let owner = button.element_id().clone();
    let button = button.on_click(press(ask.clone(), None));
    let host = super::v_flex().relative().flex_none().child(button);
    modes(host, owner, ask, None, inspired)
}

pub(crate) fn modes<E: InteractiveElement + ParentElement>(
    element: E,
    owner: ElementId,
    ask: rolls::Ask,
    keyboard: Option<gpui::FocusHandle>,
    inspired: bool,
) -> E {
    if !matches!(ask.link, RollLink::D20 { .. }) {
        return element;
    }
    // A compact attack has a button inside the menu trigger. On a right-click
    // keep that button from taking the keyboard before the menu sees the field.
    let element = element.capture_any_mouse_down(|down, window, cx| {
        if down.button == gpui::MouseButton::Right
            && let Some(from) = window.focused(cx)
            && super::find::roll_input(&from, window, cx).is_some()
        {
            window.prevent_default();
        }
    });
    let id = ElementId::from((owner, "roll-modes"));
    let inspired = ask.roller.is_some() && inspired;
    let menu = id.clone();
    let ask = Rc::new(ask);
    let opening = ask.clone();
    let element = super::menu::menu_asks(element, move |window, cx| {
        // A roll in Lookup can also return to Amount when the fight is beside it.
        let rolls = &super::layer::of(window, cx).rolls;
        // The heading can itself be the opener if the DM tries the updated roll.
        let opener = rolls.heading.clone();
        let heading = rolls
            .fight
            .filter(|fight| fight.running)
            .map(|_| opener.unwrap_or_else(|| cx.focus_handle()));
        let rolls = &mut super::layer::of(window, cx).rolls;
        rolls.opened = Some(rolls.offer(&opening));
        rolls.heading = heading.clone();
        super::menu::open_roll(menu.clone(), heading, opening.roller.is_some(), window, cx);
    });
    element.child(Modes {
        id,
        ask,
        keyboard,
        inspired,
    })
}

#[derive(IntoElement)]
pub struct RollNumber {
    id: ElementId,
    words: SharedString,
    ty: Type,
    /// The number is at the end of a row: its label, its detail and the width of its column.
    row: Option<(gpui::AnyElement, SharedString, gpui::Pixels)>,
    link: RollLink,
    entry: std::sync::Arc<str>,
    roller: Option<usize>,
    in_column: bool,
}

impl RollNumber {
    pub fn new(
        id: impl Into<ElementId>,
        words: impl Into<SharedString>,
        ty: Type,
        link: RollLink,
        entry: std::sync::Arc<str>,
    ) -> Self {
        Self {
            id: id.into(),
            words: words.into(),
            ty,
            link,
            row: None,
            entry,
            roller: None,
            in_column: false,
        }
    }

    pub fn row(
        mut self,
        label: impl IntoElement,
        detail: impl Into<SharedString>,
        column: gpui::Pixels,
    ) -> Self {
        self.row = Some((label.into_any_element(), detail.into(), column));
        self
    }

    properties! {
        roller(Option<usize>),
        /// Each number of its column rolls, so it has no dots.
        in_column,
    }

    /// The number in a document that has its own stops. `ring`: the keyboard is on it.
    pub(crate) fn tracked(
        self,
        keyboard: &gpui::FocusHandle,
        ring: bool,
        ctx: Option<&StateContext>,
    ) -> gpui::Stateful<gpui::Div> {
        self.roller(ctx.and_then(rolls::roller))
            .control(keyboard, ring, ctx)
    }

    fn control(
        self,
        keyboard: &gpui::FocusHandle,
        ring: bool,
        ctx: Option<&StateContext>,
    ) -> gpui::Stateful<gpui::Div> {
        let c = colors();
        let answer = result(ctx, keyboard, &self.link);
        let roll = rolls::inline_hint(&self.link);
        let name = rolls::number_name(&self.link, &self.words);
        let ask = rolls::Ask {
            intent: rolls::Intent::Number,
            roller: self.roller,
            ..rolls::Ask::action(ctx, &self.entry, self.link, None)
        };
        let words = super::markdown::select::label(self.words.clone());
        let words = if self.in_column { words } else { words.rolls() };
        let shown = div().child(words);
        #[cfg(test)]
        let shown = super::shown_text(shown, &self.words);
        let row = self.row.is_some();
        let (body, detail) = match self.row {
            None => (shown, String::new()),
            Some((label, detail, column)) => {
                let slot = super::h_flex().w(column).flex_none().justify_center();
                let body = super::h_flex()
                    .w_full()
                    .child(div().flex_1().min_w_0().whitespace_normal().child(label))
                    .child(slot.child(shown));
                let detail = if detail.is_empty() {
                    String::new()
                } else {
                    format!("{detail}.")
                };
                (body, detail)
            }
        };
        let description = rolls::with_mode_hint(&ask.link, detail);
        let label = if self.entry.is_empty() {
            roll.clone()
        } else {
            format!("{} · {roll}", self.entry)
        };
        let (id, known) = (self.id.clone(), super::button::element_name(&self.id));
        let element = super::h_flex()
            .id(self.id)
            .flex_none()
            .justify_center()
            .min_w(MIN_TARGET)
            .min_h(MIN_TARGET)
            .rounded(RADIUS_CONTROL)
            .cursor_pointer()
            .ty(self.ty)
            .text_color(c.text)
            .when(row, |el| el.w_full())
            .hover(|s| s.bg(c.hover))
            .when(ring, |el| el.bg(c.hover))
            .whitespace_nowrap()
            .child(body)
            .relative()
            .role(gpui::Role::Button)
            .aria_label(label)
            .when(!description.is_empty(), |el| {
                el.aria_description(description.clone())
            });
        let element = match answer {
            Some(answer) => element.child(answer),
            None => {
                let hint = if description.is_empty() {
                    roll
                } else {
                    format!("{roll} {description}")
                };
                super::button::visual_hint(element, hint.into(), ring)
            }
        };
        let inspired = ctx.is_some_and(rolls::inspired);
        let element = bind(element, id, ask, Some(keyboard.clone()), inspired);
        target(
            super::target_as(element, name, Some(gpui::Role::Button)),
            known,
        )
    }
}

impl RenderOnce for RollNumber {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let keyboard = focus::own_stop(&self.id, window, cx);
        let shown = super::link_card::keyboard_on(&keyboard, window);
        let ctx = cx.try_global::<Host>().map(|host| &host.0);
        let element = self.control(&keyboard, shown, ctx);
        let ring = focus::Ring::Border;
        focus::tab_stop(element, &keyboard, ring, window, cx)
    }
}
