//! One note's words over time. The draft owns them (`NoteBody`), with a [`Versions`]: a revision
//! that names each state of the words, a short log of the changes between them, and the one
//! typing history that Ctrl+Z and Ctrl+Y step through, whichever view is drawn or none.
//!
//! A view of the note (the page's editor, the Notes panel's) keeps its copy of the words only as
//! a cache at a revision. It follows the draft by the log ([`Snapshot::since`]): its selection
//! moves through each logged change ([`Change::kept`]), or takes the selection a write states.
//! No view compares texts to guess what happened, and nothing but the draft records history.
//!
//! Every write takes a fresh revision, unique in the process, so two states of any notes never
//! share one: a view that holds a revision holds exactly those words.
use super::{NoteByte, Selection, common, floor_boundary, normalise_line_endings, normalised_at};
use std::collections::VecDeque;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use unicode_segmentation::UnicodeSegmentation as _;

/// How many changes the log keeps: a view further behind takes the words whole.
const LOG: usize = 64;

/// One state of one note's words. Only a write makes one ([`Versions`]); none is made from a
/// number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BodyRevision(u64);

impl BodyRevision {
    fn fresh() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// One load of a note's words from its file (a load, a reload, a discard): a view takes the
/// things a load gives (the Notes panel's window) once per load. Only `Versions` makes one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LoadId(u64);

impl LoadId {
    fn fresh() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// One change of the words: bytes `at..at + old` became `new` bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    pub at: usize,
    pub old: usize,
    pub new: usize,
}

impl Change {
    /// A range of the words before the change, in the words after it: the one mapping, for a
    /// view's selection and for an edit carried to the draft alike. Kept when it ends at or
    /// before the change (an end that words are put in at stays before them, and so does a caret);
    /// moved with the words when it starts at or after the change's end (a start that words are
    /// put in at goes after them), so it keeps covering the same words; a caret at the change's
    /// end when the change touches its inside. So it is never a range the DM did not make.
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

    /// The DM's selection before the change, in the words after it (`covering`); a selection
    /// the change cut keeps no direction.
    pub fn kept(self, selection: Selection) -> Selection {
        let range = selection.range();
        let covered = self.covering(range.clone());
        let reversed = selection.reversed() && covered.len() == range.len();
        Selection::of(covered, reversed)
    }
}

/// The changes a write of whole words made, from `old` to `new`, in order, each in the words the
/// ones before it leave: the one reading of words that come whole (the app's own write, an act,
/// words from the file). It is read line by line (a line diff): a line both words hold whole is
/// the same line, so a view's selection and a DM's late edit in it keep to it, whatever changed
/// above and below it. Within changed lines we match words too, so an edit of a word between
/// two changes on its line stays on that word. Empty when the words are the same.
pub fn changes_between(old: &str, new: &str) -> Vec<Change> {
    if old == new {
        return Vec::new();
    }
    // The lines or words, including separators, and where each starts.
    fn parts<'a>(iter: impl Iterator<Item = &'a str>) -> (Vec<&'a str>, Vec<usize>) {
        let parts: Vec<_> = iter.collect();
        let mut starts = Vec::with_capacity(parts.len() + 1);
        let mut at = 0;
        for part in &parts {
            starts.push(at);
            at += part.len();
        }
        starts.push(at);
        (parts, starts)
    }
    let (old_lines, old_starts) = parts(old.split_inclusive('\n'));
    let (new_lines, new_starts) = parts(new.split_inclusive('\n'));
    let mut changes = Vec::new();
    let mut push = |at: usize, was: &str, now: &str| {
        let (prefix, suffix) = common(was, now, usize::MAX);
        changes.push(Change {
            // All earlier changes have landed, so this change starts at its new byte.
            at: at + prefix,
            old: was.len() - prefix - suffix,
            new: now.len() - prefix - suffix,
        });
    };
    let lines = line_hunks(&old_lines, &new_lines);
    // All word comparisons share one budget. A large rewrite that already reached the
    // limit on lines gets no second pass.
    let mut steps = if matches!(lines, LineHunks::OverLimit { .. }) {
        LINE_STEPS
    } else {
        0
    };
    for (a, b) in lines.ranges() {
        let at = new_starts[b.start];
        let was = &old[old_starts[a.start]..old_starts[a.end]];
        let now = &new[at..new_starts[b.end]];
        if was.is_empty() || now.is_empty() || steps >= LINE_STEPS {
            push(at, was, now);
            continue;
        }
        let (left, left_at) = parts(was.split_word_bounds());
        let (right, right_at) = parts(now.split_word_bounds());
        for (a, b) in compare(&left, &right, &mut steps).ranges() {
            push(
                at + right_at[b.start],
                &was[left_at[a.start]..left_at[a.end]],
                &now[right_at[b.start]..right_at[b.end]],
            );
        }
    }
    changes
}

