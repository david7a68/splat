//! A pane footer's messages as the pages build them (`design::outcome::Messages`), drawn as
//! `kit::Message`s. A page builds its `Messages` with `PaneFrame::new()`, takes
//! the lines with `into_plain()`, and gives them here with one press handler. A press carries
//! the line's id and, for a kept result, its store's ticket (`Press`), so it reaches only the
//! entry the line showed.
//!
//! ```ignore
//! let frame = PaneFrame::new();
//! let messages = page.list_messages(&frame, …);
//! let lines = kit::messages::lines("timeline-footer", messages.into_plain(),
//!     cx.listener(|root, pressed: &kit::messages::Pressed<ListAct>, _, cx| {
//!         if let Some(press) = pressed.take() { …; cx.notify() }
//!     }));
//! kit::Pane::new("timeline-list").footer_all(lines)
//! ```
use super::{Button, IconButton, Link, Message, Tone};
use crate::design::outcome::Press;
use crate::design::outcome::plain::{ChoiceForm, PlainLine};
use crate::gui::icons;
use crate::gui::theme::{Density, Type, colors};
use gpui::{
    AnyElement, App, ElementId, IntoElement, ParentElement, SharedString, Styled, Window, div,
};
use std::cell::RefCell;
use std::rc::Rc;

/// The press a message's control made. `take` it once in the handler.
pub struct Pressed<A>(RefCell<Option<Press<A>>>);

impl<A> Pressed<A> {
    /// The press, the first time it is asked for.
    pub fn take(&self) -> Option<Press<A>> {
        self.0.borrow_mut().take()
    }
}

/// A handler of a message's press. Fits `cx.listener(|root, pressed: &Pressed<A>, window, cx| …)`.
pub type OnPress<A> = Rc<dyn Fn(&Pressed<A>, &mut Window, &mut App)>;

/// The kit's tone of a design tone.
pub fn tone(tone: crate::design::Tone) -> Tone {
    match tone {
        crate::design::Tone::Info => Tone::Info,
        crate::design::Tone::Success => Tone::Success,
        crate::design::Tone::Warning => Tone::Warning,
        crate::design::Tone::Error => Tone::Error,
    }
}

/// Every line, in the order given, each with its own id under `id`.
pub fn lines<A: Clone + 'static>(
    id: impl Into<ElementId>,
    lines: Vec<PlainLine<A>>,
    on_press: impl Fn(&Pressed<A>, &mut Window, &mut App) + 'static,
) -> Vec<AnyElement> {
    let id: ElementId = id.into();
    let on_press: OnPress<A> = Rc::new(on_press);
    lines
        .into_iter()
        .enumerate()
        .map(|(at, line)| {
            message(line_id(&id, at, &line), line, on_press.clone(), false).into_any_element()
        })
        .collect()
}

/// Every line, as `lines`, in a place `width` wide (a DM screen tile's footer): each Undo's label
/// by `undo_label`.
pub fn lines_in<A: Clone + 'static>(
    id: impl Into<ElementId>,
    lines: Vec<PlainLine<A>>,
    width: gpui::Pixels,
    window: &Window,
    on_press: impl Fn(&Pressed<A>, &mut Window, &mut App) + 'static,
) -> Vec<AnyElement> {
    let id: ElementId = id.into();
    let on_press: OnPress<A> = Rc::new(on_press);
    lines
        .into_iter()
        .enumerate()
        .map(|(at, line)| {
            let label = label_of(&line, window, width, false);
            message_in(
                line_id(&id, at, &line),
                line,
                on_press.clone(),
                false,
                label,
            )
            .into_any_element()
        })
        .collect()
}

/// The short label of an Undo in a narrow place (`undo_label`): its whole words are its hover
/// and its accessible name.
pub const UNDO_SHORT: &str = "Undo";

/// How an Undo shows its words (`undo_label`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UndoLabel {
    /// Its whole words.
    Whole,
    /// `UNDO_SHORT`, with its whole words in its hover and its accessible name.
    Short,
}

/// An Undo of `words` with `label`: a quiet button that may start a line.
fn undo_button(id: ElementId, words: &str, label: UndoLabel) -> Button {
    match label {
        UndoLabel::Whole => Button::quiet(id, words.to_owned()),
        UndoLabel::Short => Button::quiet(id, UNDO_SHORT)
            .name(words.to_owned())
            .hint(words.to_owned()),
    }
    .icon(icons::UNDO)
    .density(Density::Read)
    .line_start()
}

