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
    Density, HAIRLINE_WIDTH, MIN_TARGET, RADIUS_CONTROL, Type, TypeExt, TypeFace, XS, colors,
};
use crate::rolls::{ArmedAction, ArmedView};
use crate::state_context::{Slot, StateContext};
use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div,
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
    score: Option<SharedString>,
    link: RollLink,
    entry: crate::rolls::RollSource,
    roller: Option<usize>,
    marked: Option<SharedString>,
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
            score: None,
            entry,
            roller: None,
            marked: None,
        }
    }

    properties! {
        /// An ability score beside the modifier inside the same button.
        score(text),
        /// A fact marked by a dot beside the number, such as proficiency.
        marked(text),
    }

    /// The run's row that rolls it, or `None` for a preview.
    pub fn roller(mut self, roller: Option<usize>) -> Self {
        self.roller = roller;
        self
    }
}

impl RenderOnce for RollNumber {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors();
        let keyboard = focus::own_handle(&self.id, window, cx).tab_stop(true);
        // A Party preview has a fixed place beneath the name. A live Run roll
        // still answers at its control, as do file-backed and plain readers.
        let answer = if self.entry.sheet_id().is_some() && self.roller.is_none() {
            None
        } else {
            result(cx.try_global::<Host>().map(|host| &host.0), &keyboard)
        };
        let control = keyboard.clone();
        let mut hint = crate::rolls::hint(&self.link);
        if let Some(detail) = &self.marked {
            hint = format!("{detail}. {hint}");
        }
        if let Some(score) = &self.score {
            hint = format!("{score}. {hint}");
        }
        let name = format!("{} {}", crate::rolls::link_label(&self.link), self.words);
        let (link, entry, roller) = (self.link, self.entry, self.roller);
        let shown = div().child(super::markdown::select::label(self.words.clone()));
        #[cfg(test)]
        let shown = super::shown_text(shown, &self.words);
        let number = div()
            .border_b(HAIRLINE_WIDTH)
            .border_color(c.accent.opacity(0.6))
            .child(shown);
        let body = match self.score {
            Some(score) => super::fact::roll_tile(&score, number),
            None => number,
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
            .role(gpui::Role::Button)
            .ty(self.ty)
            .text_color(c.accent)
            .hover(move |s| s.text_color(c.focus))
            .whitespace_nowrap()
            .aria_label(SharedString::from(hint.clone()))
            .child(body)
            .children(self.marked.map(|_| {
                div()
                    .absolute()
                    .right(-XS * 2.)
                    .size(XS)
                    .rounded_full()
                    .bg(c.accent)
            }))
            .relative()
            .children(answer)
            .with_tooltip(hint)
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
            .child(target(element, name))
            .children(focus::field_ask(&keyboard, window, cx))
    }
}
