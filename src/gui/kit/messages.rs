//! A pane footer's messages as the pages build them (`design::outcome::Messages`), drawn as
//! `kit::Message`s. A page builds its `Messages` with `PaneFrame::new()`, takes
//! the lines with `into_plain()`, and gives them here with one press handler. A press carries
//! the line's id and, for a kept result, its store's ticket (`Press`), so it reaches only the
//! entry the line showed.
//!
//! ```ignore
//! let frame = PaneFrame::new();
//! let messages = page.list_messages(&frame, …);
//! let scope = kit::UndoScope::new("timeline-list");
//! let lines = kit::messages::lines("timeline-footer", &scope, messages.into_plain(),
//!     cx.listener(|root, pressed: &kit::messages::Pressed<ListAct>, _, cx| {
//!         if let Some(press) = pressed.take() { …; cx.notify() }
//!     }));
//! kit::Pane::new("timeline-list").scope(&scope).footer_all(lines)
//! ```
//!
//! Each line's Undo is a `kit::Undo` in the given scope (`kit::undo_key`): Ctrl+Z presses it
//! where the keyboard is in that scope's surface.
use super::undo_key::{Undo, UndoScope};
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

/// A footer shows at most this many kept results at once (issue #1118): the newest, each with
/// its Undo. The older ones fold under one quiet section, `N older results`, closed until the DM
/// opens it, so a clean-up of twenty notes never pushes the page up by twenty lines and every
/// Undo is still a Tab away.
pub const KEPT_SHOWN: usize = 3;

/// Lines with their places in a footer's lines.
type Placed<A> = Vec<(usize, PlainLine<A>)>;

/// The lines a footer shows at once, and the kept results it folds (`KEPT_SHOWN`): those
/// older than the newest `KEPT_SHOWN` by their tickets. Each keeps its place in `lines`, for
/// its id (`line_id`). A line that is not a kept result always shows. One pass, with no sort:
/// it keeps only the newest `KEPT_SHOWN` tickets it has met.
fn fold<A>(lines: Vec<PlainLine<A>>) -> (Placed<A>, Placed<A>) {
    let mut newest = Vec::with_capacity(KEPT_SHOWN + 1);
    for order in lines.iter().filter_map(PlainLine::ticket_order) {
        let at = newest.partition_point(|kept| *kept > order);
        if at < KEPT_SHOWN {
            newest.insert(at, order);
            newest.truncate(KEPT_SHOWN);
        }
    }
    let oldest_shown = newest.get(KEPT_SHOWN - 1).copied();
    lines
        .into_iter()
        .enumerate()
        .partition(|(_, line)| match (line.ticket_order(), oldest_shown) {
            (Some(order), Some(oldest)) => order >= oldest,
            _ => true,
        })
}

/// The quiet section that holds the `count` folded results (`fold`), when there are any. `make`
/// makes their messages only while it is open: a closed section costs a frame none of them.
fn folded(
    id: &ElementId,
    count: usize,
    make: impl FnOnce(&mut Window, &mut App) -> Vec<AnyElement> + 'static,
) -> Option<AnyElement> {
    (count > 0).then(|| {
        let title = if count == 1 {
            "1 older result".to_owned()
        } else {
            format!("{count} older results")
        };
        super::QuietSection::new(
            ElementId::NamedChild(std::sync::Arc::new(id.clone()), "older".into()),
            title,
        )
        .children_when_open(make)
        .into_any_element()
    })
}

/// Every line, in the order given, each with its own id under `id`, its Undo in `scope`; the
/// kept results past the newest `KEPT_SHOWN` fold under one quiet section at the end.
pub fn lines<A: Clone + 'static>(
    id: impl Into<ElementId>,
    scope: &UndoScope,
    lines: Vec<PlainLine<A>>,
    on_press: impl Fn(&Pressed<A>, &mut Window, &mut App) + 'static,
) -> Vec<AnyElement> {
    let id: ElementId = id.into();
    let on_press: OnPress<A> = Rc::new(on_press);
    let (shown, older) = fold(lines);
    let make = {
        let (id, scope, on_press) = (id.clone(), scope.clone(), on_press.clone());
        move |(at, line): (usize, PlainLine<A>)| {
            message(
                line_id(&id, at, &line),
                &scope,
                line,
                on_press.clone(),
                false,
            )
            .into_any_element()
        }
    };
    let older = folded(&id, older.len(), {
        let make = make.clone();
        move |_, _| older.into_iter().map(make).collect()
    });
    shown.into_iter().map(make).chain(older).collect()
}

/// The room a footer gives its lines (`lines_in`): its width, and its kept Undo widths.
pub struct Room<'a> {
    pub width: gpui::Pixels,
    pub widths: &'a mut UndoWidths,
}

