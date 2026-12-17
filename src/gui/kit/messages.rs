//! A pane footer's messages as the pages build them (`design::outcome::Messages`), drawn as
//! `kit::Message`s. A page builds its `Messages` with a `Footer`'s frame, takes
//! the lines with `into_plain()`, and gives them here with one press handler. A press carries
//! the line's id and, for a kept result, its store's ticket (`Press`), so it reaches only the
//! entry the line showed.
//!
//! ```ignore
//! let footer = kit::messages::Footer::new("session-footer", window, cx);
//! let messages = page.list_messages(&footer.frame, …);
//! let scope = kit::UndoScope::new("session-list");
//! let lines = kit::messages::lines(footer, &scope, messages.into_plain(),
//!     kit::messages::handler(cx, |root, press, _, cx| {
//!         list_press(root, press);
//!         cx.notify();
//!     }));
//! kit::Pane::form("session-list", &scope).messages(lines)
//! ```
//!
//! Each line's Undo is a `kit::Undo` in the given scope (`kit::undo_key`): Ctrl+Z presses it
//! where the keyboard is in that scope's surface.
use super::undo_key::{Undo, UndoScope};
use super::{Button, IconButton, Link, Message};
use crate::design::outcome::plain::{ChoiceForm, PlainChoice, PlainLine};
use crate::design::outcome::{Lock, PaneFrame, Press};
use crate::gui::icons;
use crate::gui::kit::wrapping_row;
use crate::gui::theme::{Density, Type, colors};
use gpui::{
    AnyElement, App, Context, ElementId, IntoElement, ParentElement, SharedString, Styled, Window,
};
use std::rc::Rc;

/// Dispatch a press to the view while its window is open.
pub fn handler<V: 'static, A>(
    cx: &Context<V>,
    handle: impl Fn(&mut V, Press<A>, &mut Window, &mut Context<V>) + 'static,
) -> impl Fn(Press<A>, &mut Window, &mut App) + 'static {
    let view = cx.weak_entity();
    move |press, window, cx| {
        let _ = view.update(cx, |view, cx| handle(view, press, window, cx));
    }
}

pub type OnPress<A> = Rc<dyn Fn(Press<A>, &mut Window, &mut App)>;

/// A footer shows at most this many kept results at once (issue #1118): the newest, each with
/// its Undo. The older ones fold under one quiet section, `N older results`, closed until the DM
/// opens it, so a clean-up of twenty notes never pushes the page up by twenty lines and every
/// Undo is still a Tab away.
pub const KEPT_SHOWN: usize = 1;

/// Lines with their places in a footer's lines.
type Placed<A> = Vec<(usize, PlainLine<A>)>;

/// The newest ticket and every ordinary message show outside the fold.
/// The DM screen uses this same rule to match each element to its owner.
pub(crate) fn shown<A>(lines: &[PlainLine<A>]) -> impl Fn(&PlainLine<A>) -> bool + use<A> {
    let newest = lines.iter().filter_map(PlainLine::ticket_order).max();
    move |line| line.ticket_order().is_none() || line.ticket_order() == newest
}

fn fold<A>(lines: Vec<PlainLine<A>>) -> (Placed<A>, Placed<A>) {
    let show = shown(&lines);
    lines
        .into_iter()
        .enumerate()
        .partition(|(_, line)| show(line))
}

/// A footer that knows whether to build older results before the page
/// makes its lines. Plain ids still work for small, already-built footers.
pub struct Footer {
    id: ElementId,
    pub frame: PaneFrame,
    open: Option<Rc<std::cell::Cell<bool>>>,
}

impl<I: Into<ElementId>> From<I> for Footer {
    fn from(id: I) -> Self {
        Self {
            id: id.into(),
            frame: PaneFrame::new(),
            open: None,
        }
    }
}

impl Footer {
    pub fn new(id: impl Into<ElementId>, window: &mut Window, cx: &mut App) -> Self {
        let id = id.into();
        let key = ElementId::NamedChild(std::sync::Arc::new(id.clone()), "older-open".into());
        let open = window
            .use_keyed_state(key, cx, |_, _| Rc::new(std::cell::Cell::new(false)))
            .read(cx)
            .clone();
        Self {
            id,
            frame: PaneFrame::footer(open.get()),
            open: Some(open),
        }
    }
}

