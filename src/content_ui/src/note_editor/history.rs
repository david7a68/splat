//! One note's words over time: revisions, the changes between them, the DM's edits and the steps of Undo.
use super::{Selection, common, folds::FoldOwner};
use crate::note_draft::headings::{self, SharedHeadings};
use std::cell::Cell;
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

/// The words, or the lines, each with the filler after it: a space or a blank line alone is the
/// same as any other.
fn parts(text: &str, filler: fn(char) -> bool) -> Vec<&str> {
    let (mut before, mut start) = (false, 0);
    let starts = text.char_indices().filter(|(_, c)| {
        let now = filler(*c);
        std::mem::replace(&mut before, now) && !now
    });
    let ends = starts.map(|(at, _)| at).chain([text.len()]);
    ends.map(|end| &text[std::mem::replace(&mut start, end)..end])
        .collect()
}

/// The ranges where two texts differ, by their parts.
fn hunks(old: &str, new: &str, filler: fn(char) -> bool) -> Vec<[Range<usize>; 2]> {
    fn cut(part: &str, filler: fn(char) -> bool) -> (&str, &str) {
        part.split_at(part.trim_end_matches(filler).len())
    }
    let (a, b) = (parts(old, filler), parts(new, filler));
    let keys = [&a, &b].map(|parts| {
        let keys = parts.iter().map(|part| cut(part, filler).0);
        keys.collect::<Vec<_>>()
    });
    let deadline = Some(Instant::now() + Duration::from_millis(100));
    let myers = similar::Algorithm::Myers;
    let ops = similar::capture_diff_slices_deadline(myers, &keys[0], &keys[1], deadline);
    let (mut was, mut now) = (0..0, 0..0);
    let mut hunks: Vec<[Range<usize>; 2]> = Vec::new();
    let mut step = |old: &str, new: &str| {
        was = was.end..was.end + old.len();
        now = now.end..now.end + new.len();
        match hunks.last_mut() {
            _ if old == new => {}
            Some([before, after]) if before.end == was.start && after.end == now.start => {
                (before.end, after.end) = (was.end, now.end);
            }
            _ => hunks.push([was.clone(), now.clone()]),
        }
    };
    for op in ops {
        let (old, new) = (&a[op.old_range()], &b[op.new_range()]);
        if op.tag() == similar::DiffTag::Equal {
            for (old, new) in old.iter().zip(new) {
                // The same words stay, also with another filler after them.
                let ((word, old), (_, new)) = (cut(old, filler), cut(new, filler));
                step(word, word);
                step(old, new);
            }
        } else {
            step(&old.concat(), &new.concat());
        }
    }
    hunks
}

