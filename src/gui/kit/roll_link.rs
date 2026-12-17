//! A number that rolls: an ability's modifier, a save, a skill, a sheet's
//! bonus. Accent words with a quiet underline, at least 24 px each way, the focus colour on hover
//! and the roll's words (`rolls::hint`) as its hover words. A press asks for the roll through the
//! same rolls API as a Markdown dice link (`rolls::ask_pressed`, Shift for advantage, Ctrl for
//! disadvantage): beside the run, a number in a participant's own sheet rolls for them
//! (`.roller(Some(row))`); anywhere else it is a preview. The frame logic routes the ask
//! (`Splat::route_rolls`).
//!
//! ```ignore
//! kit::RollNumber::new(("save", at), "+5", Type::Numeral, link, source)
//! ```
use super::markdown::Host;
use super::{WithTooltip as _, focus, target};
use crate::gui::theme::{
    Density, HAIRLINE_WIDTH, MIN_TARGET, RADIUS_CONTROL, S, Type, TypeExt, TypeFace, XS, colors,
};
use crate::rolls::{ArmedAction, ArmedView};
use crate::state_context::{Slot, StateContext};
use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _,
};
use splat::content::dice_text::RollLink;

// The exact control that asked gets the result. Two readers of the same entry
// can show the same number. The last roll stays in the rail after the next press.
const PRESSED: Slot<gpui::WeakFocusHandle> = Slot::new("number-pressed");
const SHOWN: Slot<(gpui::WeakFocusHandle, SharedString)> = Slot::new("number-shown");

pub(crate) fn pressed(ctx: &StateContext, key: &gpui::FocusHandle) {
    ctx.set(PRESSED, key.downgrade());
}

/// Both a participant's roll and a preview answer beside the number that was pressed.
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

pub(crate) fn result(ctx: Option<&StateContext>, focus: &gpui::FocusHandle) -> Option<gpui::Div> {
    let (key, words) = ctx?.get(SHOWN)?;
    (key == *focus).then(|| {
        super::layer::passive(&"number-result".into(), move |width, _| {
            target(
                super::tooltip::tip_box(words)
                    .max_w(width.min(super::super::theme::TOOLTIP_WIDTH))
                    .whitespace_normal(),
                "Roll result",
            )
            .into_any_element()
        })
    })
}

/// Shared by action tiles, the pinned card and the compact controls beside Lookup.
/// A save's result can wrap. Reserve its two lines and the wider reroll button up front.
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

/// Run's pinned actions also fit beside a compact instruction.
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
                } else if action == ArmedAction::HalfMade {
                    super::Button::quiet(id(at), "Half on save")
                        .name(words)
                        .hint(words)
                } else {
                    super::Button::quiet(id(at), words)
                };
                bind(button.density(Density::Read), action)
            }),
    )
}

#[derive(IntoElement)]
pub struct RollNumber {
    id: ElementId,
    words: SharedString,
    ty: Type,
    layout: Layout,
    link: RollLink,
    entry: crate::rolls::RollSource,
    roller: Option<usize>,
}