/// The quiet section that holds the `count` folded results (`fold`), when there are any. `make`
/// makes their messages only while it is open: a closed section costs a frame none of them.
fn folded(
    footer: Footer,
    count: usize,
    make: impl FnOnce(&mut Window, &mut App) -> Vec<AnyElement> + 'static,
) -> Option<AnyElement> {
    let count = count + footer.frame.folded();
    if count == 0
        && let Some(open) = &footer.open
    {
        open.set(false);
    }
    (count > 0).then(|| {
        let title = if count == 1 {
            "1 older result".to_owned()
        } else {
            format!("{count} older results")
        };
        let mut section = super::QuietSection::new(
            ElementId::NamedChild(std::sync::Arc::new(footer.id), "older".into()),
            title,
        );
        if let Some(open) = footer.open {
            section = section
                .open(open.get())
                .on_toggle(move |next, _, _| open.set(*next));
        }
        section.children_when_open(make).into_any_element()
    })
}

/// Every line, in the order given, each with its own id under `id`, its Undo in `scope`; the
/// kept results past the newest `KEPT_SHOWN` fold under one quiet section at the end.
pub fn lines<A: Clone + 'static>(
    id: impl Into<Footer>,
    scope: &UndoScope,
    lines: Vec<PlainLine<A>>,
    on_press: impl Fn(Press<A>, &mut Window, &mut App) + 'static,
) -> Vec<AnyElement> {
    footer_lines(
        id.into(),
        scope,
        lines,
        Rc::new(on_press),
        FooterLayout::Normal,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FooterLayout {
    Older,
    Normal,
    ReserveKey,
    Compact,
}

/// Keep results for other objects reachable without displacing the selected object's result.
pub fn older_lines<A: Clone + 'static>(
    id: impl Into<Footer>,
    scope: &UndoScope,
    lines: Vec<PlainLine<A>>,
    on_press: impl Fn(Press<A>, &mut Window, &mut App) + 'static,
) -> Vec<AnyElement> {
    footer_lines(
        id.into(),
        scope,
        lines,
        Rc::new(on_press),
        FooterLayout::Older,
    )
}

fn choice_button(id: impl Into<ElementId>, choice: &PlainChoice) -> Button {
    let words = choice.words.clone();
    match choice.form {
        ChoiceForm::Primary => Button::primary(id, words),
        ChoiceForm::Lose => Button::destructive(id, words),
        ChoiceForm::Copy { copied } => Button::secondary(id, words).copied(copied),
        _ => Button::secondary(id, words),
    }
    .density(Density::Read)
}

/// A panel can put the newest result's one secondary action in a menu if it
/// would wrap. Reserve Ctrl+Z even while a text field owns the shortcut.
pub fn panel_lines<A: Clone + 'static>(
    id: impl Into<Footer>,
    scope: &UndoScope,
    lines: Vec<PlainLine<A>>,
    window: &Window,
    width: gpui::Pixels,
    on_press: impl Fn(Press<A>, &mut Window, &mut App) + 'static,
) -> Vec<AnyElement> {
    let footer = id.into();
    let id = &footer.id;
    let wraps = lines.iter().any(|line| {
        let Some(undo) = &line.undo else { return false };
        if !line
            .choices
            .iter()
            .any(|choice| choice.form == ChoiceForm::Choice)
        {
            return false;
        }
        let button = undo_button(undo_id(id), &undo.label, &undo.visible, UndoLabel::Whole)
            .key(super::undo_key::KEY);
        let mut required = Message::lead(window) + button.width(window) - button.hang();
        for choice in &line.choices {
            required += crate::gui::theme::S
                + match choice.form {
                    ChoiceForm::Link => super::measure::width(window, Type::Body, &choice.words),
                    ChoiceForm::Dismiss => Density::Read.control(),
                    _ => choice_button("choice", choice).width(window),
                };
        }
        required > width
    });
    footer_lines(
        footer,
        scope,
        lines,
        Rc::new(on_press),
        if wraps {
            FooterLayout::Compact
        } else {
            FooterLayout::ReserveKey
        },
    )
}

