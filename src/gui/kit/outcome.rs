//! A message line (`design::outcome`'s look): a bar and an icon in the tone's colour, the words in
//! the text colour, and the message's actions `L` after the words when they fit on the words'
//! line, else under the words, at their edge (FK3).
//!
//! Where a message goes is the page's rule: a pane's results, reasons and notices sit
//! in its footer (`kit::Pane::footer`); a notice that came by itself sits at the top of the pane's
//! body; a row's fault sits on its row. The tone comes from what happened (`Tone`), never from the
//! caller's taste: Error for a failure, Warning for a risk, Success for a done act, Info otherwise.
use crate::gui::kit::{flex_row, v_flex, wrapping_row};
use crate::gui::theme::TypeFace;
use crate::gui::theme::{Density, L, LIST_MEASURE, M, MARK_WIDTH, S, Type, TypeExt, XS, colors};
use gpui::{
    AnyElement, App, Div, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window,
    div, prelude::*,
};

pub use crate::design::Tone;

#[derive(Clone, Copy, PartialEq)]
enum ActionLayout {
    Inline,
    Below,
    WithHelp,
}

/// One message: its tone, words, and actions (usually `kit::Button`s; Undo first, quiet).
///
/// ```ignore
/// kit::Message::new(Tone::Success, "Saved “Bridge Ambush”.")
///     .action(kit::Button::quiet("undo-save", "Undo").on_click(...))
/// ```
#[derive(IntoElement)]
pub struct Message {
    tone: Tone,
    words: SharedString,
    small: bool,
    details: Vec<AnyElement>,
    actions: Vec<AnyElement>,
    after: Vec<AnyElement>,
    destructive: Option<AnyElement>,
    dismiss: Option<AnyElement>,
    layout: ActionLayout,
    whole: Option<(gpui::ElementId, SharedString)>,
    /// How far the first action hangs left of its place (`Button::hang`).
    hang: gpui::Pixels,
}

impl Message {
    pub fn new(tone: Tone, words: impl Into<SharedString>) -> Self {
        Self {
            tone,
            words: words.into(),
            small: false,
            details: Vec::new(),
            actions: Vec::new(),
            after: Vec::new(),
            destructive: None,
            dismiss: None,
            layout: ActionLayout::Inline,
            whole: None,
            hang: gpui::px(0.0),
        }
    }

    /// The width before a message's text edge: its mark, the room after it and its widest icon.
    pub fn lead(window: &Window) -> gpui::Pixels {
        let icon = [Tone::Info, Tone::Success, Tone::Warning, Tone::Error]
            .into_iter()
            .map(|tone| {
                super::measure::icon_width(window, Type::Body, tone.parts_in(colors().result).0)
            })
            .fold(gpui::px(0.0), gpui::Pixels::max);
        MARK_WIDTH + (S - MARK_WIDTH + gpui::px(1.0)) + icon + XS
    }

    /// The words are a shorter form of `whole` (a fitted notice): `whole` is their name and
    /// their hover. `id` names the words' hover.
    pub fn whole(mut self, id: impl Into<gpui::ElementId>, whole: impl Into<SharedString>) -> Self {
        self.whole = Some((id.into(), whole.into()));
        self
    }

    properties! {
        /// `Small` words (a row's own fault).
        small,
    }

    /// Wrap the action row under the message, even when it fits beside it.
    pub fn actions_under(mut self) -> Self {
        self.layout = ActionLayout::Below;
        self
    }

    /// Each choice occupies a line with its help. Other action rows can
    /// still wrap together under a message without taking this spacing.
    pub(super) fn helped(mut self) -> Self {
        self.layout = ActionLayout::WithHelp;
        self
    }

    /// A line under the words, before the actions (a help line, the file a message is about).
    pub fn detail(mut self, detail: impl IntoElement) -> Self {
        self.details.push(detail.into_any_element());
        self
    }

