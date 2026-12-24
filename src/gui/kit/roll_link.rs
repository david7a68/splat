use super::markdown::Host;
use super::{WithTooltip as _, focus, target};
use crate::gui::theme::{
    Density, MIN_TARGET, RADIUS_CONTROL, S, Type, TypeExt, TypeFace, XS, colors,
};
use crate::rolls::{self, ArmedAction, ArmedView};
use crate::state_context::{Slot, StateContext};
use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _,
};
use splat::content::dice_text::RollLink;

/// A press belongs to its control and its roll: after a read the control can hold another roll.
type Pressed = (gpui::WeakFocusHandle, RollLink);
const PRESSED: Slot<Pressed> = Slot::new("number-pressed");
const SHOWN: Slot<(Pressed, SharedString)> = Slot::new("number-shown");

pub(crate) fn pressed(ctx: &StateContext, key: &gpui::FocusHandle, link: &RollLink) {
    ctx.set(PRESSED, (key.downgrade(), link.clone()));
}

pub(crate) fn show(ctx: &StateContext, preview: Option<&str>, live: Option<&crate::rolls::Rolled>) {
    if let Some(key) = ctx.take(PRESSED) {
        let roll = preview
            .map(str::to_owned)
            .or_else(|| live.map(crate::rolls::Rolled::line));
        ctx.put(SHOWN, roll.map(|words| (key, words.into())));
    } else if preview.is_none() && live.is_none() {
        ctx.take(SHOWN);
    }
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

pub fn armed_line(
    view: &ArmedView,
    id: impl Fn(usize) -> ElementId,
    bind: impl FnMut(super::Button, ArmedAction) -> super::Button,
) -> gpui::Div {
    super::v_flex()
        .gap(XS)
        .child(armed_hint(view))
        .child(armed_actions(view, id, bind))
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

pub(crate) fn armed_actions(
    view: &ArmedView,
    id: impl Fn(usize) -> ElementId,
    mut bind: impl FnMut(super::Button, ArmedAction) -> super::Button,
) -> gpui::Div {
    super::button::line(
        view.actions
            .iter()
            .enumerate()
            .map(|(at, &(words, action))| {
                let button = if action.continues() {
                    super::Button::secondary(id(at), words).reserve_label("Reroll damage")
                } else {
                    super::Button::quiet(id(at), words)
                };
                bind(button.density(Density::Read), action)
            }),
    )
}

#[derive(IntoElement)]
struct Modes {
    id: ElementId,
    ask: rolls::Ask,
    keyboard: Option<gpui::FocusHandle>,
    inspired: bool,
}

impl RenderOnce for Modes {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if !super::menu::is_open(&self.id, window, cx) {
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
                ..self.ask.clone()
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
    let id = ElementId::from((owner, "roll-modes"));
    let pointer = id.clone();
    let keys = id.clone();
    let inspired = ask.roller.is_some() && inspired;
    element
        .on_mouse_down(gpui::MouseButton::Right, move |_, window, cx| {
            super::menu::open_popup(pointer.clone(), window, cx);
            cx.stop_propagation();
        })
        .on_key_down(move |event, window, cx| {
            let key = &event.keystroke;
            if (key.key == "f10" && key.modifiers.shift) || key.key == "menu" {
                super::menu::open_popup(keys.clone(), window, cx);
                cx.stop_propagation();
            }
        })
        .child(Modes {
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
    entry: crate::rolls::RollSource,
    roller: Option<usize>,
}

impl RollNumber {
    pub fn new(
        id: impl Into<ElementId>,
        words: impl Into<SharedString>,
        ty: Type,
        link: RollLink,
        entry: crate::rolls::RollSource,
    ) -> Self {
        Self {
            id: id.into(),
            words: words.into(),
            ty,
            link,
            row: None,
            entry,
            roller: None,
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

    properties! { roller(Option<usize>), }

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
        let mut hint = rolls::hint(&self.link);
        let name = rolls::number_name(&self.link, &self.words);
        let ask = rolls::Ask {
            intent: rolls::Intent::Number,
            roller: self.roller,
            ..rolls::Ask::action(ctx, &self.entry, self.link, None)
        };
        let shown = div().child(super::markdown::select::label(self.words.clone()));
        #[cfg(test)]
        let shown = super::shown_text(shown, &self.words);
        let number = roll_label(shown);
        let row = self.row.is_some();
        let body = match self.row {
            None => number,
            Some((label, detail, column)) => {
                if !detail.is_empty() {
                    hint = format!("{detail}. {hint}");
                }
                let slot = super::h_flex().w(column).flex_none().justify_center();
                super::h_flex()
                    .w_full()
                    .child(div().flex_1().min_w_0().whitespace_normal().child(label))
                    .child(slot.child(number))
            }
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
            .whitespace_nowrap()
            .child(body)
            .relative()
            .role(gpui::Role::Button)
            .aria_label(hint.clone());
        let element = match answer {
            Some(answer) => element.child(answer),
            None => super::button::with_hint(element, hint.into(), ring),
        };
        let inspired = ctx.is_some_and(rolls::inspired);
        let element = bind(element, id, ask, Some(keyboard.clone()), inspired);
        target(target(element, name), known)
    }
}

/// The look of each number that rolls: text on a small fill, as `Look::roll` in a note.
pub(super) fn roll_label(shown: impl IntoElement) -> gpui::Div {
    let edge = XS / 2.0;
    div()
        .px(edge)
        .mx(-edge)
        .rounded(RADIUS_CONTROL)
        .bg(colors().raised_hover)
        .child(shown)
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
