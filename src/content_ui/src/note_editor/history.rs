//! One note's words over time, as its draft (`NoteBody`) keeps them and its views follow them:
//! revisions, the changes between them, the DM's edits and the steps of Undo.
use super::{Selection, common, floor_boundary, folds::FoldOwner};
use crate::note_draft::headings::{self, SharedHeadings};
use std::ops::Range;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// One state of one note's words: no two states share a revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BodyRevision(u64);

impl BodyRevision {
    pub(crate) fn next() -> Self {
        Self(crate::note_draft::next_revision())
    }
}

/// Bytes `at..at + old` became `new` bytes.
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

/// The changes from `old` to `new`, line by line, each in the words the ones before it leave.
pub fn changes_between(old: &str, new: &str) -> Vec<Change> {
    let lines = |words| str::split_inclusive(words, '\n').collect::<Vec<_>>();
    let (a, b) = (lines(old), lines(new));
    let bytes = |lines: &[&str]| lines.iter().map(|line| line.len()).sum::<usize>();
    let deadline = Instant::now() + Duration::from_millis(100);
    let (mut from, mut to) = (0, 0);
    let mut changes = Vec::new();
    for op in
        similar::capture_diff_slices_deadline(similar::Algorithm::Myers, &a, &b, Some(deadline))
    {
        let (was, now) = (bytes(&a[op.old_range()]), bytes(&b[op.new_range()]));
        if op.tag() != similar::DiffTag::Equal {
            let (prefix, suffix) = common(&old[from..from + was], &new[to..to + now]);
            changes.push(Change {
                at: to + prefix,
                old: was - prefix - suffix,
                new: now - prefix - suffix,
            });
        }
        from += was;
        to += now;
    }
    changes
}

/// A selection a write leaves, and whether it is in a table cell's own text area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub selection: Selection,
    pub cell: bool,
}

/// One write: the changes it made from revision `from`, and the selection it states.
#[derive(Clone, Debug)]
pub(crate) struct Logged {
    pub from: BodyRevision,
    pub to: BodyRevision,
    pub changes: Vec<Change>,
    pub selection: Option<Placement>,
    /// A step of Undo: its selection is for the view that asked.
    pub step: bool,
    /// Words from the file: a view takes them whole, but an edit under way is carried.
    pub load: bool,
}

/// The note as a view follows it.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub words: Arc<str>,
    pub revision: BodyRevision,
    /// The revision of the last words read from the file.
    pub load: BodyRevision,
    /// The draft's folds. Each editor puts its own view's owner here in its copy.
    pub folds: FoldOwner,
    pub(crate) log: Arc<[Logged]>,
    pub(crate) headings: Arc<OnceLock<SharedHeadings>>,
}

impl Snapshot {
    /// Read once for this revision.
    pub fn headings(&self) -> SharedHeadings {
        self.headings
            .get_or_init(|| headings::shared(&self.words))
            .clone()
    }
}

/// The changes from revision `at` to the snapshot, each with the selection it states. `None`
/// when the log does not reach back: the view takes the words whole. `asked` is the step of Undo
/// or Redo this view asked for; it keeps its own place through any other step.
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

/// How the DM's edit meets the step before it in the typing history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Joining {
    /// It may join the last step.
    Continues,
    /// The caret moved since: a step of its own, which the next edit may join.
    AfterMove,
    /// A task box pressed: a step of its own, and the selection stays.
    Task,
    /// The first letters on a fresh line, which the next letters join.
    NewThought,
    /// A step of its own that nothing joins.
    Alone,
    /// The file behind a link was removed: no step may bring the link back.
    UndoFile,
    /// The file behind a link just picked could not be made: the pick goes with no Redo.
    Cancel,
}

/// What a write of a link means for the typing history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkEdit {
    Insert,
    UndoFile,
    Cancel(Selection),
}

/// The DM's edit from a view, in bytes of the whole note: `range` becomes `text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
    pub before: Selection,
    pub after: Selection,
    pub joining: Joining,
    /// The view edited one table cell.
    pub cell: bool,
    /// It holds only on the words its view drew: from older words it changes nothing.
    pub exact: bool,
}

impl Edit {
    /// A step of its own.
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

    /// A step of its own that no newer words can carry.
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

    /// The task box whose `[` is at `at`, set to `done`.
    pub fn task(at: usize, done: bool) -> Self {
        let caret = Selection::caret(at);
        let mark = if done { "x" } else { " " };
        Self {
            joining: Joining::Task,
            ..Self::exact(at + 1..at + 2, mark.into(), caret, caret)
        }
    }

    /// The words typed, when the edit put words in and took none out.
    pub fn typed(&self) -> Option<&str> {
        let text = match self.joining {
            // A slash on a new line still opens the command picker.
            Joining::NewThought => self.text.trim_matches('\n'),
            _ => &self.text,
        };
        (!self.exact && self.range.is_empty() && !text.is_empty()).then_some(text)
    }
}

/// What the draft did with an edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Applied {
    pub revision: BodyRevision,
    /// The revision it was made on. After a carried edit the view follows the draft from here.
    pub from: BodyRevision,
    /// The draft changed the edit before it made it: the view's words were older.
    pub carried: bool,
    /// The edit changed the words.
    pub made: bool,
}

/// One step of the typing history: `old` at byte `at` became `new`.
#[derive(Clone, Debug)]
pub(crate) struct Step {
    pub at: usize,
    pub old: String,
    pub new: String,
    pub before: Option<Placement>,
    pub after: Option<Placement>,
    pub open: Open,
}

/// Which edit may still join a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Open {
    Typing(Instant),
    Deleting,
    Closed,
}

impl Open {
    pub fn of(joining: Joining, old: &str, new: &str) -> Self {
        match joining {
            Joining::NewThought => Self::Typing(Instant::now()),
            Joining::Continues | Joining::AfterMove if !new.contains('\n') => {
                if new.len() > TYPED_BYTES {
                    Self::Closed
                } else if !new.is_empty() {
                    Self::Typing(Instant::now())
                } else if !old.contains('\n') {
                    Self::Deleting
                } else {
                    Self::Closed
                }
            }
            _ => Self::Closed,
        }
    }
}

const TYPING_PAUSE: Duration = Duration::from_millis(1_500);
/// A long run of typing breaks at the next word, so one Undo never takes a whole paragraph.
const WORD_BREAK_BYTES: usize = 80;
/// A longer insert is a paste: a step of its own.
const TYPED_BYTES: usize = 32;

impl Step {
    /// Join `next`: typing on at the caret, or a delete right beside this one.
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

/// A range of the note kept for a later event, read back only while the words are unchanged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub(crate) range: Range<usize>,
    pub(crate) revision: BodyRevision,
}

/// The selection `range`, clipped into `words`.
pub fn selection_in(words: &str, range: Range<usize>, reversed: bool) -> Selection {
    let clip = |at: usize| floor_boundary(words, at);
    Selection::of(clip(range.start)..clip(range.end), reversed)
}