/// The one rule for an Undo's label in a place `width` wide (a DM screen tile's footer), for a
/// one-line message (`one_line`) and for a whole one (`lines_in`): its whole words when its button
/// fits there whole (on one line, beside the words' least width; in a whole message, on a line of
/// its own under the words, hung to the text edge), else `UndoLabel::Short`.
pub fn undo_label(window: &Window, width: gpui::Pixels, one_line: bool, words: &str) -> UndoLabel {
    let button = undo_button(ElementId::Name("undo".into()), words, UndoLabel::Whole);
    let needs = if one_line {
        Message::one_line_least(window, button.width(window))
    } else {
        Message::lead(window) + button.width(window) - button.hang()
    };
    if needs <= width {
        UndoLabel::Whole
    } else {
        UndoLabel::Short
    }
}

/// `line`'s Undo label in a place `width` wide (`undo_label`).
fn label_of<A>(
    line: &PlainLine<A>,
    window: &Window,
    width: gpui::Pixels,
    one_line: bool,
) -> UndoLabel {
    line.undo.as_ref().map_or(UndoLabel::Whole, |undo| {
        undo_label(window, width, one_line, &undo.label)
    })
}

/// The least width of a one-line message with an Undo (`one_line`): its words keep a least
/// width, and the Undo, with its short label, is whole. A place narrower than this shows no
/// one-line message (a DM screen tile then gives its lines to the page's footer).
pub fn one_line_least(window: &Window) -> gpui::Pixels {
    let undo = undo_button(ElementId::Name("undo".into()), "", UndoLabel::Short);
    Message::one_line_least(window, undo.width(window))
}

/// The first of `lines` as one line (`Message::one_line`), for a place `width` wide with room for
/// no more (a short DM screen tile's footer): its words cut with `…` and whole in their hover and
/// name, then its Undo, whole, with its label by `undo_label`, and its choices. The other lines
/// show when there is room.
pub fn one_line<A: Clone + 'static>(
    id: impl Into<ElementId>,
    lines: Vec<PlainLine<A>>,
    width: gpui::Pixels,
    window: &Window,
    on_press: impl Fn(&Pressed<A>, &mut Window, &mut App) + 'static,
) -> Option<AnyElement> {
    let id: ElementId = id.into();
    let line = lines.into_iter().next()?;
    let line_id = line_id(&id, 0, &line);
    let whole = line.words.clone();
    let words_id = ElementId::NamedChild(
        std::sync::Arc::new(line_id.clone()),
        SharedString::new_static("words"),
    );
    let label = label_of(&line, window, width, true);
    Some(
        message_in(line_id, line, Rc::new(on_press), false, label)
            .one_line()
            .whole(words_id, whole)
            .into_any_element(),
    )
}

/// A line's id under `id`: a kept result's by its ticket, so its controls (and the keyboard on
/// its Undo) stay with that result when the footer's order changes; a line with no ticket by
/// its place.
fn line_id<A>(id: &ElementId, at: usize, line: &PlainLine<A>) -> ElementId {
    let name = match line.ticket_order() {
        Some(order) => format!("kept-{order:?}"),
        None => format!("line-{at}"),
    };
    ElementId::NamedChild(std::sync::Arc::new(id.clone()), SharedString::from(name))
}

/// One line as a message: its words, its file line and help, its Undo first, then its choices
/// (a choice that loses something last, `L` after the others), each choice's help under it.
/// Every control's words are its accessible name, so the harness finds it by them.
/// `small`: a row's own message.
pub fn message<A: Clone + 'static>(
    id: ElementId,
    line: PlainLine<A>,
    on_press: OnPress<A>,
    small: bool,
) -> Message {
    message_in(id, line, on_press, small, UndoLabel::Whole)
}