/// The most steps the line comparison takes (`line_hunks`): a rewrite of most lines of a long
/// note would cost about the square of its lines, so past this the comparison stops.
const LINE_STEPS: usize = 1_000_000;

/// The runs of lines two words differ in (`line_hunks`).
#[derive(Debug, PartialEq)]
pub(crate) enum LineHunks {
    /// Each run, in order: the lines `old` of the old words became the lines `new` of the new.
    Found(Vec<(Range<usize>, Range<usize>)>),
    /// The comparison stopped at its limit (`LINE_STEPS`): everything between the lines both
    /// words start and end with is one run. Correct, only less exact.
    OverLimit {
        old: Range<usize>,
        new: Range<usize>,
    },
}

impl LineHunks {
    /// The runs, each as old lines and new lines.
    fn ranges(self) -> Vec<(Range<usize>, Range<usize>)> {
        match self {
            Self::Found(hunks) => hunks,
            Self::OverLimit { old, new } => vec![(old, new)],
        }
    }
}

/// The runs of lines `old` and `new` differ in: the shortest edit (Myers' comparison, after the
/// lines both start and end with), within `LINE_STEPS` steps; past them, one run.
pub(crate) fn line_hunks(old: &[&str], new: &[&str]) -> LineHunks {
    compare(old, new, &mut 0)
}

/// The same comparison for lines and for the words of a changed run of lines.
fn compare(old: &[&str], new: &[&str], steps: &mut usize) -> LineHunks {
    let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (a, b) = (&old[head..old.len() - tail], &new[head..new.len() - tail]);
    let (n, m) = (a.len() as isize, b.len() as isize);
    let shift = |(was, now): (Range<usize>, Range<usize>)| {
        (
            was.start + head..was.end + head,
            now.start + head..now.end + head,
        )
    };
    if n == 0 || m == 0 {
        let hunks = (n + m > 0).then(|| shift((0..a.len(), 0..b.len())));
        return LineHunks::Found(hunks.into_iter().collect());
    }
    // `furthest[k]`: the furthest old line reached on diagonal `k` (old line minus new line),
    // kept for each number of edits `d` (`trace[d]`, diagonals `-d..=d`) to walk back.
    let reach = (n + m) as usize;
    let mut furthest = vec![0isize; 2 * reach + 3];
    let at = |k: isize| (k + reach as isize + 1) as usize;
    let mut trace: Vec<Vec<isize>> = Vec::new();
    let mut end = None;
    'edits: for d in 0..=reach as isize {
        for k in (-d..=d).step_by(2) {
            let mut x = if k == -d || (k != d && furthest[at(k - 1)] < furthest[at(k + 1)]) {
                furthest[at(k + 1)]
            } else {
                furthest[at(k - 1)] + 1
            };
            let mut y = x - k;
            *steps += 1;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
                *steps += 1;
            }
            furthest[at(k)] = x;
            if *steps > LINE_STEPS {
                return LineHunks::OverLimit {
                    old: head..old.len() - tail,
                    new: head..new.len() - tail,
                };
            }
            if x >= n && y >= m {
                end = Some(d);
                break 'edits;
            }
        }
        trace.push(furthest[at(-d)..=at(d)].to_vec());
    }
    let Some(edits) = end else {
        unreachable!("n + m edits always reach the end");
    };
    // Walk back from the end: each edit is one old line gone or one new line in.
    let mut ops: Vec<(isize, isize, bool)> = Vec::with_capacity(edits as usize);
    let (mut x, mut y) = (n, m);
    for d in (1..=edits).rev() {
        let before = &trace[(d - 1) as usize];
        let read = |k: isize| before[(k + d - 1) as usize];
        let k = x - y;
        let inserted = k == -d || (k != d && read(k - 1) < read(k + 1));
        let from = if inserted { k + 1 } else { k - 1 };
        let (px, py) = (read(from), read(from) - from);
        ops.push((px, py, inserted));
        (x, y) = (px, py);
    }
    ops.reverse();
    let mut hunks: Vec<(Range<usize>, Range<usize>)> = Vec::new();
    for (x, y, inserted) in ops {
        let (x, y) = (x as usize, y as usize);
        match hunks.last_mut() {
            Some((was, now)) if was.end == x && now.end == y => {
                if inserted {
                    now.end += 1;
                } else {
                    was.end += 1;
                }
            }
            _ => hunks.push(if inserted {
                (x..x, y..y + 1)
            } else {
                (x..x + 1, y..y)
            }),
        }
    }
    LineHunks::Found(hunks.into_iter().map(shift).collect())
}