enum Layout {
    Number,
    Score(SharedString),
    Row {
        label: gpui::AnyElement,
        detail: SharedString,
        column: gpui::Pixels,
    },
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
            layout: Layout::Number,
            entry,
            roller: None,
        }
    }

    /// An ability score beside the modifier inside the same button.
    pub fn score(mut self, words: impl Into<SharedString>) -> Self {
        self.layout = Layout::Score(words.into());
        self
    }

    /// The whole row rolls. Keep the number centred in the last column and
    /// include the row's scores or marks in the accessible name and hover.
    pub fn row(
        mut self,
        label: impl IntoElement,
        detail: impl Into<SharedString>,
        column: gpui::Pixels,
    ) -> Self {
        self.layout = Layout::Row {
            label: label.into_any_element(),
            detail: detail.into(),
            column,
        };
        self
    }

    /// The run's row that rolls it, or `None` for a preview.
    pub fn roller(mut self, roller: Option<usize>) -> Self {
        self.roller = roller;
        self
    }

    /// The reader owns the Tab stop and reveal. Capture the actor while its
    /// entry is being drawn, before another reader can supply a different one.
    pub(crate) fn in_reader(
        self,
        keyboard: &gpui::FocusHandle,
        focused: bool,
        ctx: Option<&StateContext>,
    ) -> gpui::Stateful<gpui::Div> {
        let id = super::button::element_name(&self.id);
        let words = self.words.clone();
        let (element, hint) = self
            .roller(ctx.and_then(crate::rolls::roller))
            .control(keyboard, ctx);
        let element = element
            .h(Density::Read.control())
            .min_w(Density::Read.control())
            .px(S);
        let element = super::button::with_hint(element, hint.into(), focused);
        target(super::named_target(element, gpui::Role::Button, words), id)
    }

    fn control(
        self,
        keyboard: &gpui::FocusHandle,
        ctx: Option<&StateContext>,
    ) -> (gpui::Stateful<gpui::Div>, String) {
        let c = colors();
        // A Party preview has a fixed place beneath the name. A live Run roll
        // still answers at its control, as do file-backed and plain readers.
        let answer = if self.entry.sheet_id().is_some() && self.roller.is_none() {
            None
        } else {
            result(ctx, keyboard)
        };
        let control = keyboard.clone();
        let mut hint = crate::rolls::hint(&self.link);
        let (link, entry, roller) = (self.link, self.entry, self.roller);
        let shown = div().child(super::markdown::select::label(self.words.clone()));
        #[cfg(test)]
        let shown = super::shown_text(shown, &self.words);
        let number = roll_label(shown);
        let row = matches!(self.layout, Layout::Row { .. });
        let body = match self.layout {
            Layout::Score(score) => {
                hint = format!("{score}. {hint}");
                super::fact::roll_tile(&score, number)
            }
            Layout::Row {
                label,
                detail,
                column,
            } => {
                if !detail.is_empty() {
                    hint = format!("{detail}. {hint}");
                }
                super::h_flex()
                    .w_full()
                    .child(div().flex_1().min_w_0().whitespace_normal().child(label))
                    .child(
                        super::h_flex()
                            .w(column)
                            .flex_none()
                            .justify_center()
                            .child(number),
                    )
            }
            Layout::Number => number,
        };
        let element = div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .min_w(MIN_TARGET)
            .min_h(MIN_TARGET)
            .rounded(RADIUS_CONTROL)
            .cursor_pointer()
            .ty(self.ty)
            .text_color(c.accent)
            .when(row, |el| el.w_full())
            .hover(move |s| {
                let s = s.text_color(c.focus);
                if row { s.bg(c.hover) } else { s }
            })
            .whitespace_nowrap()
            .child(body)
            .relative()
            .children(answer)
            .on_click(move |_, window, cx| {
                let Some(ctx) = cx.try_global::<Host>().map(|host| host.0.clone()) else {
                    return;
                };
                // What the ask names is set as it goes, so whatever drew last does not decide.
                pressed(&ctx, &control);
                crate::rolls::set_roller(&ctx, roller);
                let keys = window.modifiers();
                crate::rolls::ask_pressed(
                    &ctx,
                    &entry,
                    &link,
                    keys.shift,
                    keys.control || keys.platform,
                );
                crate::rolls::set_roller(&ctx, None);
                // The next frame's logic routes the ask (`Splat::route_rolls`).
                window.refresh();
            });
        (element, hint)
    }
}

/// The same quiet underline marks a roll in a score, a row or a spell tile.
pub(super) fn roll_label(shown: impl IntoElement) -> gpui::Div {
    div()
        .border_b(HAIRLINE_WIDTH)
        .border_color(colors().accent.opacity(0.6))
        .child(shown)
}

impl RenderOnce for RollNumber {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let keyboard = focus::own_handle(&self.id, window, cx).tab_stop(true);
        let name = format!("{} {}", crate::rolls::link_label(&self.link), self.words);
        let row = matches!(self.layout, Layout::Row { .. });
        let (element, hint) = self.control(&keyboard, cx.try_global::<Host>().map(|host| &host.0));
        let element = element
            .role(gpui::Role::Button)
            .aria_label(SharedString::from(hint.clone()))
            .with_tooltip(hint);
        let ring = if keyboard.is_focused(window) && window.last_input_was_keyboard() {
            focus::Ring::Border
        } else {
            focus::Ring::None
        };
        let element = focus::tab_stop_due(element, &keyboard, ring, false);
        #[cfg(test)]
        let element = element.children(keyboard.is_focused(window).then(focus::probe_focused));
        div()
            .flex()
            .flex_none()
            .when(row, |el| el.w_full())
            .child(target(element, name))
            .children(focus::field_ask(&keyboard, window, cx))
    }
}
