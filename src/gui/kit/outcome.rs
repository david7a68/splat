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
    choices: Choices<AnyElement>,
    after: Vec<AnyElement>,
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
            choices: Choices::new(),
            after: Vec::new(),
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

    /// The control owns its role even when it has a help line. A quiet action
    /// at the start of the band aligns its words with the message when it wraps.
    pub fn action(self, action: impl MessageAction) -> Self {
        self.choice(action, None)
    }

    pub(super) fn choice(mut self, action: impl MessageAction, help: Option<String>) -> Self {
        let action = if self.choices.safe.is_empty() && !action.is_destructive() {
            let first = action.at_text_edge();
            self.hang = first.hang();
            first
        } else {
            action
        };
        self.choices.push(action, |action| {
            if self.layout == ActionLayout::WithHelp {
                v_flex()
                    .w_full()
                    .items_start()
                    .gap(XS)
                    .child(action)
                    .children(help.map(super::field::help))
                    .into_any_element()
            } else {
                action.into_any_element()
            }
        });
        assert!(
            self.choices.destructive.len() <= 1,
            "a message has one losing choice"
        );
        self
    }

    /// Copy, take the file, then write the draft. An irreversible choice
    /// opens a menu with Cancel first. The owner still checks the reviewed bytes.
    pub fn draft_choices(
        self,
        keep: (impl Into<gpui::ElementId>, impl Into<SharedString>),
        discard: (impl Into<gpui::ElementId>, impl Into<SharedString>),
        risk: DraftRisk,
        choose: impl Fn(&crate::design::DraftChoice, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> Self {
        use crate::design::DraftChoice;
        let choose = std::rc::Rc::new(choose);
        let mut message = match risk {
            DraftRisk::ConfirmNext => self,
            DraftRisk::Undo => self.detail(super::secondary_text("You can undo a reload.")),
            DraftRisk::Missing => self.detail(super::secondary_text("You can undo a discard.")),
            DraftRisk::Write => self.detail(super::secondary_text(
                "You can undo a reload. Replacing the file cannot be undone.",
            )),
            DraftRisk::Both => self.detail(super::secondary_text(
                "Copy the words you want to keep. You cannot undo either choice.",
            )),
        };
        for (id, label, choice, confirm) in [
            (
                discard.0.into(),
                discard.1.into(),
                DraftChoice::Discard,
                matches!(risk, DraftRisk::Both).then_some("Discard my draft"),
            ),
            (
                keep.0.into(),
                keep.1.into(),
                DraftChoice::Keep,
                (matches!(risk, DraftRisk::Write | DraftRisk::Both)).then_some("Replace file"),
            ),
        ] {
            let choose = choose.clone();
            let button = super::Button::secondary(id.clone(), label).density(Density::Read);
            message = if let Some(confirm) = confirm {
                message.action(
                    super::MenuButton::new(
                        gpui::ElementId::NamedChild(std::sync::Arc::new(id), "confirm".into()),
                        button,
                    )
                    .heading("You cannot undo this.")
                    .item(super::MenuItem::new("Cancel").on_click(|_, _, _| {}))
                    .item(
                        super::MenuItem::new(confirm)
                            .destructive()
                            .on_click(move |_, window, cx| choose(&choice, window, cx)),
                    ),
                )
            } else {
                message.action(button.on_click(move |_, window, cx| choose(&choice, window, cx)))
            };
        }
        message
    }

    /// Keep both texts available before a reload. Copy exactly the version in the comparison.
    pub fn copy_draft(
        self,
        id: impl Into<gpui::ElementId>,
        draft: impl Into<SharedString>,
    ) -> Self {
        self.action(CopyDraft {
            id: id.into(),
            draft: draft.into(),
        })
    }

    /// A line under the actions, at the words' edge (a blocked Undo's reason).
    pub fn after(mut self, line: impl IntoElement) -> Self {
        self.after.push(line.into_any_element());
        self
    }

    /// The message's Dismiss (a `kit::IconButton` `×`), at the right end of its first line: the
    /// message stays within one list measure unless it also has an action band.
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
        let band = self.choices.band(self.layout);
        let simple = self.dismiss.is_some() && band.is_none();
        let words: Div = v_flex().when(!simple, |body| body.flex_1()).min_w_0();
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
        let full_width = self.dismiss.is_some() && !simple;
        let words = if full_width {
            words.max_w(LIST_MEASURE)
        } else {
            words
        };
        flex_row()
            .items_start()
            // In a row it gives way to the row's other parts, and its words wrap there.
            .min_w_0()
            .when(!full_width, |message| message.max_w(LIST_MEASURE))
            .when(full_width, |message| message.w_full())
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
                        .when(full_width, |close| close.ml_auto())
                        .items_center()
                        .h(ty.line_px())
                        .child(dismiss),
                )
            })
    }
}