    /// An action: `L` after the words when all the actions fit on the words' line, else under
    /// the words, the first at their edge. The safe choice comes first. The first action's hang
    /// (`MessageAction::hang`, a `line_start` control's) is the message's: beside the words the
    /// gap before it grows by as much, so it stands `L` after them, and on a line of its own its
    /// words start at the text edge. No caller sets it apart from its control (#1178).
    pub fn action(mut self, action: impl MessageAction) -> Self {
        if self.actions.is_empty() {
            self.hang = action.hang();
        }
        self.actions.push(action.into_any_element());
        self
    }

    /// The two choices for a draft and a conflicting file. The owner supplies
    /// the exact operations and keeps their IDs across a change of state.
    pub fn draft_choices(
        self,
        keep: (impl Into<gpui::ElementId>, impl Into<SharedString>),
        discard: (impl Into<gpui::ElementId>, impl Into<SharedString>),
        choose: impl Fn(&crate::design::DraftChoice, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> Self {
        use crate::design::DraftChoice;
        let choose = std::rc::Rc::new(choose);
        let save = choose.clone();
        self.action(
            super::Button::secondary(keep.0, keep.1)
                .density(Density::Read)
                .on_click(move |_, window, cx| save(&DraftChoice::Keep, window, cx)),
        )
        .destructive(
            super::Button::destructive(discard.0, discard.1)
                .density(Density::Read)
                .on_click(move |_, window, cx| choose(&DraftChoice::Discard, window, cx)),
        )
    }

    /// Keep both texts available before a reload. Copy exactly the version in the comparison.
    pub fn copy_draft(
        self,
        id: impl Into<gpui::ElementId>,
        draft: impl Into<SharedString>,
    ) -> Self {
        self.detail(super::secondary_text("Overwrite replaces the changed text in the file. To keep both edits, copy your draft, reload, then paste the words you want."))
            .action(CopyDraft { id: id.into(), draft: draft.into() })
    }

    /// A line under the actions, at the words' edge (a blocked Undo's reason).
    pub fn after(mut self, line: impl IntoElement) -> Self {
        self.after.push(line.into_any_element());
        self
    }

    /// The action that loses data, after the others with exactly `L` before it.
    pub fn destructive(mut self, action: impl IntoElement) -> Self {
        assert!(
            self.destructive.is_none(),
            "a message has one losing choice"
        );
        self.destructive = Some(action.into_any_element());
        self
    }

    /// The message's Dismiss (a `kit::IconButton` `×`), at the right end of its first line: the
    /// message then takes its parent's width, its words still at most `LIST_MEASURE` wide.
    pub fn dismiss(mut self, control: impl IntoElement) -> Self {
        self.dismiss = Some(control.into_any_element());
        self
    }
}

impl RenderOnce for Message {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (icon, color) = self.tone.parts_in(colors().result);
        let ty = if self.small { Type::Small } else { Type::Body };
        let words = div().ty(ty).text_color(colors().text).min_w_0();
        #[cfg(test)]
        let words = super::shown_text(words, &self.words);
        let words = words.child(self.words.clone());
        let text = match self.whole {
            Some((id, whole)) => super::target(
                // The whole words are the shortened words' accessible name in the app (a
                // screen reader says them), as they are their hover.
                div().min_w_0().child(super::WithTooltip::with_tooltip(
                    words
                        .id(id)
                        .role(gpui::Role::Label)
                        .aria_label(whole.clone()),
                    whole.clone(),
                )),
                whole,
            )
            .into_any_element(),
            None => super::target(words, self.words).into_any_element(),
        };
        let band = actions_band(self.actions, self.destructive, self.layout);
        let words: Div = v_flex().flex_1().min_w_0();
        let words = if self.details.is_empty() && self.layout == ActionLayout::Inline {
            // FK3: the actions start `L` after the words' last letter when they fit on the words'
            // line, else on a line under the words, at their edge. A column gap lies only between
            // parts on one line, so a wrapped band starts at the edge. The band reaches as far
            // above the words' line as its controls are taller than it.
            let overhang = (Density::Read.control() - ty.line_px()) / 2.0;
            words.child(
                flex_row()
                    .flex_wrap()
                    .items_start()
                    .gap_x(L + self.hang)
                    .gap_y(XS + overhang)
                    .child(text)
                    .when_some(band, |head, band| head.child(band.min_w_0().mt(-overhang))),
            )
        } else {
            words
                .gap(XS)
                .child(text)
                .children(self.details)
                .when_some(band, |words, band| words.child(band))
        };
        let words = if self.after.is_empty() {
            words
        } else {
            words.gap(XS).children(self.after)
        };
        let dismissed = self.dismiss.is_some();
        let words = if dismissed {
            words.max_w(LIST_MEASURE)
        } else {
            words
        };
        flex_row()
            .items_start()
            // In a row it gives way to the row's other parts, and its words wrap there.
            .min_w_0()
            .when(!dismissed, |message| message.max_w(LIST_MEASURE))
            .when(dismissed, |message| message.w_full())
            .border_l(MARK_WIDTH)
            .border_color(color)
            .pl(S - MARK_WIDTH + gpui::px(1.0))
            .gap(XS)
            .child(
                div()
                    .icon_font(ty)
                    .text_color(color)
                    .flex_none()
                    .child(SharedString::new_static(icon)),
            )
            .child(words)
            .when_some(self.dismiss, |message, dismiss| {
                // Centred on the words' first line; the control is taller than the line, so it
                // reaches out above and below it evenly.
                message.child(
                    div()
                        .flex()
                        .flex_none()
                        .ml_auto()
                        .items_center()
                        .h(ty.line_px())
                        .child(dismiss),
                )
            })
    }
}

/// A control that a message holds as an action (`Message::action`): how far it hangs left of
/// its place. Only a `line_start` control hangs (`Button::hang`); the others keep the default.
pub trait MessageAction: IntoElement {
    fn hang(&self) -> gpui::Pixels {
        gpui::px(0.0)
    }
}

impl MessageAction for super::Button {
    fn hang(&self) -> gpui::Pixels {
        super::Button::hang(self)
    }
}

#[derive(IntoElement)]
struct CopyDraft {
    id: gpui::ElementId,
    draft: SharedString,
}

impl MessageAction for CopyDraft {}

impl RenderOnce for CopyDraft {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        const LABEL: &str = "Copy my draft";
        let state = window.use_keyed_state(
            gpui::ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "receipt".into()),
            cx,
            |_, _| None::<super::Copied<SharedString>>,
        );
        let copied = state.read(cx).as_ref().and_then(super::Copied::owner) == Some(&self.draft);
        super::Button::secondary(self.id, if copied { "Copied" } else { LABEL })
            .name(LABEL)
            .reserve_label(LABEL)
            .density(Density::Read)
            .on_click(move |_, window, cx| {
                let receipt =
                    super::Copied::write(self.draft.clone(), self.draft.to_string(), window, cx);
                state.update(cx, |state, _| *state = Some(receipt));
            })
    }
}