/// `message`, with its Undo's label as `undo_label` gave it.
fn message_in<A: Clone + 'static>(
    id: ElementId,
    line: PlainLine<A>,
    on_press: OnPress<A>,
    small: bool,
    undo_label: UndoLabel,
) -> Message {
    let c = colors();
    let child = |name: &str| {
        ElementId::NamedChild(
            std::sync::Arc::new(id.clone()),
            SharedString::from(name.to_owned()),
        )
    };
    let line = Rc::new(line);
    let mut message = Message::new(tone(line.tone), line.words.clone());
    if small {
        message = message.small();
    }
    if let Some(file) = &line.file {
        let mut row = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(crate::gui::theme::S)
            .child(super::text::text(Type::Small, c.muted, file.shown.clone()));
        if let Some(path) = file.path.clone() {
            if file.edit {
                let url = crate::design::outcome::obsidian_url(&path);
                row = row.child(
                    Link::new(child("edit"), crate::design::outcome::EDIT_IN_OBSIDIAN)
                        .small()
                        .name(format!(
                            "{}: {}",
                            crate::design::outcome::EDIT_IN_OBSIDIAN,
                            file.shown
                        ))
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                );
            }
            if file.show
                && let Some(url) = crate::design::outcome::file_url(&path)
            {
                row = row.child(
                    Link::new(child("show"), crate::design::outcome::SHOW_FILE)
                        .small()
                        .name(format!(
                            "{}: {}",
                            crate::design::outcome::SHOW_FILE,
                            file.shown
                        ))
                        .hint(path.display().to_string())
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                );
            }
        }
        message = message.detail(row);
    }
    for help in &line.help {
        message = message.detail(super::field::help(help.clone()));
    }
    // The action band stands under the words when a file line or help comes first, or when the
    // choices have help (`actions_under`): there the Undo starts its line, and its words start
    // at the text edge (`line_start`). After the words on their line it keeps its frame.
    let under = line.file.is_some()
        || !line.help.is_empty()
        || line.choices.iter().any(|choice| choice.help.is_some());
    // An Undo that a file's outside change ended says why in `Small` muted words under the
    // actions, at the words' edge (its hover says it too). An Undo that waits for a draft says
    // nothing here: the save row has the draft's reason.
    if let Some(reason) = line
        .undo
        .as_ref()
        .and_then(|undo| undo.locked.as_deref())
        .filter(|reason| *reason == crate::content_workspace::UNDO_ENDED_REASON.as_str())
    {
        message = message.after(super::text::text(Type::Small, c.muted, reason.to_owned()));
    }
    if let Some(undo) = &line.undo {
        let (line, on_press) = (line.clone(), on_press.clone());
        // It may start a line (under the words, or wrapped there): its words start at the text
        // edge, and beside the words the band's gap takes its hang back.
        let button = undo_button(child("undo"), &undo.label, undo_label);
        if !under {
            message = message.hang(button.hang());
        }
        message = message.action(button.blocked(undo.locked.clone()).on_click(
            move |_, window, cx| {
                if let Some(press) = line.press_undo() {
                    on_press(&Pressed(RefCell::new(Some(press))), window, cx);
                }
            },
        ));
    }
    // A message whose choices have help puts each choice on a line of its own, its help under it
    // (ruling M8: the help reads as its own choice's, never the next one's).
    let helped = line.choices.iter().any(|choice| choice.help.is_some());
    if helped {
        message = message.actions_under();
    }
    let with_help = |control: AnyElement, help: &Option<String>| -> AnyElement {
        if !helped {
            return control;
        }
        div()
            .w_full()
            .flex()
            .flex_col()
            .items_start()
            .gap(crate::gui::theme::XS)
            .child(control)
            .children(help.clone().map(super::field::help))
            .into_any_element()
    };
    for (at, choice) in line.choices.iter().enumerate() {
        let press = {
            let (line, on_press) = (line.clone(), on_press.clone());
            move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                if let Some(press) = line.press_choice(at) {
                    on_press(&Pressed(RefCell::new(Some(press))), window, cx);
                }
            }
        };
        let id = child(&format!("choice-{at}"));
        match choice.form {
            ChoiceForm::Link => {
                let mut link = Link::new(id, choice.words.clone()).on_click(press);
                if let Some(hover) = &choice.hover {
                    link = link.hint(hover.clone());
                }
                message = message.action(with_help(link.into_any_element(), &choice.help));
            }
            ChoiceForm::Dismiss => {
                message = message.dismiss(
                    IconButton::new(id, icons::CLOSE, choice.words.clone()).on_click(press),
                );
            }
            form => {
                let button = match form {
                    ChoiceForm::Primary => Button::primary(id, choice.words.clone()),
                    ChoiceForm::Lose => Button::destructive(id, choice.words.clone()),
                    _ => Button::secondary(id, choice.words.clone()),
                }
                .density(Density::Read)
                .blocked(choice.locked.clone())
                .on_click(press);
                let button = match &choice.hover {
                    Some(hover) if choice.locked.is_none() => button.hint(hover.clone()),
                    _ => button,
                };
                let button = with_help(button.into_any_element(), &choice.help);
                message = if form == ChoiceForm::Lose {
                    message.destructive(button)
                } else {
                    message.action(button)
                };
            }
        }
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A kept result's controls keep their id when the footer puts a newer result before it, so
    /// the keyboard on its Undo never lands on another result's Undo.
    #[test]
    fn a_kept_line_keeps_its_id_when_the_footer_order_changes() {
        let footer = ElementId::Name("footer".into());
        let ash = PlainLine::<()>::for_test("Removed Ash.", Some(1));
        let rook = PlainLine::<()>::for_test("Added Rook.", Some(2));
        assert_eq!(line_id(&footer, 0, &ash), line_id(&footer, 1, &ash));
        assert_ne!(line_id(&footer, 0, &ash), line_id(&footer, 0, &rook));
        let notice = PlainLine::<()>::for_test("A notice.", None);
        assert_ne!(line_id(&footer, 0, &notice), line_id(&footer, 1, &notice));
    }
}