/// Keep the role and alignment available until the layout has placed the
/// control. An erased element cannot tell us whether a press loses work.
pub trait MessageAction: placement::Placement {}
impl<T: placement::Placement> MessageAction for T {}

pub(super) use placement::Placement;

mod placement {
    pub trait Placement: gpui::IntoElement + Sized {
        fn is_destructive(&self) -> bool {
            false
        }

        fn at_text_edge(self) -> Self {
            self
        }

        fn hang(&self) -> gpui::Pixels {
            gpui::px(0.0)
        }
    }
}

impl Placement for super::Button {
    fn is_destructive(&self) -> bool {
        super::Button::is_destructive(self)
    }

    fn at_text_edge(self) -> Self {
        super::Button::at_text_edge(self)
    }

    fn hang(&self) -> gpui::Pixels {
        super::Button::hang(self)
    }
}

#[derive(Clone, Copy)]
pub enum DraftRisk {
    /// The owner shows a separate confirmation bound to the reviewed file.
    ConfirmNext,
    /// Reload can be undone. The owner also keeps Undo for its writes.
    Undo,
    /// No file to reload. Removal keeps an Undo.
    Missing,
    /// Only replacing the file needs confirmation.
    Write,
    /// Neither choice can be undone.
    Both,
}

#[derive(IntoElement)]
struct CopyDraft {
    id: gpui::ElementId,
    draft: SharedString,
}

impl Placement for CopyDraft {}

impl RenderOnce for CopyDraft {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(
            gpui::ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "receipt".into()),
            cx,
            |_, _| None::<super::Copied<SharedString>>,
        );
        let copied = state.read(cx).as_ref().and_then(super::Copied::owner) == Some(&self.draft);
        super::Button::secondary(self.id, "Copy my draft")
            .copied(copied)
            .density(Density::Read)
            .on_click(move |_, window, cx| {
                let receipt =
                    super::Copied::write(self.draft.clone(), self.draft.to_string(), window, cx);
                state.update(cx, |state, _| *state = Some(receipt));
            })
    }
}

impl Placement for super::IconButton {}
impl Placement for super::Link {}
impl Placement for super::MenuButton {
    fn hang(&self) -> gpui::Pixels {
        self.button_trigger()
            .map_or(gpui::px(0.), super::Button::hang)
    }

    fn at_text_edge(self) -> Self {
        super::MenuButton::at_text_edge(self)
    }
}

/// Dialogs keep their buttons until focus is assigned. Messages can add
/// help to each control. Both classify the original control before that step.
pub(super) struct Choices<T> {
    pub(super) safe: Vec<T>,
    destructive: Vec<T>,
}

impl<T: IntoElement> Choices<T> {
    pub(super) fn new() -> Self {
        Self {
            safe: Vec::new(),
            destructive: Vec::new(),
        }
    }

    pub(super) fn push<A: MessageAction>(&mut self, action: A, draw: impl FnOnce(A) -> T) {
        let group = if action.is_destructive() {
            &mut self.destructive
        } else {
            &mut self.safe
        };
        group.push(draw(action));
    }

    /// Keep the visual and keyboard order the same. The gap is between
    /// groups, so a destructive choice that wraps starts at the text edge.
    pub(super) fn row(self) -> Div {
        if self.destructive.is_empty() {
            return wrapping_row().gap(S).children(self.safe);
        }
        let safe = (!self.safe.is_empty()).then(|| wrapping_row().gap(S).children(self.safe));
        wrapping_row()
            .gap_x(L)
            .gap_y(S)
            .children(safe)
            .children(self.destructive)
    }

    fn band(self, layout: ActionLayout) -> Option<Div> {
        if self.safe.is_empty() && self.destructive.is_empty() {
            return None;
        }
        if layout == ActionLayout::WithHelp {
            let safe =
                (!self.safe.is_empty()).then(|| v_flex().items_start().gap(L).children(self.safe));
            return Some(
                v_flex()
                    .items_start()
                    .gap(M)
                    .children(safe)
                    .children(self.destructive),
            );
        }
        Some(self.row())
    }
}