impl MessageAction for super::IconButton {}
impl MessageAction for super::Link {}
impl MessageAction for AnyElement {}
impl MessageAction for Div {}
impl MessageAction for gpui::Stateful<Div> {}

/// The actions in one band: the safe ones `S` apart, then the one that loses data `L` after them.
/// The safe ones are one wrapping row, joined with the destructive one by a gap that lies only
/// between parts on one line, so a destructive action that wraps starts at the text edge.
fn actions_band(
    actions: Vec<AnyElement>,
    destructive: Option<AnyElement>,
    layout: ActionLayout,
) -> Option<Div> {
    if actions.is_empty() && destructive.is_none() {
        return None;
    }
    if layout == ActionLayout::WithHelp {
        let safe = (!actions.is_empty()).then(|| v_flex().items_start().gap(L).children(actions));
        return Some(
            v_flex()
                .items_start()
                .gap(M)
                .children(safe)
                .children(destructive),
        );
    }
    Some(choices(actions, destructive))
}

/// One reading and keyboard order for messages and dialogs. A destructive
/// choice always follows the safe choices, with its own gap.
pub(super) fn choices(
    actions: Vec<impl IntoElement>,
    destructive: impl IntoIterator<Item = impl IntoElement>,
) -> Div {
    let safe = (!actions.is_empty()).then(|| wrapping_row().gap(S).children(actions));
    wrapping_row()
        .gap_x(L)
        .gap_y(S)
        .children(safe)
        .children(destructive)
}