/// One write in the log: from revision `from` to `to`, the changes it made (one for an edit or
/// a step; one for each changed span in a write of whole words, `changes_between`), and
/// the selection it leaves when it states one (Undo's, an own write's caret). A view at `from`
/// moves its selection through the changes, or takes the stated one. A step's selection
/// (Ctrl+Z, Ctrl+Y) is the asking view's only (`path`): another view of the note keeps its own
/// selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Logged {
    pub from: BodyRevision,
    /// The load of the words at `from`. A write that loads other words from the file is logged
    /// with the load before it, so a view's way from `from` never crosses a load (`since`).
    pub from_load: LoadId,
    pub to: BodyRevision,
    pub changes: Arc<[Change]>,
    pub selection: Option<Placement>,
    kind: WriteKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WriteKind {
    Edit,
    Step,
}

/// A selection restored by the draft, in the editing surface of that step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub selection: Selection,
    pub cell: bool,
}

/// The note as a view follows it: its words, their revision and the log that leads to them.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub words: Arc<str>,
    pub revision: BodyRevision,
    pub log: Arc<[Logged]>,
    /// The load these words come from (`Versions::loaded`).
    pub load: LoadId,
    /// The note's one owner of its heading folds (`folds::FoldOwner`): the draft's, so every
    /// view of the note asks the same one, and it goes with the draft.
    pub folds: super::folds::FoldOwner,
    /// The headings of these words, read once when a feature or a view asks (`headings`).
    headings: Arc<std::sync::OnceLock<Arc<crate::note_draft::headings::Headings>>>,
}

impl Snapshot {
    /// The headings of these words (`note_draft::headings::headings`): read once for this
    /// revision, the first time a feature or a view asks, and shared by every holder of it.
    pub fn headings(&self) -> Arc<crate::note_draft::headings::Headings> {
        Arc::clone(
            self.headings
                .get_or_init(|| Arc::new(crate::note_draft::headings::headings(&self.words))),
        )
    }

    /// The writes from `revision` to these words, in order: none at this revision; `None` when
    /// `revision` is older than the log, of other words, or of another load (the view then takes
    /// the words whole). A load is not an edit: no selection is moved through one, whatever the
    /// log holds. The one way a view gets a path (`path`).
    pub fn since(&self, revision: BodyRevision) -> Option<&[Logged]> {
        if revision == self.revision {
            return Some(&[]);
        }
        let first = self.log.iter().position(|logged| logged.from == revision)?;
        (self.log[first].from_load == self.load).then(|| &self.log[first..])
    }
}

/// A view's way to a snapshot: from its words (revision `at`) to the snapshot's words. Each
/// change, with the selection it states (a write's stated selection goes with its last change).
/// A log that does not reach `at` has no way: `None`, and the view takes the words whole.
///
/// `asked`: the step this view asked for (its Ctrl+Z or Ctrl+Y). Only that step's selection is
/// stated to the view; through any other step its own selection moves with the changed bytes.
pub fn path(
    snapshot: &Snapshot,
    at: BodyRevision,
    asked: Option<BodyRevision>,
) -> Option<Vec<(Change, Option<Placement>)>> {
    Some(
        snapshot
            .since(at)?
            .iter()
            .flat_map(|logged| {
                let stated = logged
                    .selection
                    .filter(|_| logged.kind == WriteKind::Edit || asked == Some(logged.to));
                let last = logged.changes.len().saturating_sub(1);
                logged
                    .changes
                    .iter()
                    .enumerate()
                    .map(move |(at, change)| (*change, stated.filter(|_| at == last)))
            })
            .collect(),
    )
}

/// How the DM's edit meets the step before it in the typing history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Joining {
    /// It may join the last step (typing on at its end, deleting next to it).
    Continues,
    /// The caret moved since the last edit: a step of its own, which the next edit may join.
    AfterMove,
    /// A task box pressed: one byte, a step of its own, and the selection stays.
    Task,
    /// The first letters on a fresh line, including the breaks the editor supplied.
    /// Start a typing group that the next letters can join.
    NewThought,
    /// A key that rewrites the Markdown around the caret (`markdown_keys`: Enter in a list,
    /// Ctrl+B, Ctrl+I): a step of its own, and no edit joins it.
    Alone,
}

/// The DM's edit from a view, in bytes of the whole note: an operation with its meaning, so the
/// draft can carry it to newer words (`Versions::edit`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    /// The bytes `range` become `text`; `before` and `after` are the selections around it.
    Replace {
        range: Range<usize>,
        text: String,
        before: Selection,
        after: Selection,
        joining: Joining,
        /// The view edited one cell. A later caret move cannot tell Undo this.
        cell: bool,
    },
    /// An act on a thing the DM saw drawn on the view's words: on other words it means nothing.
    Exact(Exact),
}

