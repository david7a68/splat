//! A document's controls (its links, figures, task boxes and roll tables) through changes of
//! its words, and every state kept for one. Inside one preparation of the words a control is
//! its source byte (`parse::Control`). Across a change of the words, `Controls::carry` is the
//! one function that says which control of the new words is which of the old: a control whose
//! own bytes the change did not touch is the same control, at its byte moved by the change; a
//! control the change touched is gone, and so is all its state. A change of the context only
//! (a new link index, new art) keeps the words, so every control keeps its byte and its state.
use super::parse::{Block, Control, Spans};
use gpui::{App, FocusHandle};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

/// A control's identity in its document, kept through changes of the words while the control
/// is the same one (`Controls::carry`). Its element ids, its focus and its typed words are kept
/// under it, so they follow the control, not a count of blocks or controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct ControlId(u64);

impl ControlId {
    /// No control's: never made by `Controls::carry`, which starts at 1.
    pub const UNKNOWN: Self = Self(0);
}

impl std::fmt::Display for ControlId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// What a change of the words did: the bytes before `prefix` and from `old_end` on (in the old
/// words) are the same bytes in the new words. A change that only inserts or only removes
/// bytes can be placed anywhere in `slide`: any place there gives the same new words.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Change {
    prefix: usize,
    old_end: usize,
    /// How many bytes longer the new words are.
    delta: isize,
    /// Where a pure insertion or removal can start, in the old words; none for a rewrite.
    slide: Option<Range<usize>>,
}

impl Change {
    /// No change of the words: a new context only (a new link index, new art).
    pub fn none() -> Self {
        Self::between("", "")
    }

    /// The change from `old` to `new`, from their common start and end: O(the words), once
    /// for each new preparation.
    pub fn between(old: &str, new: &str) -> Self {
        let (old, new) = (old.as_bytes(), new.as_bytes());
        let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
        let suffix = old
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let shorter = old.len().min(new.len());
        let delta = new.len() as isize - old.len() as isize;
        // Only an insertion or only a removal: the old (or new) words are a start and an end
        // of the other, which can meet anywhere from where the common end may begin to where
        // the common start ends.
        let slide = (prefix + suffix >= shorter).then(|| shorter - suffix.min(shorter)..prefix);
        let suffix = suffix.min(shorter - prefix);
        Self {
            prefix,
            old_end: old.len() - suffix,
            delta,
            slide,
        }
    }

    /// Where the old words' bytes `span` are in the new words, when the change left all of them
    /// as they were; none when it touched any of them.
    fn carry(&self, span: &Range<usize>) -> Option<Range<usize>> {
        let shifted = || {
            let by = |at: usize| (at as isize + self.delta) as usize;
            by(span.start)..by(span.end)
        };
        match &self.slide {
            // The removed bytes, or the place of the inserted ones, can lie after the span
            // (it stays) or before it (it moves).
            Some(slide) => {
                let removed = (-self.delta).max(0) as usize;
                if slide.end >= span.end {
                    Some(span.clone())
                } else if slide.start + removed <= span.start {
                    Some(shifted())
                } else {
                    None
                }
            }
            None if span.end <= self.prefix => Some(span.clone()),
            None if span.start >= self.old_end => Some(shifted()),
            None => None,
        }
    }
}

/// A control of the current preparation: its source bytes and its block.
#[derive(Clone, Debug)]
struct Placed {
    control: Control,
    span: Range<usize>,
    block: usize,
    /// It is a roll table's: its result and pending roll are kept in the state context by its
    /// source byte, and move with it.
    table: bool,
}

/// What a control keeps from frame to frame.
#[derive(Default)]
struct State {
    focus: Option<FocusHandle>,
    /// Its ring was shown in the last frame (a link or a figure comes into view once, as it
    /// takes the keyboard).
    shown: bool,
    /// A roll table's typed roll.
    typed: String,
}

/// The current preparation's controls and their state: one owner, made again only by `carry`.
#[derive(Default)]
pub(super) struct Controls {
    next: u64,
    ids: Rc<HashMap<Control, ControlId>>,
    placed: HashMap<ControlId, Placed>,
    state: HashMap<ControlId, State>,
}

impl Controls {
    /// THE one move of control state through a new preparation. `change` is what happened to
    /// the words since the last one (none: other words altogether, as another note); `blocks`
    /// and `spans` are the new preparation. A control whose bytes the change left whole keeps
    /// its identity and all its state; every other old control is gone with its state.
    /// `roll` moves the roll tables' state in the state context, which is kept by their
    /// controls: each from its old control to its new one, or cleared (none). Other words
    /// altogether (another document) move none: that state is the other document's, kept for
    /// it in the state context.
    pub fn carry(
        &mut self,
        change: Option<&Change>,
        blocks: &[Block],
        spans: &Spans,
        roll: impl FnOnce(Vec<(Control, Option<Control>)>),
    ) {
        // Each old control's identity, at its byte in the new words.
        let mut carried: HashMap<usize, ControlId> = self
            .placed
            .iter()
            .filter_map(|(id, placed)| {
                let span = change?.carry(&placed.span)?;
                Some((span.start, *id))
            })
            .collect();
        let mut ids = HashMap::new();
        let mut placed = HashMap::new();
        for (block, control, table) in controls_of(blocks) {
            let id = carried.remove(&control.source().0).unwrap_or_else(|| {
                self.next += 1;
                ControlId(self.next)
            });
            ids.insert(control, id);
            placed.insert(
                id,
                Placed {
                    control,
                    span: spans.span(control),
                    block,
                    table,
                },
            );
        }
        let mut moves = Vec::new();
        for (id, old) in std::mem::replace(&mut self.placed, placed) {
            let new = self.placed.get(&id);
            if new.is_none() {
                self.state.remove(&id);
            }
            let new = new.map(|new| new.control);
            if old.table && new != Some(old.control) {
                moves.push((old.control, new));
            }
        }
        if change.is_some() && !moves.is_empty() {
            roll(moves);
        }
        self.ids = Rc::new(ids);
    }

