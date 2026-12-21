//! A note's words, with their revision, the log its views follow and the one typing history.
//! The words change only through these writes, and no body holds a `\r`.
use super::headings::SharedHeadings;
use crate::design::text_draft::TextDraft;
use crate::note_editor::folds::FoldOwner;
use crate::note_editor::history::{
    Applied, BodyRevision, Change, Edit, Joining, Logged, Open, Place, Placement, Snapshot, Step,
    changes_between,
};
use crate::note_editor::{Selection, floor_boundary, normalise_line_endings};
use std::ops::Range;
use std::sync::OnceLock;

/// How many writes the log keeps: a view further behind takes the words whole.
const LOG: usize = 64;

#[derive(Debug)]
pub struct NoteBody {
    text: TextDraft,
    revision: BodyRevision,
    load: BodyRevision,
    log: Vec<Logged>,
    done: Vec<Step>,
    undone: Vec<Step>,
    folds: FoldOwner,
    read: Read,
}

/// What this revision's words were read for.
#[derive(Clone, Debug, Default)]
struct Read {
    snapshot: OnceLock<Snapshot>,
    mentions: OnceLock<Vec<String>>,
    counted: OnceLock<usize>,
}

impl Default for NoteBody {
    fn default() -> Self {
        Self::new("")
    }
}

impl NoteBody {
    pub fn new(text: &str) -> Self {
        let revision = BodyRevision::next();
        Self {
            text: TextDraft::new(normalise_line_endings(text)),
            revision,
            load: revision,
            log: Vec::new(),
            done: Vec::new(),
            undone: Vec::new(),
            folds: FoldOwner::default(),
            read: Read::default(),
        }
    }

    pub fn revision(&self) -> BodyRevision {
        self.revision
    }

    pub fn snapshot(&self) -> Snapshot {
        let snapshot = || Snapshot {
            words: self.text.shared(),
            revision: self.revision,
            load: self.load,
            folds: self.folds.clone(),
            log: self.log.clone().into(),
            headings: Default::default(),
        };
        self.read.snapshot.get_or_init(snapshot).clone()
    }

    pub fn headings(&self) -> SharedHeadings {
        self.snapshot().headings()
    }

    pub fn word_count(&self) -> usize {
        *self.read.counted.get_or_init(|| word_count(&self.text))
    }

    /// The Timeline event ids the words link to.
    pub fn mentions(&self) -> &[String] {
        self.read
            .mentions
            .get_or_init(|| splat_campaign::timeline::referenced_ids(&self.text))
    }

    /// How many steps Undo and Redo can take.
    pub fn steps(&self) -> (usize, usize) {
        (self.done.len(), self.undone.len())
    }

    /// `range` of the words at revision `at`, kept for a later event.
    pub fn place(&self, at: BodyRevision, range: Range<usize>) -> Option<Place> {
        (at == self.revision && self.text.get(range.clone()).is_some()).then_some(Place {
            range,
            revision: at,
        })
    }

    pub fn place_now(&self, range: Range<usize>) -> Option<Place> {
        self.place(self.revision, range)
    }

    pub fn read(&self, place: &Place) -> Option<Range<usize>> {
        (place.revision == self.revision).then(|| place.range.clone())
    }

    fn wrote(&mut self, changes: Vec<Change>, selection: Option<Placement>, step: bool) {
        let from = std::mem::replace(&mut self.revision, BodyRevision::next());
        if self.log.len() == LOG {
            self.log.remove(0);
        }
        self.log.push(Logged {
            from,
            to: self.revision,
            changes,
            selection,
            step,
            load: false,
        });
        self.read = Read::default();
    }

    /// The DM's edit from a view whose words are revision `base`. An edit from older words is
    /// carried to its place now.
    pub fn edit(&mut self, base: BodyRevision, edit: Edit) -> Applied {
        self.edit_as(base, edit, false)
    }

    /// `edit`, for an edit the page changed before it records it: the view takes the words and
    /// the selection from the snapshot.
    pub fn edit_stating(&mut self, base: BodyRevision, edit: Edit) -> Applied {
        self.edit_as(base, edit, true)
    }

    fn edit_as(&mut self, base: BodyRevision, mut edit: Edit, restated: bool) -> Applied {
        let from = self.revision;
        let behind = base != from;
        let mut applied = Applied {
            revision: from,
            from,
            carried: behind,
            made: false,
        };
        if behind && edit.exact {
            applied.from = base;
            return applied;
        }
        if behind {
            // An edit from words the log no longer holds takes no word away.
            let since = self.log.iter().position(|logged| logged.from == base);
            let range = match since {
                Some(first) => (self.log[first..].iter().flat_map(|logged| &logged.changes))
                    .fold(edit.range, |range, change| change.covering(range)),
                None => edit.range.start..edit.range.start,
            };
            let end = floor_boundary(&self.text, range.end);
            edit.range = floor_boundary(&self.text, range.start).min(end)..end;
            edit.before = Selection::of(edit.range.clone(), false);
            edit.joining = Joining::AfterMove;
        }
        let at = edit.range.start;
        let new = normalise_line_endings(&edit.text).into_owned();
        if behind || new.len() != edit.text.len() {
            edit.after = Selection::of(at + new.len()..at + new.len(), false);
        }
        let Some(old) = self.text.get(edit.range.clone()).map(str::to_owned) else {
            return applied;
        };
        if edit.joining == Joining::Task && old == new {
            return applied;
        }
        let change = Change {
            at,
            old: old.len(),
            new: new.len(),
        };
        self.text
            .edit(|words| words.replace_range(edit.range, &new));
        let place = |selection| {
            (edit.joining != Joining::Task).then_some(Placement {
                selection,
                cell: edit.cell,
            })
        };
        let after = place(edit.after.clipped(&self.text));
        self.record(
            Step {
                at,
                open: Open::of(edit.joining, &old, &new),
                old,
                new,
                before: place(edit.before),
                after,
            },
            edit.joining,
        );
        let stated = after.filter(|_| behind || restated);
        self.wrote(vec![change], stated, false);
        Applied {
            revision: self.revision,
            carried: behind || restated,
            made: true,
            ..applied
        }
    }