/// A link or embed and its inverse have different owners. Only insertion is a typing step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkEdit {
    Insert,
    /// Undo add removed the file. No typing step may bring its link back.
    UndoFile,
    /// The file could not be made. Take back the tentative insert and its selection without Redo.
    Cancel(Selection),
}

/// An edit that holds only on the words its view drew (`Edit::Exact`). From older words (the
/// view was behind: a sync, an own write, another view's edit came first) the draft makes no
/// change, and the view takes the words from its base: the next frame shows the thing as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Exact {
    /// A structural table edit or a replacement entering or leaving a cell.
    Table(Replacement),
    /// The task box whose `[` is at `at` becomes checked (`done`) or not, as the DM pressed it;
    /// when it already is, or no box is there, nothing changes. The selection stays.
    SetTask { at: usize, done: bool },
    /// A link or embed written or taken back at the exact bytes the picker saw.
    Pick {
        action: LinkEdit,
        edit: Replacement,
        cell: bool,
    },
    /// The bytes `range` become `text`, a step of its own with the caret after it: the find's
    /// matches the DM saw drawn on these words, replaced (Ctrl+H, `NoteModel::replace_matches`).
    Replace {
        range: Range<usize>,
        text: String,
        before: Selection,
    },
}

impl Edit {
    /// The words typed when the edit put words in and took none out.
    pub fn typed(&self) -> Option<&str> {
        match self {
            // A slash on a new line still opens the command picker.
            Self::Replace {
                range,
                text,
                joining: Joining::NewThought,
                ..
            } if range.is_empty() => Some(text.trim_matches('\n')),
            Self::Replace { range, text, .. } if range.is_empty() && !text.is_empty() => Some(text),
            Self::Replace { .. } | Self::Exact(_) => None,
        }
    }

    /// The selection the edit leaves, when it states one.
    pub fn after(&self) -> Option<Selection> {
        match self {
            Self::Replace { after, .. }
            | Self::Exact(Exact::Table(Replacement { after, .. }))
            | Self::Exact(Exact::Pick {
                edit: Replacement { after, .. },
                ..
            }) => Some(*after),
            Self::Exact(Exact::Replace { range, text, .. }) => {
                let end = range.start + text.len();
                Some(Selection::of(end..end, false))
            }
            Self::Exact(Exact::SetTask { .. }) => None,
        }
    }
}

/// A replace that is one step of its own: the bytes `range` become `text`, with the selections
/// `before` and `after` it. A Markdown key's rule, a pasted link, a pick and a find's replace
/// make one. It has no joining and no other kind, so it is a replace with `Joining::Alone` by its
/// type; [`Replacement::into_edit`] is the one place that makes the history's [`Edit`] from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replacement {
    pub range: Range<usize>,
    pub text: String,
    pub before: Selection,
    pub after: Selection,
}

impl Replacement {
    /// The history's edit: `Edit::Replace`, a step of its own (`Joining::Alone`).
    pub fn into_edit(self, cell: bool) -> Edit {
        let Self {
            range,
            text,
            before,
            after,
        } = self;
        Edit::Replace {
            range,
            text,
            before,
            after,
            joining: Joining::Alone,
            cell,
        }
    }
}

/// What the draft did with the DM's edit: the revision it made, the revision it was made on,
/// and whether the edit was carried (its view's words were of an older revision: the edit's range
/// moved through the changes since, or was clipped into the words where the log does not reach
/// back). A view whose edit was carried follows the draft from `from`: the edit's write states
/// the selection it leaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Applied {
    pub revision: BodyRevision,
    pub from: BodyRevision,
    pub carried: bool,
    /// The edit changed the words. False: nothing changed (an `Exact` edit from older words,
    /// a box already so, a range outside the words).
    pub made: bool,
}

/// What Undo or Redo did: the new revision, the change, and the selection it puts back (`None`:
/// the selection keeps its place against the change).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stepped {
    pub revision: BodyRevision,
    pub change: Change,
    pub selection: Option<Selection>,
}

/// One step of the typing history: bytes `at..at + old.len()` were `old` and became `new`.
/// `before` and `after` are the selections around it; `None` where the step leaves the
/// selection where it is (a task box pressed, a write with no caret).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Step {
    at: usize,
    old: String,
    new: String,
    before: Option<Placement>,
    after: Option<Placement>,
    /// What the next edit may join.
    open: Open,
}

/// Which edit may still join a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Open {
    /// Typing at its caret, including just inside a closing mark. Time of the last key.
    Typing(Instant),
    /// A delete next to it: the next character back (Backspace) or forward (Delete).
    Deleting,
    /// Nothing: a newline, a write by the program, or a caret move after it.
    Closed,
}