/// Every line, as `lines`, with each Undo fitted to the footer's `room`. `scope` may be a
/// surface far from the footer (a DM screen tile's, for its results in the page's footer).
pub fn lines_in<A: Clone + 'static>(
    id: impl Into<ElementId>,
    scope: &UndoScope,
    lines: Vec<PlainLine<A>>,
    room: Room<'_>,
    window: &Window,
    cx: &App,
    on_press: impl Fn(&Pressed<A>, &mut Window, &mut App) + 'static,
) -> Vec<AnyElement> {
    let id: ElementId = id.into();
    let on_press: OnPress<A> = Rc::new(on_press);
    let Room { width, widths } = room;
    let (shown, older) = fold(lines);
    let mut make = |(at, line): (usize, PlainLine<A>)| {
        let id = line_id(&id, at, &line);
        let keyed = super::undo_key::shows_key(&undo_id(&id), window, cx);
        let label = label_of(&line, window, widths, width, keyed);
        message_in(id, scope, line, on_press.clone(), false, label).into_any_element()
    };
    let mut made: Vec<AnyElement> = shown.into_iter().map(&mut make).collect();
    // The folded results' Undos are fitted when the DM opens them, with widths of their own.
    let older = folded(&id, older.len(), {
        let (id, scope) = (id.clone(), scope.clone());
        move |window, cx| {
            let mut widths = UndoWidths::default();
            older
                .into_iter()
                .map(|(at, line)| {
                    let id = line_id(&id, at, &line);
                    let keyed = super::undo_key::shows_key(&undo_id(&id), window, cx);
                    let label = label_of(&line, window, &mut widths, width, keyed);
                    message_in(id, &scope, line, on_press.clone(), false, label).into_any_element()
                })
                .collect()
        }
    });
    made.extend(older);
    made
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

/// The element id of the Undo of the line `line` (`line_id`).
fn undo_id(line: &ElementId) -> ElementId {
    ElementId::NamedChild(std::sync::Arc::new(line.clone()), "undo".into())
}

/// An Undo of `words` with `label`: a quiet button that may start a line.
fn undo_button(id: ElementId, words: &str, label: UndoLabel) -> Button {
    super::undo_key::look(match label {
        UndoLabel::Whole => Button::quiet(id, words.to_owned()),
        UndoLabel::Short => Button::quiet(id, UNDO_SHORT)
            .name(words.to_owned())
            .hint(words.to_owned()),
    })
    .density(Density::Read)
    .line_start()
}

/// Use the whole label if its button fits on a line at the message's text edge. `keyed`: it
/// shows Ctrl+Z after its words (`kit::undo_key`).
fn undo_label(
    window: &Window,
    widths: &mut UndoWidths,
    width: gpui::Pixels,
    words: &str,
    keyed: bool,
) -> UndoLabel {
    let (button, hang) = widths.whole(window, words);
    let key = if keyed {
        widths.key(window)
    } else {
        gpui::px(0.0)
    };
    if widths.lead(window) + button + key - hang <= width {
        UndoLabel::Whole
    } else {
        UndoLabel::Short
    }
}

/// `line`'s Undo label in a place `width` wide (`undo_label`).
fn label_of<A>(
    line: &PlainLine<A>,
    window: &Window,
    widths: &mut UndoWidths,
    width: gpui::Pixels,
    keyed: bool,
) -> UndoLabel {
    line.undo.as_ref().map_or(UndoLabel::Whole, |undo| {
        undo_label(window, widths, width, &undo.label, keyed)
    })
}

#[cfg(test)]
thread_local! {
    /// How many widths an `UndoWidths` measured.
    pub(crate) static MEASURED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many messages `message_in` made.
    pub(crate) static MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The widths of visible Undo buttons and the message's lead. An unchanged frame measures
/// nothing. The first frame without an Undo's words ends its cached width.
#[derive(Default)]
pub struct UndoWidths {
    /// The message's lead (`Message::lead`), whose icons' font is fixed: measured once.
    lead: Option<gpui::Pixels>,
    /// The room Ctrl+Z takes after an Undo's words (`Button::key_room`): measured once.
    key: Option<gpui::Pixels>,
    undos: Vec<UndoWidth>,
}

/// One Undo's whole button, by its words and its font.
struct UndoWidth {
    words: String,
    font: Type,
    width: gpui::Pixels,
    /// Read since the last `UndoWidths::frame`.
    shown: bool,
}

impl UndoWidths {
    /// A new frame of the place: the widths of the Undos the last frame did not show go.
    pub fn frame(&mut self) {
        self.undos.retain(|undo| undo.shown);
        for undo in &mut self.undos {
            undo.shown = false;
        }
    }

    /// The message's lead.
    fn lead(&mut self, window: &Window) -> gpui::Pixels {
        *self.lead.get_or_insert_with(|| {
            #[cfg(test)]
            MEASURED.with(|measured| measured.set(measured.get() + 1));
            Message::lead(window)
        })
    }

    /// The room the key takes after an Undo's words.
    fn key(&mut self, window: &Window) -> gpui::Pixels {
        *self.key.get_or_insert_with(|| {
            Button::key_room(Self::measure(window, Type::Small, super::undo_key::KEY))
        })
    }

    /// The whole button of the Undo of `words`, and how far it hangs left of its place.
    fn whole(&mut self, window: &Window, words: &str) -> (gpui::Pixels, gpui::Pixels) {
        let button = undo_button(ElementId::Name("undo".into()), "", UndoLabel::Whole);
        let (font, hang) = (button.font(), button.hang());
        if let Some(kept) = self
            .undos
            .iter_mut()
            .find(|kept| kept.font == font && kept.words == words)
        {
            kept.shown = true;
            return (kept.width, hang);
        }
        let width = button.width_of(Self::measure(window, font, words));
        self.undos.push(UndoWidth {
            words: words.to_owned(),
            font,
            width,
            shown: true,
        });
        (width, hang)
    }

    /// The width of `words` in `font`, measured now.
    fn measure(window: &Window, font: Type, words: &str) -> gpui::Pixels {
        #[cfg(test)]
        MEASURED.with(|measured| measured.set(measured.get() + 1));
        super::measure::width(window, font, words)
    }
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
    scope: &UndoScope,
    line: PlainLine<A>,
    on_press: OnPress<A>,
    small: bool,
) -> Message {
    message_in(id, scope, line, on_press, small, UndoLabel::Whole)
}

/// `message`, with its Undo's label as `undo_label` gave it.
fn message_in<A: Clone + 'static>(
    id: ElementId,
    scope: &UndoScope,
    line: PlainLine<A>,
    on_press: OnPress<A>,
    small: bool,
    undo_label: UndoLabel,
) -> Message {
    #[cfg(test)]
    MADE.with(|made| made.set(made.get() + 1));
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
    // at the text edge (`line_start`). After the words on their line, the message's gap takes
    // its hang back (`Message::action`).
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
        // One press for the button and for Ctrl+Z (`kit::undo_key`), so the key does exactly
        // what the button does.
        let press: super::undo_key::Press = {
            let (line, on_press) = (line.clone(), on_press.clone());
            Rc::new(move |window, cx| {
                if let Some(press) = line.press_undo() {
                    on_press(&Pressed(RefCell::new(Some(press))), window, cx);
                }
            })
        };
        // It may start a line (under the words, or wrapped there): its words start at the text
        // edge, and beside the words the band's gap takes its hang back (`Message::action`).
        let button = undo_button(undo_id(&id), &undo.label, undo_label);
        message = message.action(
            Undo::with_press(scope, line.ticket_order(), button, press)
                .blocked(undo.locked.clone()),
        );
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

    /// Issue #1118: a footer shows the newest `KEPT_SHOWN` kept results and every other line,
    /// each at its place; the older kept results fold, whatever order the footer gives them in.
    #[test]
    fn a_footer_folds_the_kept_results_past_the_newest_few() {
        let words = |lines: &[(usize, PlainLine<()>)]| -> Vec<(usize, String)> {
            lines
                .iter()
                .map(|(at, line)| (*at, line.words.clone()))
                .collect()
        };
        let few: Vec<_> = (1..=KEPT_SHOWN as u64)
            .map(|ticket| PlainLine::<()>::for_test(&format!("Removed {ticket}."), Some(ticket)))
            .collect();
        let (shown, older) = fold(few);
        assert_eq!(
            (shown.len(), older.len()),
            (KEPT_SHOWN, 0),
            "a few results all show"
        );
        let mut many = vec![PlainLine::<()>::for_test("A notice.", None)];
        for ticket in [2, 7, 4, 6, 1, 5] {
            many.push(PlainLine::for_test(
                &format!("Removed {ticket}."),
                Some(ticket),
            ));
        }
        let (shown, older) = fold(many);
        assert_eq!(
            (words(&shown), words(&older)),
            (
                vec![
                    (0, "A notice.".to_owned()),
                    (2, "Removed 7.".to_owned()),
                    (4, "Removed 6.".to_owned()),
                    (6, "Removed 5.".to_owned()),
                ],
                vec![
                    (1, "Removed 2.".to_owned()),
                    (3, "Removed 4.".to_owned()),
                    (5, "Removed 1.".to_owned()),
                ],
            ),
            "the three newest results and the notice show; the older three fold"
        );
    }
}
