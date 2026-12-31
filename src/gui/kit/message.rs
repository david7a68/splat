//! One message: a bar and an icon in the tone's colour, the words, and the actions. The tone
//! comes from what happened, never from taste.
use super::{Button, Copied, Link, MenuButton, MenuItem, flex_row, v_flex, wrapping_row};
use crate::design::DraftChoice;
use crate::gui::theme::{
    Density, L, LIST_MEASURE, MARK_WIDTH, S, Type, TypeExt, TypeFace, XS, colors,
};
use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, IntoElement, ParentElement, Pixels, RenderOnce,
    SharedString, Styled, Window, div, prelude::*, px,
};
use std::{rc::Rc, sync::Arc};

pub use crate::design::Tone;

/// An erased element cannot say whether a press loses work.
pub trait MessageAction: IntoElement + Sized {
    fn is_destructive(&self) -> bool {
        false
    }

    fn at_text_edge(self) -> Self {
        self
    }

    /// How far it hangs left of its place at the text edge.
    fn hang(&self) -> Pixels {
        px(0.)
    }

    fn is_undo(&self) -> bool {
        false
    }
}

impl MessageAction for Button {
    fn is_destructive(&self) -> bool {
        Button::is_destructive(self)
    }

    fn at_text_edge(self) -> Self {
        Button::at_text_edge(self)
    }

    fn hang(&self) -> Pixels {
        Button::hang(self)
    }

    fn is_undo(&self) -> bool {
        self.undo
    }
}

impl MessageAction for MenuButton {
    fn is_destructive(&self) -> bool {
        self.button_trigger().is_some_and(Button::is_destructive)
    }

    fn at_text_edge(self) -> Self {
        self.map_button(super::Button::at_text_edge)
    }

    fn hang(&self) -> Pixels {
        self.button_trigger().map_or(px(0.), Button::hang)
    }
}

impl MessageAction for Link {}
impl MessageAction for CopyDraft {}

/// Choices after a message or in a dialog: the safe ones first, then `L`, then the one that
/// loses something.
pub(super) struct Choices<T> {
    /// Each choice keeps its own reach into the gutter, even when Undo moves away.
    safe: Vec<(T, Pixels)>,
    destructive: Vec<T>,
    /// Where the Undo stands in `safe`. The callers can add it in any order.
    undo: Option<usize>,
}

impl<T: IntoElement> Choices<T> {
    pub(super) fn new() -> Self {
        Self {
            safe: Vec::new(),
            destructive: Vec::new(),
            undo: None,
        }
    }

    pub(super) fn push<A: MessageAction>(&mut self, action: A, draw: impl FnOnce(A) -> T) {
        if action.is_destructive() {
            self.destructive.push(draw(action));
            return;
        }
        if action.is_undo() {
            self.undo = Some(self.safe.len());
        }
        let hang = action.hang();
        self.safe.push((draw(action), hang));
    }

    fn is_empty(&self) -> bool {
        self.safe.is_empty() && self.destructive.is_empty()
    }

    pub(super) fn safe(&self) -> impl DoubleEndedIterator<Item = &T> {
        self.safe.iter().map(|(action, _)| action)
    }

    pub(super) fn map_safe(&mut self, at: usize, change: impl FnOnce(T) -> T) {
        let (action, hang) = self.safe.remove(at);
        self.safe.insert(at, (change(action), hang));
    }

    /// The Undo, for a place away from the others.
    fn take_undo(&mut self) -> Option<(T, Pixels)> {
        let at = self.undo.take()?;
        Some(self.safe.remove(at))
    }

    /// The gap is between the groups: a losing choice that wraps starts at the text edge.
    pub(super) fn row(self) -> Div {
        let any = !self.safe.is_empty();
        let mut safe = self.safe.into_iter().peekable();
        let mut row = wrapping_row().gap(S);
        while let Some((choice, _)) = safe.next() {
            // Leave room for the next button’s padding here. On one line the gap stays S.
            // When it wraps, the padding hangs in the gutter instead.
            let next = safe.peek().map_or(px(0.), |(_, hang)| *hang);
            row = if next > px(0.) {
                row.child(div().flex().min_w_0().mr(next).child(choice))
            } else {
                row.child(choice)
            };
        }
        if self.destructive.is_empty() {
            return row;
        }
        wrapping_row()
            .gap_x(L)
            .gap_y(S)
            .children(any.then_some(row))
            .children(self.destructive)
    }
}