    /// Each control's identity in the current preparation.
    pub fn ids(&self) -> Rc<HashMap<Control, ControlId>> {
        self.ids.clone()
    }

    /// The block a control is in, in the current preparation.
    pub fn block(&self, id: ControlId) -> Option<usize> {
        self.placed.get(&id).map(|placed| placed.block)
    }

    /// The control `id` is in the current preparation, if it is still there: a caller that kept
    /// an identity from an earlier frame asks whether its control is still the same one.
    pub fn control(&self, id: ControlId) -> Option<Control> {
        self.placed.get(&id).map(|placed| placed.control)
    }

    /// The control's focus handle, made the first time it is asked for: a Tab stop.
    pub fn focus(&mut self, id: ControlId, cx: &mut App) -> FocusHandle {
        let state = self.state.entry(id).or_default();
        state
            .focus
            .get_or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone()
    }

    /// Whether the control's ring was shown in the last frame; and keep whether it is now.
    pub fn shown(&mut self, id: ControlId, now: bool) -> bool {
        let state = self.state.entry(id).or_default();
        std::mem::replace(&mut state.shown, now)
    }

    /// A roll table's typed roll.
    pub fn typed(&self, id: ControlId) -> String {
        self.state
            .get(&id)
            .map(|state| state.typed.clone())
            .unwrap_or_default()
    }

    /// Keep a roll table's typed roll; give the one it had.
    pub fn set_typed(&mut self, id: ControlId, typed: String) -> String {
        std::mem::replace(&mut self.state.entry(id).or_default().typed, typed)
    }
}

/// Every control of `blocks`, with its block and whether it is a roll table's.
fn controls_of(blocks: &[Block]) -> impl Iterator<Item = (usize, Control, bool)> + '_ {
    blocks.iter().enumerate().flat_map(
        |(at, block)| -> Box<dyn Iterator<Item = (usize, Control, bool)> + '_> {
            match block {
                Block::Paragraph(paragraph) => Box::new(
                    paragraph
                        .links
                        .iter()
                        .map(|link| link.control)
                        .chain(paragraph.task_source)
                        .map(move |control| (at, control, false)),
                ),
                Block::Figures(figures, _) => Box::new(
                    figures
                        .iter()
                        .map(move |figure| (at, figure.control, false)),
                ),
                Block::Table(table) => {
                    Box::new(table.control.map(|control| (at, control, true)).into_iter())
                }
                _ => Box::new(std::iter::empty()),
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::Change;

    /// Where a control of `old` at `span` is in `new`.
    fn carried(
        old: &str,
        new: &str,
        span: std::ops::Range<usize>,
    ) -> Option<std::ops::Range<usize>> {
        Change::between(old, new).carry(&span)
    }

    #[test]
    fn a_control_follows_the_change_when_its_own_bytes_stay() {
        let old = "[[A]] [[B]]";
        let (a, b) = (0..5, 6..11);
        // Words before both: both move.
        let new = "Walk to [[A]] [[B]]";
        assert_eq!(carried(old, new, a.clone()), Some(8..13));
        assert_eq!(carried(old, new, b.clone()), Some(14..19));
        // A link like them added before both: the common bytes do not split either one.
        let new = "[[C]] [[A]] [[B]]";
        assert_eq!(carried(old, new, a.clone()), Some(6..11));
        assert_eq!(carried(old, new, b.clone()), Some(12..17));
        // A link like them added after both: neither moves.
        let new = "[[A]] [[B]] [[C]]";
        assert_eq!(carried(old, new, a.clone()), Some(a.clone()));
        assert_eq!(carried(old, new, b.clone()), Some(b.clone()));
        // B rewritten: B is gone, A stays.
        let new = "[[A]] [[D]]";
        assert_eq!(carried(old, new, a.clone()), Some(a.clone()));
        assert_eq!(carried(old, new, b.clone()), None);
        // A removed: B moves back.
        let new = " [[B]]";
        assert_eq!(carried(old, new, a), None);
        assert_eq!(carried(old, new, b), Some(1..6));
        // A task box's own write: its `[` stays.
        assert_eq!(carried("- [ ] Gate", "- [x] Gate", 2..3), Some(2..3));
        // The same words: everything stays.
        assert_eq!(carried(old, old, 6..11), Some(6..11));
    }
}
