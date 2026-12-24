//! A selection over several blocks at rest: each block stays as the page draws it, and the text
//! area holds the block of the selection's head.
use super::callout::callout;
use super::{BlockKind, Hold, NoteModel, Open, Segment, Selection, Toward, derived, owner};

impl NoteModel {
    /// The next act opens the selected blocks again (`settle`). `true`: they rest from now on.
    pub fn rest(&mut self) -> bool {
        let open = self.open.filter(|open| open.hold == Hold::No);
        let Some(Open { selection, .. }) = open.filter(|_| !self.source_view) else {
            return false;
        };
        let block = |at: usize| owner(&self.split.segments, at);
        let range = selection.range();
        if block(range.start) == block(range.end) || self.active_cell().is_some() {
            return false;
        }
        // An act on the selection takes both marks of a pair, or neither.
        let selection = self.drawn_range(selection.anchor.0, selection.head.0, None);
        let (head, segments) = (selection.head.0, &self.split.segments);
        let last = &segments[owner(segments, head)];
        let caret = head.clamp(last.words_start(), last.text.end);
        let seat = derived(segments, Selection::caret(caret));
        if self.seat() != Some(seat) {
            self.projection.take();
        }
        self.open = Some(Open {
            selection,
            seat: Some(seat),
            hold: Hold::Rest,
        });
        true
    }

    /// At rest, the page draws the block of the head too, when that block shows its Markdown while
    /// it is open.
    pub fn covered(&self) -> bool {
        use BlockKind::{Code, Html, Managed, Rule, Table};
        let seat = self.seat().filter(|_| self.resting());
        let block = seat.map(|seat| self.owner(seat.start.0));
        block.is_some_and(|block| {
            matches!(block.kind, Code | Html | Managed | Rule | Table)
                || callout(&self.source[block.text.clone()]).is_some()
        })
    }

    pub fn resting(&self) -> bool {
        self.open.is_some_and(|open| open.hold == Hold::Rest)
    }

    /// The resting selection with its head one letter or one word on. A pair of marks, a row of a
    /// table and a block that Splat manages go as one.
    pub fn step(&self, toward: Toward, word: bool) -> Option<Selection> {
        let now = self.selection().filter(|_| self.resting())?;
        let segments = &self.split.segments;
        let at = owner(segments, now.head.0);
        let block = &segments[at];
        let next = if self.covered() {
            let text = &self.source[block.text.clone()];
            let next = step_in(text, now.head.0 - block.text.start, toward, word);
            next.map(|next| block.text.start + next)
        } else {
            let (seat, view) = (self.seat()?, self.display()?);
            let next = step_in(view.text, view.selection.head.0, toward, word);
            next.map(|next| seat.note(self.input_caret(next)).0)
        };
        let next = next.unwrap_or_else(|| match toward {
            Toward::Start => at.checked_sub(1).map_or(0, |at| segments[at].text.end),
            Toward::End => segments
                .get(at + 1)
                .map_or(self.source.len(), Segment::words_start),
        });
        let next = self.byte(next).0;
        let over = self.drawn_range(now.head.0, next, None).range();
        let head = match toward {
            Toward::Start => over.start,
            Toward::End => over.end,
        };
        Some(Selection {
            head: self.byte(head),
            ..now
        })
    }
}

/// The next stop after `at` in `text`. `None`: `at` is at its edge.
fn step_in(text: &str, at: usize, toward: Toward, word: bool) -> Option<usize> {
    let kind = |c: char| (c.is_alphanumeric() || c == '_', c.is_whitespace());
    let (before, after) = text.split_at(at);
    match toward {
        Toward::Start => {
            let last = before.chars().next_back()?;
            let letter = at - last.len_utf8();
            let words = before.trim_end();
            let end = words.chars().next_back().filter(|_| word);
            Some(end.map_or(letter, |end| {
                words.trim_end_matches(|c| kind(c) == kind(end)).len()
            }))
        }
        Toward::End => {
            let first = after.chars().next()?;
            let words = after.trim_start();
            let start = words.chars().next().filter(|_| word);
            Some(start.map_or(at + first.len_utf8(), |start| {
                text.len() - words.trim_start_matches(|c| kind(c) == kind(start)).len()
            }))
        }
    }
}
