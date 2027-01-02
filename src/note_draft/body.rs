//! A note's words, with their revision, the log its views follow and the one typing history.
//! The words change only through these writes, and no body holds a `\r`.
use super::headings::SharedHeadings;
use crate::design::text_draft::TextDraft;
use crate::note_editor::folds::FoldOwner;
use crate::note_editor::history::{
    Applied, BodyRevision, Change, Edit, Joining, Logged, Open, Place, Placement, Snapshot, Step,
    Write, changes_between, changes_of_key,
};
use crate::note_editor::{Selection, floor_boundary, normalise_line_endings, normalised_at};
use std::ops::Range;
use std::sync::OnceLock;

const LOG: usize = 64;

#[derive(Debug)]
pub struct NoteBody {
    text: TextDraft,
    revision: BodyRevision,
    load: BodyRevision,
    log: Vec<Logged>,
    done: Vec<Step>,
    undone: Vec<Step>,
    /// The steps of Redo that the last write ended: they come back when that write is cancelled.
    ended: Vec<Step>,
    folds: FoldOwner,
    read: Read,
}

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
            ended: Vec::new(),
            folds: FoldOwner::default(),
            read: Read::default(),
        }
    }

    pub fn revision(&self) -> BodyRevision {
        self.revision
    }

    pub fn snapshot(&self) -> Snapshot {
        let snapshot = || Snapshot {
            header: 0,
            words: self.text.shared(),
            revision: self.revision,
            load: self.load,
            folds: self.folds.clone(),
            steps: self.steps() != (0, 0),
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

    pub fn mentions(&self) -> &[String] {
        self.read
            .mentions
            .get_or_init(|| splat_campaign::timeline::referenced_ids(&self.text))
    }

    pub fn steps(&self) -> (usize, usize) {
        (self.done.len(), self.undone.len())
    }

    pub fn place_now(&self, range: Range<usize>) -> Option<Place> {
        let revision = self.revision;
        (self.text.get(range.clone()).is_some()).then_some(Place { range, revision })
    }

    pub fn read(&self, place: &Place) -> Option<Range<usize>> {
        (place.revision == self.revision).then(|| place.range.clone())
    }

    fn wrote(&mut self, changes: Vec<Change>, selection: Option<Placement>, write: Write) {
        let from = std::mem::replace(&mut self.revision, BodyRevision::next());
        if self.log.len() == LOG {
            self.log.remove(0);
        }
        self.log.push(Logged {
            from,
            to: self.revision,
            changes,
            selection,
            write,
        });
        self.read = Read::default();
    }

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
        let changes = changes_at(at, &old, &new);
        self.text
            .edit(|words| words.replace_range(edit.range, &new));
        let place = |selection| {
            (edit.joining != Joining::Task).then_some(Placement {
                selection,
                cell: edit.cell,
            })
        };
        let after = place(edit.after.clipped(&self.text));
        let stated = after.filter(|_| behind || restated);
        let replaced = Change {
            at,
            old: old.len(),
            new: new.len(),
        };
        self.wrote(changes, stated, Write::Edit(replaced));
        self.record(
            Step {
                inserted: self.revision,
                result: None,
                at,
                open: Open::of(edit.joining, &old, &new),
                old,
                new,
                before: place(edit.before),
                after,
            },
            edit.joining,
        );
        Applied {
            revision: self.revision,
            carried: behind || restated,
            made: true,
            ..applied
        }
    }

    fn record(&mut self, step: Step, joining: Joining) {
        if let Joining::EndRedo(inserted) = joining {
            if self.undone.iter().any(|step| step.inserted == inserted) {
                self.undone.clear();
            }
            self.ended.clear();
            return;
        }
        let undone = std::mem::take(&mut self.undone);
        let ended = std::mem::replace(&mut self.ended, undone);
        let undoes =
            |last: &Step| last.at == step.at && last.old == step.new && last.new == step.old;
        match joining {
            Joining::Cancel if self.done.last().is_some_and(undoes) => {
                self.done.pop();
                self.undone = ended;
            }
            // The link is not in the words, so only Redo can bring it back.
            Joining::UndoFile if step.old == step.new => {}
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

    pub fn own<R>(&mut self, write: impl FnOnce(&mut TextDraft) -> R) -> R {
        let mut words = TextDraft::new(self.text.as_str());
        let result = write(&mut words);
        self.own_words(words.into_string(), None);
        result
    }

    pub fn own_words(
        &mut self,
        words: impl Into<String>,
        after: Option<(Range<usize>, bool)>,
    ) -> bool {
        let words = words.into();
        let new = normalise_line_endings(&words).into_owned();
        let changes = changes_between(&self.text, &new);
        let (Some(first), Some(last)) = (changes.first(), changes.last()) else {
            return false;
        };
        let start = first.at;
        let tail = new.len() - (last.at + last.new);
        let after = after.map(|(range, reversed)| Placement {
            selection: Selection::of(range, reversed).map(|at| normalised_at(&words, at)),
            cell: false,
        });
        self.wrote(changes, after, Write::Rewrite);
        let step = Step {
            inserted: self.revision,
            result: None,
            at: start,
            old: self.text[start..self.text.len() - tail].to_owned(),
            new: new[start..new.len() - tail].to_owned(),
            before: None,
            after,
            open: Open::Closed,
        };
        let _ = self.text.replace(new);
        self.record(step, Joining::Alone);
        true
    }

    pub fn act(&mut self, words: &str) {
        let new = normalise_line_endings(words);
        let changes = changes_between(&self.text, &new);
        let _ = self.text.replace(new);
        self.done.clear();
        self.undone.clear();
        self.wrote(changes, None, Write::Rewrite);
    }

    pub fn loaded(&mut self, words: &str) {
        self.act(words);
        self.load = self.revision;
    }

    /// The same insertion has a result outside the editor. A later edit, even
    /// one with identical words, owns a separate step.
    pub fn attach_result(&mut self, order: crate::design::ResultOrder) {
        if let Some(last) = self.done.last_mut() {
            last.result = Some(order);
        }
    }

    /// A host can check a paired action before the editor restores its text.
    pub fn redo_result(&self) -> Option<crate::design::ResultOrder> {
        self.undone.last()?.result
    }

    pub fn step(&mut self, back: bool) -> bool {
        self.step_with_result(back, |_| {})
    }

    pub fn step_with_result(
        &mut self,
        back: bool,
        paired: impl FnOnce(crate::design::ResultOrder),
    ) -> bool {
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
        let changes = changes_at(step.at, now, then);
        self.text
            .edit(|words| words.replace_range(step.at..step.at + now.len(), then));
        let place = place.map(|place| Placement {
            selection: place.selection.clipped(&self.text),
            ..place
        });
        if let Some(result) = step.result {
            paired(result);
        }
        let replaced = Change {
            at: step.at,
            old: now.len(),
            new: then.len(),
        };
        let write = if back {
            Write::Undo(step.inserted, replaced)
        } else {
            Write::Redo(step.inserted, replaced)
        };
        to.push(step);
        self.wrote(changes, place, write);
        true
    }
}

/// What an edit changes, for the carets of the other views: only the words that differ.
fn changes_at(at: usize, old: &str, new: &str) -> Vec<Change> {
    if old == new {
        let (old, new) = (old.len(), new.len());
        return vec![Change { at, old, new }];
    }
    let mut changes = changes_of_key(old, new);
    changes.iter_mut().for_each(|change| change.at += at);
    changes
}

/// A copy is another document at the same revision, with the same history and its own folds.
impl Clone for NoteBody {
    fn clone(&self) -> Self {
        Self {
            text: self.text.clone(),
            log: self.log.clone(),
            done: self.done.clone(),
            undone: self.undone.clone(),
            ended: self.ended.clone(),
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

    #[test]
    fn typing_on_older_words_takes_no_other_word() {
        // Past the log's reach the typed words go in beside the others.
        for (writes, now) in [(1, "Ash 0. One six."), (65, "Ash six64. One two.")] {
            let mut body = NoteBody::new("One two.");
            let old = body.revision();
            for write in 0..writes {
                body.act(&format!("Ash {write}. One two."));
            }
            let caret = Selection::of(7..7, false);
            body.edit(old, Edit::alone(4..7, "six".into(), caret, caret));
            assert_eq!(body.as_str(), now);
        }
        // The caret of the app's own words stands after the same word with `\r\n` lines.
        let mut body = NoteBody::new("");
        body.own_words("One\r\ntwo", Some((5..8, false)));
        let caret = body.log[0].selection.unwrap().selection;
        assert_eq!(&body.text[caret.range()], "two");
    }
}