#[derive(IntoElement)]
pub struct Message {
    tone: Tone,
    words: SharedString,
    small: bool,
    actions_under: bool,
    details: Vec<AnyElement>,
    choices: Choices<AnyElement>,
    after: Vec<AnyElement>,
    dismiss: Option<AnyElement>,
    whole: Option<(ElementId, SharedString)>,
    stacked: bool,
    /// The words have their middle in a row as high as the controls.
    centred: bool,
}

impl Message {
    pub fn new(tone: Tone, words: impl Into<SharedString>) -> Self {
        Self {
            tone,
            words: words.into(),
            small: false,
            actions_under: false,
            details: Vec::new(),
            choices: Choices::new(),
            after: Vec::new(),
            dismiss: None,
            whole: None,
            stacked: false,
            centred: false,
        }
    }

    properties! {
        /// A row's own fault.
        small,
        /// The actions wrap under the words, even when they fit beside them.
        actions_under,
    }

    /// The words are a shorter form of `whole`: their name and their hover.
    pub fn whole(mut self, id: impl Into<ElementId>, whole: impl Into<SharedString>) -> Self {
        self.whole = Some((id.into(), whole.into()));
        self
    }

    /// A line under the words, before the actions.
    pub fn detail(mut self, detail: impl IntoElement) -> Self {
        self.details.push(detail.into_any_element());
        self
    }

    pub fn action(mut self, action: impl MessageAction) -> Self {
        self.choices
            .push(action.at_text_edge(), IntoElement::into_any_element);
        let losing = self.choices.destructive.len();
        assert!(losing <= 1, "a message has one losing choice");
        self
    }