    fn record(&mut self, step: Step, joining: Joining) {
        self.undone.clear();
        let undoes =
            |last: &Step| last.at == step.at && last.old == step.new && last.new == step.old;
        match joining {
            Joining::Cancel if self.done.last().is_some_and(undoes) => {
                self.done.pop();
            }
            Joining::Cancel | Joining::UndoFile => self.done.clear(),
            _ => {
                if let Some(last) = self.done.last_mut() {
                    if joining == Joining::Continues && last.join(&step) {
                        return;
                    }
                    last.open = Open::Closed;
                }
                self.done.push(step);
            }
        }
    }

    /// The app's own write: one step of the typing history.
    pub fn own<R>(&mut self, write: impl FnOnce(&mut TextDraft) -> R) -> R {
        let mut words = TextDraft::new(self.text.as_str());
        let result = write(&mut words);
        self.own_words(words.into_string(), None);
        result
    }

    /// The app's own write of the whole words, `after` the selection it leaves. False when the
    /// words are the same.
    pub fn own_words(
        &mut self,
        words: impl Into<String>,
        after: Option<(Range<usize>, bool)>,
    ) -> bool {
        let new = normalise_line_endings(&words.into()).into_owned();
        let changes = changes_between(&self.text, &new);
        let (Some(first), Some(last)) = (changes.first(), changes.last()) else {
            return false;
        };
        let start = first.at;
        let tail = new.len() - (last.at + last.new);
        let after = after.map(|(range, reversed)| Placement {
            selection: Selection::of(range, reversed).clipped(&new),
            cell: false,
        });
        let step = Step {
            at: start,
            old: self.text[start..self.text.len() - tail].to_owned(),
            new: new[start..new.len() - tail].to_owned(),
            before: None,
            after,
            open: Open::Closed,
        };
        let _ = self.text.replace(new);
        self.record(step, Joining::Alone);
        self.wrote(changes, after, false);
        true
    }

    /// An act's write, or its Undo's: the typing history ends.
    pub fn act(&mut self, words: &str) {
        let new = normalise_line_endings(words);
        let changes = changes_between(&self.text, &new);
        let _ = self.text.replace(new);
        self.done.clear();
        self.undone.clear();
        self.wrote(changes, None, false);
    }

    /// Words from the file: the typing history ends, and each view takes the words whole.
    pub fn loaded(&mut self, words: &str) {
        self.act(words);
        self.load = self.revision;
        if let Some(logged) = self.log.last_mut() {
            logged.load = true;
        }
    }

    /// Undo (`back`) or Redo one step. False when there is none.
    pub fn step(&mut self, back: bool) -> bool {
        let (from, to) = if back {
            (&mut self.done, &mut self.undone)
        } else {
            (&mut self.undone, &mut self.done)
        };
        let Some(mut step) = from.pop() else {
            return false;
        };
        step.open = Open::Closed;
        let (now, then, place) = if back {
            (&step.new, &step.old, step.before)
        } else {
            (&step.old, &step.new, step.after)
        };
        let change = Change {
            at: step.at,
            old: now.len(),
            new: then.len(),
        };
        self.text
            .edit(|words| words.replace_range(change.at..change.at + change.old, then));
        let place = place.map(|place| Placement {
            selection: place.selection.clipped(&self.text),
            ..place
        });
        to.push(step);
        self.wrote(vec![change], place, true);
        true
    }

    pub fn into_string(self) -> String {
        self.text.into_string()
    }
}

/// A copy is another document at the same revision, with the same history and its own folds.
impl Clone for NoteBody {
    fn clone(&self) -> Self {
        Self {
            text: self.text.clone(),
            log: self.log.clone(),
            done: self.done.clone(),
            undone: self.undone.clone(),
            folds: FoldOwner::default(),
            read: Read {
                snapshot: OnceLock::new(),
                ..self.read.clone()
            },
            ..*self
        }
    }
}

impl std::ops::Deref for NoteBody {
    type Target = TextDraft;
    fn deref(&self) -> &TextDraft {
        &self.text
    }
}

/// How many words `body` shows: marks are no words, and a link counts its label.
pub fn word_count(body: &str) -> usize {
    use pulldown_cmark::{Event, Tag, TagEnd};
    let mut shown = String::new();
    for (event, _) in crate::note_editor::parse(body) {
        match event {
            Event::Text(text) | Event::Code(text) => shown.push_str(&text),
            Event::Start(Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. })
            | Event::End(
                TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link,
            ) => {}
            _ => shown.push(' '),
        }
    }
    shown.split_whitespace().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_counts_the_words_it_shows() {
        for (body, words) in [
            ("", 0),
            ("# The Ford\n\nThe **bold** word.", 5),
            ("**half**way and [the gate](https://gate.example)", 4),
            ("- one\n- two\n\n| a | b |\n| - | - |\n| c | d |", 6),
            ("Café 東京 🐉", 3),
        ] {
            assert_eq!(word_count(body), words, "{body}");
        }
    }
}