/// The typing history: Undo goes back through `done`, Redo forward through `undone`.
#[derive(Clone, Debug, Default)]
struct History {
    done: Vec<Step>,
    undone: Vec<Step>,
    /// A pick is a new branch unless Create fails in this same press. Only its
    /// immediate cancellation can put the old Redo steps back.
    before_pick: Option<Vec<Step>>,
}

impl History {
    fn pick(&mut self, step: Step, action: LinkEdit) {
        match action {
            LinkEdit::Insert => {
                self.before_pick = Some(std::mem::take(&mut self.undone));
                self.done.push(step);
            }
            LinkEdit::Cancel(_) => {
                if let Some(undone) = self.before_pick.take()
                    && self.done.pop().is_some_and(|pick| {
                        pick.at == step.at && pick.old == step.new && pick.new == step.old
                    })
                {
                    self.undone = undone;
                } else {
                    *self = Self::default();
                }
            }
            LinkEdit::UndoFile => *self = Self::default(),
        }
    }

    /// Record an edit, joining the last step when the rule allows.
    fn record(&mut self, step: Step) {
        self.before_pick = None;
        self.undone.clear();
        if let Some(last) = self.done.last_mut() {
            if join(last, &step) {
                return;
            }
            // Undo of the new step must not reopen the one before it.
            last.open = Open::Closed;
        }
        self.done.push(step);
    }

    /// No edit joins the last step any more (a caret move, a write by the program).
    fn close(&mut self) {
        if let Some(last) = self.done.last_mut() {
            last.open = Open::Closed;
        }
    }
}

/// How an edit may be joined and joins: typing and deleting only, never a newline.
fn open_of(old: &str, new: &str, now: Instant) -> Open {
    if new.contains('\n') {
        Open::Closed
    } else if !new.is_empty() {
        Open::Typing(now)
    } else if !old.contains('\n') {
        Open::Deleting
    } else {
        Open::Closed
    }
}

/// Break at a pause or the next word after a short stretch of typing. Also bound
/// runs without spaces. Only check between edits, so a paste or composition stays whole.
const TYPING_PAUSE: Duration = Duration::from_millis(1_500);
const WORD_BREAK_BYTES: usize = 80;
const MAX_JOINED_BYTES: usize = 128;

/// Continue typing at the caret, or delete the bytes right before or after the last step.
/// A formatting command or a fresh line can put closing marks or a line break after the caret.
fn join(last: &mut Step, next: &Step) -> bool {
    if last.after != next.before {
        return false;
    }
    match (last.open, next.open) {
        (Open::Typing(previous), Open::Typing(now))
            if next.old.is_empty()
                && now.duration_since(previous) < TYPING_PAUSE
                && last.new.len() + next.new.len() <= MAX_JOINED_BYTES
                && (last.new.len() < WORD_BREAK_BYTES
                    || !next.new.starts_with(char::is_whitespace))
                && next.at >= last.at
                && last.new.is_char_boundary(next.at - last.at)
                && (next.at == last.at + last.new.len()
                    || last
                        .after
                        .is_some_and(|at| at.selection.range() == (next.at..next.at))) =>
        {
            last.new.insert_str(next.at - last.at, &next.new);
        }
        (Open::Deleting, Open::Deleting) if next.at + next.old.len() == last.at => {
            last.at = next.at;
            last.old.insert_str(0, &next.old);
        }
        (Open::Deleting, Open::Deleting) if next.at == last.at => last.old.push_str(&next.old),
        _ => return false,
    }
    last.after = next.after;
    last.open = next.open;
    true
}

/// Whether `words` holds `text` at `at`.
fn holds(words: &str, at: usize, text: &str) -> bool {
    words.get(at..at + text.len()) == Some(text)
}

/// A selection given in bytes, clipped into `words` (each end on a character boundary).
fn clip(words: &str, selection: Selection) -> Selection {
    selection.clipped(words)
}

/// One note's revision, log and typing history (see the module). The words themselves are the
/// caller's (`NoteBody`'s draft): each write takes them as `&mut String`.
#[derive(Clone, Debug)]
pub struct Versions {
    revision: BodyRevision,
    history: History,
    log: VecDeque<Logged>,
    load: LoadId,
    /// The note's heading folds (`folds::FoldOwner`), given to each view in its snapshot.
    folds: super::folds::FoldOwner,
}

impl Default for Versions {
    fn default() -> Self {
        Self::new()
    }
}

impl Versions {
    /// A fresh revision, an empty history and log.
    pub fn new() -> Self {
        Self {
            revision: BodyRevision::fresh(),
            history: History::default(),
            log: VecDeque::new(),
            load: LoadId::fresh(),
            folds: super::folds::FoldOwner::default(),
        }
    }

