//! A pane footer's messages as plain data, for the GPUI footer (`gui::kit::messages`). The
//! `Messages` a page builds gives its lines here, in the footer's one order (`footer_order`),
//! with each line's tone, words, Undo, choices and file line, and the press each control makes.
//! A kept line's press carries its store's ticket, so it reaches only the entry the line showed.
//!
//! ```ignore
//! let frame = PaneFrame::new();
//! let mut messages = Messages::new();
//! messages.outcome(Notice::new(sentence!("Sync is off.")));
//! for line in messages.into_plain() {
//!     // Draw line.words in line.tone; a press of its Undo gives `line.press_undo()`.
//! }
//! ```
use super::{
    FaultMessage, FooterRank, KeptLine, Lock, Lost, MessageChoice, Messages, Outcome, Press, Tone,
    Typed, footer_order, refusal_rank,
};
use crate::design::results::Ticket;

/// What a choice of a message is: its look and what it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChoiceForm {
    /// A safe choice: bordered (secondary).
    Choice,
    /// A secondary clipboard action with a short receipt in the same space.
    Copy { copied: bool },
    /// The message's one commit.
    Primary,
    /// It loses something: red, `L` after the others.
    Lose,
    /// A link (opens a file, a page).
    Link,
    /// Dismiss the message.
    Dismiss,
}

/// One choice of a plain line.
#[derive(Clone, Debug, PartialEq)]
pub struct PlainChoice {
    pub form: ChoiceForm,
    pub words: String,
    /// Words on hover (a link's path).
    pub hover: Option<String>,
    /// Why it cannot be pressed now.
    pub lock: Lock,
    /// What pressing it does, in a help line under it.
    pub help: Option<String>,
}

/// A plain line's Undo.
#[derive(Clone, Debug, PartialEq)]
pub struct PlainUndo {
    /// `Undo remove Ash`: the whole label.
    pub label: String,
    /// The action beside its result, including any part that tells two steps apart.
    pub visible: String,
    /// Why it waits now.
    pub lock: Lock,
}

/// The file a line is about, on a line under its words.
#[derive(Clone, Debug, PartialEq)]
pub struct PlainFile {
    /// The path as the DM reads it (relative to its folder).
    pub shown: String,
    /// The whole path, when its links may open it.
    pub path: Option<std::path::PathBuf>,
    /// With `Edit in Obsidian`.
    pub edit: bool,
    /// With `Show file`.
    pub show: bool,
}

/// One footer line as data. Its presses are made with `press_undo` and `press_choice`.
pub struct PlainLine<A> {
    pub tone: Tone,
    pub words: String,
    /// What the system itself said, on hover over the words.
    pub hover: Option<String>,
    /// Help lines under the words.
    pub help: Vec<String>,
    pub undo: Option<PlainUndo>,
    pub choices: Vec<PlainChoice>,
    pub file: Option<PlainFile>,
    undo_id: Option<A>,
    choice_ids: Vec<A>,
    pub focus_key: Option<String>,
    /// A kept line's ticket, by its order.
    ticket: Option<crate::design::ResultOrder>,
}

impl<A> PlainLine<A> {
    /// Bind the controls of a movable warning to the object its choices act on.
    pub fn key_by_choice(&mut self, key: impl Fn(&A) -> Option<String>) {
        self.focus_key = self.choice_ids.iter().find_map(key);
    }

    /// A kept line's ticket order: the same result has the same one wherever the footer puts
    /// it, so its controls can be keyed by it (`kit::messages::lines`).
    pub fn ticket_order(&self) -> Option<crate::design::ResultOrder> {
        self.ticket
    }

    /// A line with only words, kept under the order `ticket` when given (a test of how a footer
    /// keys its lines).
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(words: &str, ticket: Option<u64>) -> Self {
        Self {
            tone: Tone::Success,
            words: words.to_owned(),
            hover: None,
            help: Vec::new(),
            undo: None,
            choices: Vec::new(),
            file: None,
            undo_id: None,
            choice_ids: Vec::new(),
            focus_key: None,
            ticket: ticket.map(crate::design::ResultOrder::numbered),
        }
    }

    /// `for_test`, with an Undo of `label` whose press carries `id`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test_undo(words: &str, ticket: u64, label: &str, id: A) -> Self {
        let mut line = Self::for_test(words, Some(ticket));
        line.undo = Some(PlainUndo {
            label: label.to_owned(),
            visible: "Undo".to_owned(),
            lock: Lock::None,
        });
        line.undo_id = Some(id);
        line
    }
}

impl<A: Clone> PlainLine<A> {
    /// The press of its Undo, unless it waits.
    pub fn press_undo(&self) -> Option<Press<A>> {
        if self
            .undo
            .as_ref()
            .is_some_and(|undo| undo.lock.reason().is_some())
        {
            return None;
        }
        Some(Press {
            id: self.undo_id.clone()?,
            ticket: self.ticket.map(Ticket::of),
        })
    }

    /// The press of its choice at `at`, unless it waits.
    pub fn press_choice(&self, at: usize) -> Option<Press<A>> {
        if self.choices.get(at)?.lock.reason().is_some() {
            return None;
        }
        Some(Press {
            id: self.choice_ids.get(at)?.clone(),
            ticket: self.ticket.map(Ticket::of),
        })
    }
}