    /// Take the file or write the draft. A choice with no Undo asks first, with Cancel at the
    /// top. The owner still checks the bytes that the DM reviewed.
    pub fn draft_choices(
        self,
        keep: (impl Into<ElementId>, impl Into<SharedString>),
        discard: (impl Into<ElementId>, impl Into<SharedString>),
        risk: DraftRisk,
        choose: impl Fn(&DraftChoice, &mut Window, &mut App) + 'static,
    ) -> Self {
        let label = discard.1.into();
        let mut help = undo_choice(&label);
        if !matches!(risk, DraftRisk::Undo) {
            help.push_str(" Replacing the file cannot be undone.");
        }
        let keep_choose = Rc::new(choose);
        let discard_choose = keep_choose.clone();
        let button = |id: ElementId, label: SharedString| {
            Button::secondary(id, label).density(Density::Read)
        };
        let write = button(keep.0.into(), keep.1.into());
        let replace = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            keep_choose(&DraftChoice::Keep, window, cx);
        };
        let message = self.detail(super::secondary_text(help)).action(
            button(discard.0.into(), label).on_click(move |_, window, cx| {
                discard_choose(&DraftChoice::Discard, window, cx);
            }),
        );
        match risk {
            DraftRisk::Undo => message.action(write.on_click(replace)),
            DraftRisk::Write => message.confirm_replace(write, None, replace),
            DraftRisk::WriteTo(file) => message.confirm_replace(write, Some(file), replace),
        }
    }

    /// A file replacement with no Undo. The owner checks the version behind this choice.
    pub fn confirm_replace(
        self,
        write: Button,
        file: Option<SharedString>,
        replace: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        let item = MenuItem::new("Replace file")
            .destructive()
            .on_click(replace);
        let item = match file {
            Some(file) => item.detail(file),
            None => item,
        };
        self.confirm_action(write, item)
    }

    /// A choice with no Undo. Enter cancels until the DM selects the action.
    pub fn confirm_action(self, button: Button, item: MenuItem) -> Self {
        let id = button.element_id().clone();
        let confirm = ElementId::NamedChild(Arc::new(id), "confirm".into());
        self.action(
            MenuButton::new(confirm, button)
                .heading("You cannot undo this.")
                .item(MenuItem::new("Cancel").on_click(|_, _, _| {}))
                .item(item),
        )
    }

    /// Copies exactly the version in the comparison.
    pub fn copy_draft(self, id: impl Into<ElementId>, draft: impl Into<SharedString>) -> Self {
        self.copy_named_draft(id, draft, "Copy my draft")
    }

    /// Distinguish drafts by their accessible names while keeping the short button label.
    pub fn copy_named_draft(
        self,
        id: impl Into<ElementId>,
        draft: impl Into<SharedString>,
        name: impl Into<SharedString>,
    ) -> Self {
        self.action(CopyDraft {
            id: id.into(),
            draft: draft.into(),
            label: "Copy my draft".into(),
            name: name.into(),
        })
    }

    pub(crate) fn copy_named(
        self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        text: impl Into<SharedString>,
    ) -> Self {
        let label = label.into();
        self.action(CopyDraft {
            id: id.into(),
            draft: text.into(),
            name: label.clone(),
            label,
        })
    }

    /// A line under the actions, at the words' edge.
    pub fn after(mut self, line: impl IntoElement) -> Self {
        self.after.push(line.into_any_element());
        self
    }

    /// The `×` at the right end of the first line.
    pub fn dismiss(mut self, control: impl IntoElement) -> Self {
        self.dismiss = Some(control.into_any_element());
        self
    }

    /// The newest result can be put away even when it has no store of its own.
    pub(super) fn current(mut self, earlier: Option<Button>) -> Self {
        if let Some(earlier) = earlier {
            self = self.action(earlier);
        }
        if self.dismiss.is_none() {
            let close =
                super::IconButton::new("hide-result", crate::gui::icons::CLOSE, "Hide result");
            self = self.dismiss(close.on_click(|_, window, cx| super::results::hide(window, cx)));
        }
        self.centred = true;
        self.small()
    }

    /// Earlier actions are already folded away. Only the newest needs a close button. In their
    /// stack each Undo stands at the right edge, so the hand finds the next one below the last. The
    /// other actions have a line below the words.
    pub(super) fn earlier(mut self) -> Self {
        self.dismiss = None;
        self.stacked = true;
        self
    }
}