fn footer_lines<A: Clone + 'static>(
    footer: Footer,
    scope: &UndoScope,
    lines: Vec<PlainLine<A>>,
    on_press: OnPress<A>,
    layout: FooterLayout,
) -> Vec<AnyElement> {
    let id = &footer.id;
    let (shown, mut older) = if layout == FooterLayout::Older {
        (Vec::new(), lines.into_iter().enumerate().collect())
    } else {
        fold(lines)
    };
    let make = {
        let (id, scope, on_press) = (id.clone(), scope.clone(), on_press.clone());
        move |(at, line): (usize, PlainLine<A>)| {
            message_in(
                line_id(&id, at, &line),
                &scope,
                line,
                on_press.clone(),
                false,
                UndoLabel::Whole,
                layout,
            )
            .into_any_element()
        }
    };
    let older = folded(footer, older.len(), {
        let make = make.clone();
        move |_, _| {
            older.sort_by_key(|(_, line)| std::cmp::Reverse(line.ticket_order()));
            older.into_iter().map(make).collect()
        }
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
    id: impl Into<Footer>,
    scope: &UndoScope,
    lines: Vec<PlainLine<A>>,
    room: Room<'_>,
    window: &Window,
    cx: &App,
    on_press: impl Fn(Press<A>, &mut Window, &mut App) + 'static,
) -> Vec<AnyElement> {
    let footer = id.into();
    let id = footer.id.clone();
    let on_press: OnPress<A> = Rc::new(on_press);
    let Room { width, widths } = room;
    let (shown, mut older) = fold(lines);
    let mut make = |(at, line): (usize, PlainLine<A>)| {
        let id = line_id(&id, at, &line);
        let keyed = super::undo_key::shows_key(&undo_id(&id), window, cx);
        let label = label_of(&line, window, widths, width, keyed);
        message_in(
            id,
            scope,
            line,
            on_press.clone(),
            false,
            label,
            FooterLayout::Normal,
        )
        .into_any_element()
    };
    let mut made: Vec<AnyElement> = shown.into_iter().map(&mut make).collect();
    // The folded results' Undos are fitted when the DM opens them, with widths of their own.
    let older = folded(footer, older.len(), {
        let (id, scope) = (id.clone(), scope.clone());
        move |window, cx| {
            let mut widths = UndoWidths::default();
            older.sort_by_key(|(_, line)| std::cmp::Reverse(line.ticket_order()));
            older
                .into_iter()
                .map(|(at, line)| {
                    let id = line_id(&id, at, &line);
                    let keyed = super::undo_key::shows_key(&undo_id(&id), window, cx);
                    let label = label_of(&line, window, &mut widths, width, keyed);
                    message_in(
                        id,
                        &scope,
                        line,
                        on_press.clone(),
                        false,
                        label,
                        FooterLayout::Normal,
                    )
                    .into_any_element()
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
fn undo_button(id: ElementId, words: &str, visible: &str, label: UndoLabel) -> Button {
    super::undo_key::look(match label {
        UndoLabel::Whole => Button::quiet(id, visible.to_owned())
            .name(words.to_owned())
            .hint(words.to_owned()),
        UndoLabel::Short => Button::quiet(id, UNDO_SHORT)
            .name(words.to_owned())
            .hint(words.to_owned()),
    })
    .density(Density::Read)
    .at_text_edge()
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
        undo_label(window, widths, width, &undo.visible, keyed)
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
        let button = undo_button(ElementId::Name("undo".into()), "", "", UndoLabel::Whole);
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
/// its owner when given, otherwise its place.
fn line_id<A>(id: &ElementId, at: usize, line: &PlainLine<A>) -> ElementId {
    let name = match line.ticket_order() {
        Some(order) => format!("kept-{order:?}"),
        None => line
            .focus_key
            .as_ref()
            .map_or_else(|| format!("line-{at}"), |key| format!("owner-{key}")),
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
    message_in(
        id,
        scope,
        line,
        on_press,
        small,
        UndoLabel::Whole,
        FooterLayout::Normal,
    )
}

/// `message`, with its Undo's label as `undo_label` gave it.
fn message_in<A: Clone + 'static>(
    id: ElementId,
    scope: &UndoScope,
    line: PlainLine<A>,
    on_press: OnPress<A>,
    small: bool,
    undo_label: UndoLabel,
    layout: FooterLayout,
) -> Message {
    #[cfg(test)]
    MADE.with(|made| made.set(made.get() + 1));
    let child = |name: &str| {
        ElementId::NamedChild(
            std::sync::Arc::new(id.clone()),
            SharedString::from(name.to_owned()),
        )
    };
    let line = Rc::new(line);
    let mut message = Message::new(line.tone, line.words.clone());
    if small {
        message = message.small();
    }
    if let Some(file) = &line.file {
        let mut row = wrapping_row()
            .gap(crate::gui::theme::S)
            .child(super::text::secondary_text(file.shown.clone()));
        if let Some(path) = &file.path {
            if file.edit {
                row = row.child(
                    super::OpenFile::Edit(path.clone()).footer_link(child("edit"), &file.shown),
                );
            }
            if file.show {
                row = row.child(
                    super::OpenFile::Show(path.clone()).footer_link(child("show"), &file.shown),
                );
            }
        }
        message = message.detail(row);
    }
    for help in &line.help {
        message = message.detail(super::field::help(help.clone()));
    }
    // The reason's words measure its real height, even when they wrap.
    // While open it takes the same room without painting or speaking the words.
    let locks = line
        .undo
        .iter()
        .map(|undo| &undo.lock)
        .chain(line.choices.iter().map(|choice| &choice.lock));
    let mut drawn = Vec::new();
    for lock in locks {
        if drawn.contains(&lock) {
            continue;
        }
        let reason = match lock {
            Lock::None => continue,
            Lock::Reserved(text) => super::text::secondary_text(text.to_string()).invisible(),
            Lock::Blocked(text) => super::text::secondary_text(text.to_string()),
        };
        drawn.push(lock);
        message = message.after(reason);
    }
    if let Some(undo) = &line.undo {
        // One press for the button and for Ctrl+Z (`kit::undo_key`), so the key does exactly
        // what the button does.
        let press: super::undo_key::Press = {
            let (line, on_press) = (line.clone(), on_press.clone());
            Rc::new(move |window, cx| {
                if let Some(press) = line.press_undo() {
                    on_press(press, window, cx);
                }
            })
        };
        // It may start a line (under the words, or wrapped there): its words start at the text
        // edge, and beside the words the band's gap takes its hang back (`Message::action`).
        let button = undo_button(undo_id(&id), &undo.label, &undo.visible, undo_label);
        message = message.action(
            Undo::with_press(scope, line.ticket_order(), button, press)
                .reserve_key(matches!(
                    layout,
                    FooterLayout::Compact | FooterLayout::ReserveKey
                ))
                .blocked(undo.lock.reason().map(str::to_owned)),
        );
    }
    // A message whose choices have help puts each choice on a line of its own, its help under it
    // (ruling M8: the help reads as its own choice's, never the next one's).
    let helped = line.choices.iter().any(|choice| choice.help.is_some());
    if helped {
        message = message.helped();
    }
    for (at, choice) in line.choices.iter().enumerate() {
        let press = {
            let (line, on_press) = (line.clone(), on_press.clone());
            move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                if let Some(press) = line.press_choice(at) {
                    on_press(press, window, cx);
                }
            }
        };
        let id = child(&format!("choice-{at}"));
        match choice.form {
            ChoiceForm::Choice if layout == FooterLayout::Compact && !helped => {
                let menu = super::MenuButton::icon(
                    id,
                    IconButton::overflow(child(&format!("more-{at}")), "More result actions")
                        .hint(choice.words.clone()),
                )
                .item(
                    super::MenuItem::new(choice.words.clone())
                        .blocked(choice.lock.reason().map(str::to_owned))
                        .on_click(press),
                );
                message = message.action(menu);
            }
            ChoiceForm::Link => {
                let mut link = Link::new(id, choice.words.clone()).on_click(press);
                if let Some(hover) = choice.help.as_ref().or(choice.hover.as_ref()) {
                    link = link.hint(hover.clone());
                }
                message = message.choice(link, choice.help.clone());
            }
            ChoiceForm::Dismiss => {
                message = message.dismiss(
                    IconButton::new(id, icons::CLOSE, choice.words.clone()).on_click(press),
                );
            }
            _ => {
                let button = choice_button(id, choice)
                    .blocked(choice.lock.reason().map(str::to_owned))
                    .on_click(press);
                let button = match choice.help.as_ref().or(choice.hover.as_ref()) {
                    Some(hover) if choice.lock.reason().is_none() => button.hint(hover.clone()),
                    _ => button,
                };
                message = message.choice(button, choice.help.clone());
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
        let mut warning = notice;
        warning.focus_key = Some("sheet A".into());
        assert_eq!(
            line_id(&footer, 0, &warning),
            line_id(&footer, 1, &warning),
            "focus follows the warning"
        );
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
                vec![(0, "A notice.".to_owned()), (2, "Removed 7.".to_owned()),],
                vec![
                    (1, "Removed 2.".to_owned()),
                    (3, "Removed 4.".to_owned()),
                    (4, "Removed 6.".to_owned()),
                    (5, "Removed 1.".to_owned()),
                    (6, "Removed 5.".to_owned()),
                ],
            ),
            "only the newest result and the notice show. All five older results remain available"
        );
    }
}