    /// The same revision and history with no fold: a copy is another document
    /// (`NoteBody`'s copy), whose folds are its own.
    pub fn copy_as_new(&self) -> Self {
        Self {
            folds: super::folds::FoldOwner::default(),
            ..self.clone()
        }
    }

    /// The note as a view follows it: `words` (the words these versions are of), the revision,
    /// the log and the load. The one maker of a `Snapshot`.
    pub fn snapshot(&self, words: &str) -> Snapshot {
        self.snapshot_shared(words.into())
    }

    pub fn snapshot_shared(&self, words: Arc<str>) -> Snapshot {
        Snapshot {
            words,
            revision: self.revision,
            log: self.log(),
            load: self.load,
            folds: self.folds.clone(),
            headings: Arc::default(),
        }
    }

    /// The words' revision now.
    pub fn revision(&self) -> BodyRevision {
        self.revision
    }

    /// The log, oldest first.
    pub fn log(&self) -> Arc<[Logged]> {
        self.log.iter().cloned().collect()
    }

    /// How many steps Undo and Redo can take.
    pub fn steps(&self) -> (usize, usize) {
        (self.history.done.len(), self.history.undone.len())
    }

    /// A range of the words at revision `at`, kept for a later event: `Some` only while `at` is
    /// the revision now and the range lies on character boundaries of `words`.
    pub fn place(&self, words: &str, at: BodyRevision, range: Range<usize>) -> Option<Place> {
        (at == self.revision
            && range.start <= range.end
            && words.is_char_boundary(range.start)
            && words.is_char_boundary(range.end))
        .then_some(Place {
            range,
            revision: at,
        })
    }

    /// A kept place, while the words are the revision it was kept at.
    pub fn read(&self, place: &Place) -> Option<Range<usize>> {
        (place.revision == self.revision).then(|| place.range.clone())
    }

    /// A change of the words: a fresh revision, logged with the selection it states.
    fn logged(
        &mut self,
        changes: Vec<Change>,
        selection: Option<Placement>,
        kind: WriteKind,
    ) -> BodyRevision {
        let to = BodyRevision::fresh();
        if self.log.len() == LOG {
            self.log.pop_front();
        }
        self.log.push_back(Logged {
            from: self.revision,
            from_load: self.load,
            to,
            changes: changes.into(),
            selection,
            kind,
        });
        self.revision = to;
        to
    }

    /// The DM's edit from a view whose words are revision `base`: one step of the typing
    /// history by the joining rule, except for a file reversal (`LinkEdit`). The DM's words
    /// are never dropped: an edit from an older
    /// revision is carried to the words now through the logged changes since (`Change::covering`,
    /// the mapping a view's selection takes), or clipped into the words where the log does not
    /// reach back, and applied there as a step of its own (`carried`).
    pub fn edit(&mut self, words: &mut String, base: BodyRevision, edit: Edit) -> Applied {
        self.edit_as(words, base, edit, false, Instant::now())
    }

    /// `edit`, for an edit the draft changed before it records it (the page's paragraph break
    /// before a new thought): one step, as `edit`; the view did not type these words, so the
    /// write states the selection it leaves and is answered as carried, and the view takes the
    /// words from the snapshot.
    pub fn edit_stating(&mut self, words: &mut String, base: BodyRevision, edit: Edit) -> Applied {
        self.edit_as(words, base, edit, true, Instant::now())
    }