impl RenderOnce for Message {
    fn render(mut self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (icon, color) = self.tone.parts_in(colors().result);
        let ty = if self.small { Type::Small } else { Type::Body };
        let words = div().ty(ty).text_color(colors().text).min_w_0();
        #[cfg(test)]
        let words = super::shown_text(words, &self.words);
        let words = words.child(self.words.clone());
        let text = match self.whole {
            Some((id, whole)) => {
                let words = words
                    .id(id)
                    .role(gpui::Role::Label)
                    .aria_label(whole.clone());
                let hover = super::WithTooltip::with_tooltip(words, whole.clone());
                super::target(div().min_w_0().child(hover), whole).into_any_element()
            }
            None => super::target(words, self.words).into_any_element(),
        };
        // The controls are taller than the line of words, so they reach above it.
        let overhang = (Density::Read.control() - ty.line_px()) / 2.0;
        let undo = self.stacked.then(|| self.choices.take_undo()).flatten();
        let first = undo.as_ref().or_else(|| self.choices.safe.first());
        let gap = L + first.map_or(px(0.), |(_, hang)| *hang);
        let under = self.actions_under || undo.is_some();
        let text = match undo {
            Some((undo, _)) => flex_row()
                .items_start()
                .gap_x(gap)
                .child(div().flex_1().min_w_0().child(text))
                .child(div().flex_none().mt(-overhang).child(undo))
                .into_any_element(),
            None => text,
        };
        let band = (!self.choices.is_empty()).then(|| self.choices.row());
        // With no actions, the Dismiss stays beside the words.
        let has_band = band.is_some();
        let full_width = self.dismiss.is_some() && has_band;
        let body = v_flex()
            .min_w_0()
            .when(self.dismiss.is_none() || full_width, |body| body.flex_1());
        let body = if self.details.is_empty() && !under {
            // The actions start `L` after the last letter when they fit on the words' line. A
            // column gap lies only between parts on one line, so a wrapped band starts at the
            // edge.
            body.child(
                flex_row()
                    .flex_wrap()
                    .items_start()
                    .gap_x(gap)
                    .gap_y(XS + overhang)
                    .child(text)
                    .children(band.map(|band| band.min_w_0().mt(-overhang))),
            )
        } else {
            body.gap(XS)
                .child(text)
                .children(self.details)
                .children(band)
        };
        let body = body
            .when(!self.after.is_empty(), |body| body.gap(XS))
            .children(self.after)
            .when(full_width, |body| body.max_w(LIST_MEASURE));
        let icon = div()
            .icon_font(ty)
            .text_color(color)
            .flex_none()
            .child(SharedString::new_static(icon));
        // The row is as high as its controls, and the words have their middle.
        let message = flex_row().items_start().min_w_0();
        let message = message.when(self.centred, |message| {
            let message = message.pt(overhang);
            message.when(!has_band, |message| message.pb(overhang))
        });
        // The icon says that it is done. A bar as well is for what needs the DM.
        let bar = match self.tone {
            Tone::Success => gpui::transparent_black(),
            _ => color,
        };
        match full_width {
            true => message.w_full(),
            false => message.max_w(LIST_MEASURE),
        }
        .border_l(MARK_WIDTH)
        .border_color(bar)
        .pl(S - MARK_WIDTH + px(1.0))
        .gap(XS)
        .child(icon)
        .child(body)
        .children(self.dismiss.map(|dismiss| {
            flex_row()
                .flex_none()
                .when(full_width, |close| close.ml_auto())
                .items_center()
                .h(ty.line_px())
                .child(dismiss)
        }))
    }
}

pub fn undo_choice(label: &str) -> String {
    format!("You can undo “{label}”.")
}

pub enum DraftRisk {
    /// A discard can be undone, and so can a reload where there is a file.
    Undo,
    /// Only a reload can be undone.
    Write,
    /// A file moved. Repeat its new location at confirmation.
    WriteTo(SharedString),
}

#[derive(IntoElement)]
struct CopyDraft {
    id: ElementId,
    draft: SharedString,
    label: SharedString,
    name: SharedString,
}

impl RenderOnce for CopyDraft {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let receipt = ElementId::NamedChild(Arc::new(self.id.clone()), "receipt".into());
        let state = window.use_keyed_state(receipt, cx, |_, _| None::<Copied<SharedString>>);
        let copied = state.read(cx).as_ref().and_then(Copied::owner) == Some(&self.draft);
        Button::secondary(self.id, self.label)
            .name(self.name)
            .copied(copied)
            .density(Density::Read)
            .on_click(move |_, window, cx| {
                let receipt = Copied::write(self.draft.clone(), self.draft.to_string(), window, cx);
                state.update(cx, |state, _| *state = Some(receipt));
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::theme::ICON_SLOT;

    /// A caller can add the Undo in any order. It leaves the others in theirs.
    #[test]
    fn the_undo_leaves_the_row_from_each_place() {
        let labels = ["Open", "Show", "Add"];
        for at in 0..labels.len() {
            let mut choices = Choices::new();
            for (place, label) in labels.into_iter().enumerate() {
                let button = Button::quiet(label, label);
                let button = match place == at {
                    true => super::super::undo_button(button, |_, _| ()),
                    false => button,
                };
                choices.push(button.at_text_edge(), |_| label);
            }
            assert_eq!(choices.take_undo(), Some((labels[at], S + ICON_SLOT)));
            let left = labels.into_iter().filter(|label| *label != labels[at]);
            assert_eq!(
                choices.safe,
                left.map(|label| (label, S)).collect::<Vec<_>>()
            );
            assert_eq!(choices.take_undo(), None);
        }
    }
}
