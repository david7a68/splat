//! One note's words over time: revisions, the changes between them, the DM's edits and the steps of Undo.
use super::{Selection, common, folds::FoldOwner};
use crate::note_draft::headings::{self, SharedHeadings};
use std::ops::Range;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BodyRevision(u64);

impl BodyRevision {
    pub(crate) fn next() -> Self {
        Self(crate::note_draft::next_revision())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    pub at: usize,
    pub old: usize,
    pub new: usize,
}

impl Change {
    /// A range of the words before the change, in the words after it. A range the change cuts
    /// becomes a caret at the change's end.
    pub fn covering(self, range: Range<usize>) -> Range<usize> {
        let (old_end, new_end) = (self.at + self.old, self.at + self.new);
        if range.end <= self.at {
            range
        } else if range.start >= old_end {
            range.start - old_end + new_end..range.end - old_end + new_end
        } else {
            new_end..new_end
        }
    }

    pub fn kept(self, selection: Selection) -> Selection {
        let range = selection.range();
        let covered = self.covering(range.clone());
        let reversed = selection.reversed() && covered.len() == range.len();
        Selection::of(covered, reversed)
    }
}

/// The ranges where two texts differ, by their `parts`.
fn hunks(old: &str, new: &str, parts: fn(&str) -> Vec<&str>) -> Vec<[Range<usize>; 2]> {
    let (a, b) = (parts(old), parts(new));
    let end =
        |from: usize, parts: &[&str]| from + parts.iter().map(|part| part.len()).sum::<usize>();
    let deadline = Some(Instant::now() + Duration::from_millis(100));
    let ops = similar::capture_diff_slices_deadline(similar::Algorithm::Myers, &a, &b, deadline);
    let (mut was, mut now) = (0..0, 0..0);
    let mut hunks = Vec::new();
    for op in ops {
        was = was.end..end(was.end, &a[op.old_range()]);
        now = now.end..end(now.end, &b[op.new_range()]);
        if op.tag() != similar::DiffTag::Equal {
            hunks.push([was.clone(), now.clone()]);
        }
    }
    hunks
}

/// The changed words of the changed lines.
pub fn changes_between(old: &str, new: &str) -> Vec<Change> {
    let mut changes = Vec::new();
    for [was, now] in hunks(old, new, |text| text.split_inclusive('\n').collect()) {
        let (old, new) = (&old[was], &new[now.clone()]);
        let words = hunks(old, new, |line| {
            line.split_inclusive(|c: char| !c.is_alphanumeric())
                .collect()
        });
        for [was, to] in words {
            let (prefix, suffix) = common(&old[was.clone()], &new[to.clone()]);
            changes.push(Change {
                at: now.start + to.start + prefix,
                old: was.len() - prefix - suffix,
                new: to.len() - prefix - suffix,
            });
        }
    }
    changes
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub selection: Selection,
    pub cell: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Logged {
    pub from: BodyRevision,
    pub to: BodyRevision,
    pub changes: Vec<Change>,
    pub selection: Option<Placement>,
    pub step: bool,
    /// Words from the file: a view takes them whole, but an edit under way is carried.
    pub load: bool,
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub words: Arc<str>,
    pub revision: BodyRevision,
    pub load: BodyRevision,
    pub folds: FoldOwner,
    pub(crate) log: Arc<[Logged]>,
    pub(crate) headings: Arc<OnceLock<SharedHeadings>>,
}

impl Snapshot {
    pub fn headings(&self) -> SharedHeadings {
        self.headings
            .get_or_init(|| headings::shared(&self.words))
            .clone()
    }
}

/// The changes from revision `at`, each with the selection it states. `None` when the log does
/// not reach back. A view takes the selection of a step of Undo only when it `asked` for it.
pub fn path(
    snapshot: &Snapshot,
    at: BodyRevision,
    asked: Option<BodyRevision>,
) -> Option<Vec<(Change, Option<Placement>)>> {
    if at == snapshot.revision {
        return Some(Vec::new());
    }
    let first = snapshot.log.iter().position(|logged| logged.from == at)?;
    let writes = &snapshot.log[first..];
    if writes.iter().any(|logged| logged.load) {
        return None;
    }
    let mut path = Vec::new();
    for logged in writes {
        path.extend(logged.changes.iter().map(|change| (*change, None)));
        if !logged.changes.is_empty()
            && (!logged.step || asked == Some(logged.to))
            && let Some((_, stated)) = path.last_mut()
        {
            *stated = logged.selection;
        }
    }
    Some(path)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Joining {
    Continues,
    AfterMove,
    Task,
    NewThought,
    Alone,
    /// The file behind a link was removed: no step may bring the link back.
    UndoFile,
    /// The file behind a link just picked could not be made: the pick goes with no Redo.
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkEdit {
    Insert,
    UndoFile,
    Cancel(Selection),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
    pub before: Selection,
    pub after: Selection,
    pub joining: Joining,
    pub cell: bool,
    /// It holds only on the words its view drew: from older words it changes nothing.
    pub exact: bool,
}

impl Edit {
    pub fn alone(range: Range<usize>, text: String, before: Selection, after: Selection) -> Self {
        Self {
            range,
            text,
            before,
            after,
            joining: Joining::Alone,
            cell: false,
            exact: false,
        }
    }

    pub(super) fn exact(
        range: Range<usize>,
        text: String,
        before: Selection,
        after: Selection,
    ) -> Self {
        Self {
            exact: true,
            ..Self::alone(range, text, before, after)
        }
    }

    pub fn task(at: usize, done: bool) -> Self {
        let caret = Selection::caret(at);
        let mark = if done { "x" } else { " " };
        Self {
            joining: Joining::Task,
            ..Self::exact(at + 1..at + 2, mark.into(), caret, caret)
        }
    }

    pub fn typed(&self) -> Option<&str> {
        let text = match self.joining {
            Joining::NewThought => self.text.trim_matches('\n'),
            _ => &self.text,
        };
        (!self.exact && self.range.is_empty() && !text.is_empty()).then_some(text)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Applied {
    pub revision: BodyRevision,
    /// The revision it was made on. After a carried edit the view follows the draft from here.
    pub from: BodyRevision,
    pub carried: bool,
    pub made: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Step {
    pub at: usize,
    pub old: String,
    pub new: String,
    pub before: Option<Placement>,
    pub after: Option<Placement>,
    pub open: Open,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Open {
    Typing(Instant),
    Deleting,
    Closed,
}

impl Open {
    pub fn of(joining: Joining, old: &str, new: &str) -> Self {
        let typed = matches!(joining, Joining::Continues | Joining::AfterMove)
            && !new.contains('\n')
            && new.len() <= TYPED_BYTES;
        if joining == Joining::NewThought || (typed && !new.is_empty()) {
            Self::Typing(Instant::now())
        } else if typed && !old.contains('\n') {
            Self::Deleting
        } else {
            Self::Closed
        }
    }
}

const TYPING_PAUSE: Duration = Duration::from_millis(1_500);
const WORD_BREAK_BYTES: usize = 80;
/// A longer insert is a paste: a step of its own.
const TYPED_BYTES: usize = 32;

impl Step {
    pub fn join(&mut self, next: &Self) -> bool {
        if self.after != next.before {
            return false;
        }
        match (self.open, next.open) {
            (Open::Typing(last), Open::Typing(now))
                if next.old.is_empty()
                    && now.duration_since(last) < TYPING_PAUSE
                    && (self.new.len() < WORD_BREAK_BYTES
                        || !next.new.starts_with(char::is_whitespace))
                    // The caret can be inside the mark that closes a span.
                    && next.at >= self.at
                    && self.new.is_char_boundary(next.at - self.at) =>
            {
                self.new.insert_str(next.at - self.at, &next.new);
            }
            (Open::Deleting, Open::Deleting) if next.at + next.old.len() == self.at => {
                self.at = next.at;
                self.old.insert_str(0, &next.old);
            }
            (Open::Deleting, Open::Deleting) if next.at == self.at => self.old.push_str(&next.old),
            _ => return false,
        }
        self.after = next.after;
        self.open = next.open;
        true
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub(crate) range: Range<usize>,
    pub(crate) revision: BodyRevision,
}

pub fn selection_in(words: &str, range: Range<usize>, reversed: bool) -> Selection {
    Selection::of(range, reversed).clipped(words)
}