    fn edit_as(
        &mut self,
        words: &mut String,
        base: BodyRevision,
        edit: Edit,
        restated: bool,
        now: Instant,
    ) -> Applied {
        let from = self.revision;
        let carried = base != self.revision;
        let first = carried
            .then(|| self.log.iter().position(|logged| logged.from == base))
            .flatten();
        let changes: Vec<Change> = first.map_or_else(Vec::new, |first| {
            self.log
                .iter()
                .skip(first)
                .flat_map(|logged| logged.changes.iter().copied())
                .collect()
        });
        let carry = |range: Range<usize>| {
            let range = changes
                .iter()
                .fold(range, |range, change| change.covering(range));
            let end = floor_boundary(words, range.end);
            floor_boundary(words, range.start).min(end)..end
        };
        let carry_selection = |selection: Selection| {
            let range = carry(selection.range());
            Selection::of(range, selection.reversed())
        };
        let (cell, link) = match &edit {
            Edit::Replace { cell, .. } => (*cell, None),
            Edit::Exact(Exact::Pick { action, cell, .. }) => (*cell, Some(*action)),
            Edit::Exact(Exact::Table(_)) => (true, None),
            Edit::Exact(Exact::Replace { .. } | Exact::SetTask { .. }) => (false, None),
        };
        let place = |selection| Placement { selection, cell };
        let (range, text, before, after, joining) = match edit {
            Edit::Replace {
                range,
                text,
                before,
                after,
                joining,
                ..
            } => {
                let range = carry(range);
                if carried {
                    let end = range.start + text.len();
                    let caret = Selection::of(end..end, false);
                    (
                        range,
                        text,
                        carry_selection(before),
                        caret,
                        Joining::AfterMove,
                    )
                } else {
                    (range, text, before, after, joining)
                }
            }
            // A press acts on the thing the DM saw, in the words the press was made in: across
            // other words (its view was behind) it is not certainly that one, so nothing
            // changes, and the view takes the words from its base (the next frame shows the
            // thing as it is).
            Edit::Exact(_) if carried => {
                return Applied {
                    revision: from,
                    from: base,
                    carried: true,
                    made: false,
                };
            }
            Edit::Exact(Exact::Table(replace) | Exact::Pick { edit: replace, .. }) => (
                replace.range,
                replace.text,
                replace.before,
                replace.after,
                Joining::Alone,
            ),
            Edit::Exact(Exact::Replace {
                range,
                text,
                before,
            }) => {
                let end = range.start + text.len();
                let caret = Selection::of(end..end, false);
                (range, text, before, caret, Joining::Alone)
            }
            Edit::Exact(Exact::SetTask { at, done }) => {
                let state = words.get(at..at + 3);
                let new = match (state, done) {
                    (Some("[ ]"), true) => "x",
                    (Some("[x]" | "[X]"), false) => " ",
                    _ => {
                        return Applied {
                            revision: from,
                            from,
                            carried,
                            made: false,
                        };
                    }
                };
                if !super::split(words, None).tasks.contains(&at) {
                    return Applied {
                        revision: from,
                        from,
                        carried,
                        made: false,
                    };
                }
                let selection = Selection::default();
                (
                    at + 1..at + 2,
                    new.to_owned(),
                    selection,
                    selection,
                    Joining::Task,
                )
            }
        };
        let Some(old) = words.get(range.clone()) else {
            return Applied {
                revision: from,
                from,
                carried,
                made: false,
            };
        };
        // The last guard: a view's words hold no `\r`; one that did has the selection after the
        // edit moved through the shorter text.
        let (new, after) = match normalise_line_endings(&text) {
            std::borrow::Cow::Borrowed(_) => (text, after),
            std::borrow::Cow::Owned(normal) => {
                let end = range.start + text.len();
                let map = |byte: NoteByte| {
                    NoteByte(if byte.0 <= range.start {
                        byte.0
                    } else if byte.0 >= end {
                        byte.0 - text.len() + normal.len()
                    } else {
                        range.start + normalised_at(&text, byte.0 - range.start)
                    })
                };
                let after = Selection {
                    anchor: map(after.anchor),
                    head: map(after.head),
                };
                (normal, after)
            }
        };
        let old = old.to_owned();
        let change = Change {
            at: range.start,
            old: old.len(),
            new: new.len(),
        };
        words.replace_range(range.clone(), &new);
        let after = clip(words, after);
        let step = match joining {
            Joining::Task => {
                self.history.close();
                Step {
                    at: range.start,
                    old,
                    new,
                    before: None,
                    after: None,
                    open: Open::Closed,
                }
            }
            joining => {
                if matches!(
                    joining,
                    Joining::AfterMove | Joining::NewThought | Joining::Alone
                ) {
                    self.history.close();
                }
                Step {
                    open: match joining {
                        Joining::Alone => Open::Closed,
                        Joining::NewThought => Open::Typing(now),
                        _ => open_of(&old, &new, now),
                    },
                    at: range.start,
                    old,
                    new,
                    before: Some(place(before)),
                    after: Some(place(after)),
                }
            }
        };
        match link {
            Some(action) => self.history.pick(step, action),
            None => self.history.record(step),
        }
        let stated = ((carried || restated) && joining != Joining::Task).then_some(place(after));
        let revision = self.logged(vec![change], stated, WriteKind::Edit);
        Applied {
            revision,
            from,
            carried: carried || restated,
            made: true,
        }
    }