/// The changed words of the changed lines.
pub fn changes_between(old: &str, new: &str) -> Vec<Change> {
    let mut changes = Vec::new();
    for [was, now] in hunks(old, new, |c| c == '\n') {
        let (old, new) = (&old[was], &new[now.clone()]);
        for [was, to] in hunks(old, new, |c| !c.is_alphanumeric()) {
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

/// The same for a key. The letters that are equal from the start and from the end stay, so there only
/// what stands between two letters can change. The words in the middle are compared.
pub fn changes_of_key(old: &str, new: &str) -> Vec<Change> {
    let letter = |c: char| c != '>' && !c.is_whitespace();
    let [mut a, mut b] = [old, new].map(|text| text.match_indices(letter).collect::<Vec<_>>());
    let alike = |(a, b): &(&(usize, &str), &(usize, &str))| a.1 == b.1;
    let first = a.iter().zip(&b).take_while(alike).count();
    let rest = a[first..].iter().rev().zip(b[first..].iter().rev());
    let last = rest.take_while(alike).count();
    a.drain(first..a.len() - last);
    b.drain(first..b.len() - last);
    a.push((old.len(), ""));
    b.push((new.len(), ""));

    let (mut changes, mut was, mut now) = (Vec::new(), 0, 0);
    for ((old_at, kept), (new_at, _)) in a.into_iter().zip(b) {
        let (gone, put) = (&old[was..old_at], &new[now..new_at]);
        if gone.contains(letter) && put.contains(letter) {
            let words = changes_between(gone, put).into_iter();
            changes.extend(words.map(|change| Change {
                at: now + change.at,
                ..change
            }));
        } else if gone != put {
            let (prefix, suffix) = common(gone, put);
            // A caret before a letter stays there, also when something only goes in before it.
            let prefix = if prefix < gone.len() { prefix } else { 0 };
            changes.push(Change {
                at: now + prefix,
                old: gone.len() - prefix - suffix,
                new: put.len() - prefix - suffix,
            });
        }
        (was, now) = (old_at + kept.len(), new_at + kept.len());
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
    pub write: Write,
}

/// Carets follow the differences in the words. An insertion must instead follow
/// the whole range replaced, even when some or all of its bytes came back.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Write {
    Edit(Change),
    Undo(BodyRevision, Change),
    Redo(BodyRevision, Change),
    /// A new text with no record of which bytes the writer replaced.
    Rewrite,
}

#[derive(Clone, Copy)]
enum LinkPlace {
    InNote(usize),
    TakenBack(usize),
    /// The DM explicitly restored the link. A file action must leave it in place.
    Restored(usize),
}

/// A file addition can be undone from its editor or from the World page.
/// Both follow the same insertion, also for one embed in a batch.
pub struct InsertedLink {
    inserted: BodyRevision,
    place: Cell<(BodyRevision, LinkPlace)>,
    pub link: String,
    pub replaced: String,
}

impl InsertedLink {
    pub fn new(base: BodyRevision, start: usize, link: String, replaced: String) -> Self {
        Self {
            inserted: base,
            place: Cell::new((base, LinkPlace::InNote(start))),
            link,
            replaced,
        }
    }

    pub fn base(&self) -> BodyRevision {
        self.place.get().0
    }

    pub fn restored(&self) -> bool {
        matches!(self.place.get().1, LinkPlace::Restored(_))
    }

    pub fn range(&self) -> Option<Range<usize>> {
        match self.place.get().1 {
            LinkPlace::InNote(start) | LinkPlace::Restored(start) => {
                Some(start..start + self.link.len())
            }
            LinkPlace::TakenBack(_) => None,
        }
    }

    /// World has removed the file and replaced this exact span on disk.
    pub fn removal(&self) -> Option<Edit> {
        let range = self.range()?;
        let before = Selection::of(range.clone(), false);
        let after = Selection::caret(range.start + self.replaced.len());
        Some(Edit {
            joining: Joining::UndoFile,
            ..Edit::exact(range, self.replaced.clone(), before, after)
        })
    }

    /// Undo already took the link out. Removing its file ends only a Redo
    /// history that can still restore this insertion.
    pub fn end_redo(&self) -> Edit {
        let start = Selection::caret(0);
        Edit {
            joining: Joining::EndRedo(self.inserted),
            ..Edit::exact(0..0, String::new(), start, start)
        }
    }

    /// Only the very step that took the link out can put it back. Replay
    /// every write, including those made while the editor was out of view.
    pub fn follow(&self, now: &Snapshot) -> bool {
        use LinkPlace::{InNote, Restored, TakenBack};
        let (base, mut place) = self.place.get();
        let Some(writes) = now.since(base) else {
            return false;
        };
        for logged in writes {
            place = match (place, logged.write) {
                (InNote(start) | Restored(start), Write::Undo(id, _)) if id == self.inserted => {
                    TakenBack(start)
                }
                (TakenBack(start), Write::Redo(id, _)) if id == self.inserted => Restored(start),
                (_, Write::Rewrite) => return false,
                (TakenBack(_), _) => place,
                (
                    InNote(start) | Restored(start),
                    Write::Edit(edit) | Write::Undo(_, edit) | Write::Redo(_, edit),
                ) => {
                    let kept = edit.covering(start..start + self.link.len());
                    if kept.is_empty() {
                        return false;
                    }
                    if matches!(place, Restored(_)) {
                        Restored(kept.start)
                    } else {
                        InNote(kept.start)
                    }
                }
            };
        }
        if let InNote(start) | Restored(start) = place
            && now.words.get(start..start + self.link.len()) != Some(self.link.as_str())
        {
            return false;
        }
        self.place.set((now.revision, place));
        true
    }
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub words: Arc<str>,
    /// The words before it are in the page's own header.
    pub header: usize,
    pub revision: BodyRevision,
    pub load: BodyRevision,
    pub folds: FoldOwner,
    /// The draft has an edit for Undo or for Redo.
    pub steps: bool,
    pub(crate) log: Arc<[Logged]>,
    pub(crate) headings: Arc<OnceLock<SharedHeadings>>,
}

impl Snapshot {
    pub fn headings(&self) -> SharedHeadings {
        self.headings
            .get_or_init(|| headings::shared(&self.words))
            .clone()
    }

    fn since(&self, at: BodyRevision) -> Option<&[Logged]> {
        if at == self.revision {
            return Some(&[]);
        }
        let first = self.log.iter().position(|logged| logged.from == at)?;
        Some(&self.log[first..])
    }
}

/// The changes from revision `at`, each with the selection it states. `None` when the log does
/// not reach back. A view takes the selection of a step of Undo only when it `asked` for it.
pub fn path(
    snapshot: &Snapshot,
    at: BodyRevision,
    asked: Option<BodyRevision>,
) -> Option<Vec<(Change, Option<Placement>)>> {
    let mut path = Vec::new();
    for logged in snapshot.since(at)? {
        path.extend(logged.changes.iter().map(|change| (*change, None)));
        if !logged.changes.is_empty()
            && (!matches!(logged.write, Write::Undo(..) | Write::Redo(..))
                || asked == Some(logged.to))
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
    /// The file behind an already undone insertion was removed.
    EndRedo(BodyRevision),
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

    pub fn exact(range: Range<usize>, text: String, before: Selection, after: Selection) -> Self {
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
        if self.joining == Joining::NewThought {
            // Blank lines and marks can come with the first letter.
            let text = self.text.trim_end_matches('\n');
            let last = text.char_indices().next_back();
            return last.map(|(at, _)| &text[at..]);
        }
        (!self.exact && self.range.is_empty() && !self.text.is_empty()).then_some(&self.text)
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
    /// Revision produced by the original edit, unchanged through Undo and Redo.
    pub inserted: BodyRevision,
    pub result: Option<crate::design::ResultOrder>,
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
        let typed =
            matches!(joining, Joining::Continues | Joining::AfterMove) && !new.contains('\n');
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
const JOINED_BYTES: usize = 128;

impl Step {
    pub fn join(&mut self, next: &Self) -> bool {
        if self.after != next.before {
            return false;
        }
        // The mark that closes a style moves on with the words typed in it.
        let typed = next.at.checked_sub(self.at).filter(|&at| {
            let rest = self.new.get(at..);
            rest.is_some_and(|rest| rest.starts_with(&next.old))
        });
        match (self.open, next.open) {
            (Open::Typing(last), Open::Typing(now))
                if let Some(at) = typed
                    && now.duration_since(last) < TYPING_PAUSE
                    && self.new.len() + next.new.len() <= JOINED_BYTES
                    && (self.new.len() < WORD_BREAK_BYTES
                        || !next.new.starts_with(char::is_whitespace)) =>
            {
                self.new.replace_range(at..at + next.old.len(), &next.new);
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