impl<A> PlainLine<A> {
    fn of(typed: Typed<A>, ticket: Option<crate::design::ResultOrder>) -> Self {
        let Typed {
            body,
            undo,
            choices,
        } = typed;
        let plain_choices = body
            .choices
            .iter()
            .enumerate()
            .map(|(at, what)| {
                let (form, words, hover) = match what {
                    MessageChoice::Choice(words) => (ChoiceForm::Choice, (*words).to_owned(), None),
                    MessageChoice::Primary(words) => {
                        (ChoiceForm::Primary, (*words).to_owned(), None)
                    }
                    MessageChoice::Lose(words) => (ChoiceForm::Lose, (*words).to_owned(), None),
                    MessageChoice::Link { word, hover } => (
                        ChoiceForm::Link,
                        (*word).to_owned(),
                        hover.map(str::to_owned),
                    ),
                    MessageChoice::Dismiss(lost) => (
                        ChoiceForm::Dismiss,
                        super::DISMISS_NAME.to_owned(),
                        (*lost == Lost::TypedWords).then(|| super::DISMISS_NAME.to_owned()),
                    ),
                };
                // A choice named from data says its whole words.
                let words = body
                    .named
                    .get(at)
                    .and_then(Option::as_ref)
                    .map_or(words, |(_, named)| named.label());
                PlainChoice {
                    form,
                    words,
                    hover: body.hovers.get(at).cloned().flatten().or(hover),
                    lock: body.locks[at].clone(),
                    help: body
                        .helps
                        .get(at)
                        .cloned()
                        .flatten()
                        .map(|help| help.to_string()),
                }
            })
            .collect();
        Self {
            tone: body.tone,
            words: body.words.to_string(),
            hover: body.words_hover.clone(),
            help: body.help.iter().map(ToString::to_string).collect(),
            undo: body.undo.as_ref().map(|step| PlainUndo {
                label: step.label(),
                visible: match step.step {
                    super::Step::Verb(super::Verb::Copy, _) if step.tell_apart.is_some() => {
                        step.short()
                    }
                    _ => format!("Undo{}", step.tail()),
                },
                lock: body.undo_lock,
            }),
            choices: plain_choices,
            file: body.file.as_ref().map(|file| PlainFile {
                shown: file.shown(),
                path: file.path(),
                edit: file.edit && file.openable,
                show: file.show && file.openable,
            }),
            undo_id: undo,
            choice_ids: choices,
            focus_key: None,
            ticket,
        }
    }
}

impl<'f, A: 'static> Messages<'f, A> {
    /// Every line, in the footer's one order (`footer_order`): an answer first, results with a
    /// live Undo newest first, reasons, then notices and results with no Undo.
    pub fn into_plain(self) -> Vec<PlainLine<A>> {
        let newest = self.newest;
        let mut lines: Vec<_> = self
            .lines
            .into_iter()
            .map(|mut line| {
                if line.refused {
                    line.rank = refusal_rank(line.order.unwrap_or_default(), newest);
                }
                Ranked(line.rank, line.order, line.typed, line.ticket)
            })
            .collect();
        footer_order(&mut lines);
        lines
            .into_iter()
            .map(|Ranked(_, _, typed, ticket)| PlainLine::of(typed, ticket.map(|t| t.order())))
            .collect()
    }
}

/// Where an owner's lines go: a pane's footer ([`Messages`]) or a save row's own messages
/// ([`RowMessages`]). An owner that feeds both writes its lines once, against this.
pub trait Sink<'f, A: 'static> {
    fn outcome(&mut self, outcome: Outcome<A>);
    fn kept(&mut self, line: KeptLine<'f, A>);
}

impl<'f, A: 'static> Sink<'f, A> for Messages<'f, A> {
    fn outcome(&mut self, outcome: Outcome<A>) {
        Messages::outcome(self, outcome);
    }
    fn kept(&mut self, line: KeptLine<'f, A>) {
        Messages::kept(self, line);
    }
}

impl<'f, A> KeptLine<'f, A> {
    /// The line as plain data, for a place that is no footer (a result under a field).
    pub fn into_plain(self) -> PlainLine<A> {
        PlainLine::of(self.typed, Some(self.ticket.order()))
    }
}

impl<A> FaultMessage<A> {
    /// The message as plain data, for a place that is no footer (a page's placeholder, the
    /// body's own message).
    pub fn into_plain(self) -> PlainLine<A> {
        let (_, typed) = super::Outcome::from(self).parts();
        PlainLine::of(typed, None)
    }
}

impl<A> super::Notice<A> {
    /// The notice as plain data, for a place that is no footer (a notice over a list).
    pub fn into_plain(self) -> PlainLine<A> {
        let (_, typed) = super::Outcome::from(self).parts();
        PlainLine::of(typed, None)
    }
}

/// The tone of a fault: its severity's (`Severity`), so every UI gives one fault one tone.
pub fn fault_tone(fault: &dyn super::Fault) -> Tone {
    fault.severity().tone()
}

/// One line with its place in the footer's order.
struct Ranked<A>(
    FooterRank,
    Option<crate::design::ResultOrder>,
    Typed<A>,
    Option<Ticket>,
);

impl<A> super::Ranked for Ranked<A> {
    fn key(&self) -> (FooterRank, Option<crate::design::ResultOrder>) {
        (self.0, self.1)
    }
}