    /// The app's own write: the words become `new` (line endings normalised; a selection given
    /// moves through that), one closed step of the typing history, and `after` the selection it
    /// leaves (`None`: each view keeps its place against the changes, `changes_between`). False,
    /// and nothing changes, when the words are the same.
    pub fn own(
        &mut self,
        words: &mut String,
        new: &str,
        after: Option<(Range<usize>, bool)>,
    ) -> bool {
        let after = after.map(|(range, reversed)| {
            let at = |byte: usize| normalised_at(new, byte);
            Selection::of(at(range.start)..at(range.end), reversed)
        });
        let new = normalise_line_endings(new);
        let changes = changes_between(words, &new);
        let (Some(first), Some(last)) = (changes.first(), changes.last()) else {
            return false;
        };
        // One step of the typing history over every change: from the first changed byte to
        // the last, in the old words and in the new.
        let start = first.at;
        // The bytes after the last change are the same in both words.
        let tail = new.len() - (last.at + last.new);
        let old = words[start..words.len() - tail].to_owned();
        let new_part = new[start..new.len() - tail].to_owned();
        *words = new.into_owned();
        let after = after.map(|after| Placement {
            selection: clip(words, after),
            cell: false,
        });
        self.history.close();
        self.history.record(Step {
            at: start,
            old,
            new: new_part,
            before: None,
            after,
            open: Open::Closed,
        });
        self.logged(changes, after, WriteKind::Edit);
        true
    }

    /// An act's write or words from the file: the words become `new` (line endings
    /// normalised), the typing history ends, and a fresh revision is taken whether or not the
    /// words differ, so nothing kept from before reads any more.
    /// Words from the file (a load, a reload, a discard): `reset`, and a new load. The change is
    /// logged with the load before it: the draft carries a DM's edit made on the older words
    /// through it (`edit`), so typed words are not dropped, but no view moves a selection
    /// through it (`Snapshot::since`).
    pub fn loaded(&mut self, words: &mut String, new: &str) {
        self.reset(words, new);
        self.load = LoadId::fresh();
    }

    pub fn reset(&mut self, words: &mut String, new: &str) {
        let new = normalise_line_endings(new);
        let changes = changes_between(words, &new);
        if !changes.is_empty() {
            *words = new.into_owned();
        }
        self.history = History::default();
        self.logged(changes, None, WriteKind::Edit);
    }

    /// Undo the last step: its exact bytes and the selection before it. `None` with none (or
    /// when the words no longer hold its bytes: then the history ends).
    pub fn undo(&mut self, words: &mut String) -> Option<Stepped> {
        self.step(words, true)
    }

    /// Redo the step Undo took back last: its bytes and the selection after it.
    pub fn redo(&mut self, words: &mut String) -> Option<Stepped> {
        self.step(words, false)
    }

    /// Apply a history step in the requested direction. Editing resumes a new typing group.
    pub fn step(&mut self, words: &mut String, back: bool) -> Option<Stepped> {
        let History {
            done,
            undone,
            before_pick,
        } = &mut self.history;
        let (from, to) = if back { (done, undone) } else { (undone, done) };
        let mut step = from.pop()?;
        *before_pick = None;
        let (current, restored, selection) = if back {
            (&step.new, &step.old, step.before)
        } else {
            (&step.old, &step.new, step.after)
        };
        if !holds(words, step.at, current) {
            self.history = History::default();
            return None;
        }
        let change = Change {
            at: step.at,
            old: current.len(),
            new: restored.len(),
        };
        words.replace_range(step.at..step.at + current.len(), restored);
        let placement = selection.map(|mut place| {
            place.selection = clip(words, place.selection);
            place
        });
        step.open = Open::Closed;
        to.push(step);
        let revision = self.logged(vec![change], placement, WriteKind::Step);
        Some(Stepped {
            revision,
            change,
            selection: placement.map(|p| p.selection),
        })
    }

    /// Whether the history's steps replay to `words`: each done step, undone from the last, finds
    /// its new bytes in place, and each undone step, redone from the last undone, finds its old
    /// bytes in place.
    pub fn replays(&self, words: &str) -> bool {
        let mut back = words.to_owned();
        let undo_all = self.history.done.iter().rev().all(|step| {
            let fits = holds(&back, step.at, &step.new);
            if fits {
                back.replace_range(step.at..step.at + step.new.len(), &step.old);
            }
            fits
        });
        let mut on = words.to_owned();
        let redo_all = self.history.undone.iter().rev().all(|step| {
            let fits = holds(&on, step.at, &step.old);
            if fits {
                on.replace_range(step.at..step.at + step.old.len(), &step.new);
            }
            fits
        });
        undo_all && redo_all
    }
}

/// A range of the note kept from one event to a later one (the `/` menu's place, a jump's
/// caret): made only by [`Versions::place`] for the revision it was taken at, and read back
/// ([`Versions::read`]) only while the words are that revision. So a write, a reload or another
/// note ends it, and a stale one changes nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    range: Range<usize>,
    revision: BodyRevision,
}

/// The selection `range` (caret at its start when `reversed`), clipped into `words`: the one way
/// code outside the model makes a selection of a note's bytes.
pub fn selection_in(words: &str, range: Range<usize>, reversed: bool) -> Selection {
    let clip = |at: usize| floor_boundary(words, at);
    Selection::of(clip(range.start)..clip(range.end), reversed)
}

#[cfg(test)]
mod tests;
