//! Heading folds: the sections of a note a view hides. Nothing here is saved. A fold opens when
//! its words change, so no path hides words other than the ones the DM folded.
use super::history::{BodyRevision, Change, Snapshot, path};
use crate::design::memo::{Revised, Revision};
use crate::note_draft::headings::Headings;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};

/// One folded section, in bytes of the words the folds are of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fold {
    /// The heading's line or lines, without the last line ending.
    pub line: Range<usize>,
    /// The words under the heading, to the end of its section.
    pub body: Range<usize>,
}

impl Fold {
    fn of(headings: &Headings<'_>, at: usize) -> Self {
        let lines = &headings.as_slice()[at].lines;
        let ending = headings.body()[lines.clone()].ends_with('\n');
        Self {
            line: lines.start..lines.end - usize::from(ending),
            body: lines.end..headings.section_end(at).max(lines.end),
        }
    }

    /// Move with a change outside the section. A change that touches it opens it.
    fn follow(&mut self, change: Change) -> bool {
        if change.at + change.old < self.line.start {
            for range in [&mut self.line, &mut self.body] {
                *range = change.covering(range.clone());
            }
            return true;
        }
        change.at > self.body.end
    }

    /// Whether a selection of `range` reaches into the hidden words. `len`: the note's length.
    pub fn holds(&self, range: Range<usize>, len: usize) -> bool {
        let hides = |at| self.body.contains(&at) || (at == self.body.end && at == len);
        (range.start < self.body.end && self.body.start < range.end)
            || hides(range.start)
            || hides(range.end)
    }

    fn drawn_in(&self, window: &Range<usize>) -> bool {
        window.start <= self.line.start && self.line.end <= window.end
    }
}

/// The folded sections of one note, in the words' order.
#[derive(Clone, Debug, Default)]
pub struct NoteFolds {
    folds: Vec<Fold>,
    /// The words the folds are of.
    of: Option<(BodyRevision, Arc<str>)>,
    revision: u64,
}

impl NoteFolds {
    /// Moves with each change of the folds.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The words' revision the folds are of.
    pub fn at(&self) -> Option<BodyRevision> {
        Some(self.of.as_ref()?.0)
    }

    pub fn folds(&self) -> &[Fold] {
        &self.folds
    }

    pub fn is_folded(&self, line: usize) -> bool {
        self.folds.iter().any(|fold| fold.line.start == line)
    }

    fn retain(&mut self, keep: impl FnMut(&mut Fold) -> bool) -> bool {
        let before = self.folds.len();
        self.folds.retain_mut(keep);
        let opened = self.folds.len() != before;
        self.revision += u64::from(opened);
        opened
    }

    /// Follow the note to `now`. No heading is read while no fold exists.
    pub fn follow(&mut self, now: &Snapshot) {
        if self.at() == Some(now.revision) {
            return;
        }
        let Some((at, old)) = self.of.replace((now.revision, now.words.clone())) else {
            return;
        };
        if self.folds.is_empty() {
            return;
        }
        let headings = now.headings();
        if let Some(way) = path(now, at, None) {
            self.retain(|fold| {
                way.iter().all(|(change, _)| fold.follow(*change))
                    && headings
                        .starting_at(fold.line.start)
                        .is_some_and(|at| Fold::of(&headings, at) == *fold)
            });
            return;
        }
        // Other words from the file: a section with the same words stays folded.
        let mut sections: HashMap<&str, Fold> = (0..headings.as_slice().len())
            .map(|at| Fold::of(&headings, at))
            .map(|fold| (&now.words[fold.line.start..fold.body.end], fold))
            .collect();
        self.retain(|fold| {
            let found = sections.remove(&old[fold.line.start..fold.body.end]);
            found.map(|found| *fold = found).is_some()
        });
        self.folds.sort_by_key(|fold| fold.line.start);
    }

    /// Fold the section whose heading starts at byte `line` of `now`. False when the folds are
    /// of other words, or when the section has no words.
    pub fn fold(&mut self, now: &Snapshot, line: usize) -> bool {
        let headings = now.headings();
        let Some(at) = headings.starting_at(line) else {
            return false;
        };
        let fold = Fold::of(&headings, at);
        if self.at() != Some(now.revision)
            || now.words[fold.body.clone()].trim().is_empty()
            || self.is_folded(line)
        {
            return false;
        }
        let place = self.folds.partition_point(|old| old.line.start < line);
        self.folds.insert(place, fold);
        self.revision += 1;
        true
    }

    /// Open the section whose heading starts at byte `line`.
    pub fn open(&mut self, line: usize) -> bool {
        self.retain(|fold| fold.line.start != line)
    }

    /// The outermost folds whose headings a view of `window` draws, but none that holds `reveal`.
    /// A view never hides words it gives no way to open.
    pub fn hidden_except(&self, window: &Range<usize>, reveal: Option<usize>) -> Vec<&Fold> {
        let mut until = 0;
        let hides = |fold: &&Fold| {
            let hides = fold.line.start >= until
                && fold.drawn_in(window)
                && reveal.is_none_or(|at| !fold.body.contains(&at));
            if hides {
                until = fold.body.end;
            }
            hides
        };
        self.folds.iter().filter(hides).collect()
    }

    /// Open each fold drawn in `window` that a selection of `range` reaches.
    pub fn open_at(&mut self, range: Range<usize>, len: usize, window: &Range<usize>) -> bool {
        self.retain(|fold| !(fold.drawn_in(window) && fold.holds(range.clone(), len)))
    }

    /// Open each fold drawn in `window` that holds one of `points`.
    pub fn open_points(
        &mut self,
        mut points: Vec<usize>,
        len: usize,
        window: &Range<usize>,
    ) -> bool {
        points.sort_unstable();
        self.retain(|fold| {
            let first = points.partition_point(|at| *at < fold.body.start);
            let held = points.get(first).is_some_and(|&at| fold.holds(at..at, len));
            !(held && fold.drawn_in(window))
        })
    }
}

/// The folds of one view of a note. Clones are the same owner.
#[derive(Clone, Debug)]
pub struct FoldOwner {
    scope: Revision,
    folds: Arc<Mutex<NoteFolds>>,
}

impl Default for FoldOwner {
    fn default() -> Self {
        Self {
            scope: Revised::new(()).revision(),
            folds: Arc::default(),
        }
    }
}

impl FoldOwner {
    /// The same through edits and reloads of one note.
    pub fn scope(&self) -> Revision {
        self.scope
    }

    pub fn read<R>(&self, read: impl FnOnce(&NoteFolds) -> R) -> R {
        read(&self.folds.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn update<R>(&self, update: impl FnOnce(&mut NoteFolds) -> R) -> R {
        update(&mut self.folds.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::note_draft::NoteBody;

    #[test]
    fn a_fold_stays_with_its_words_and_opens_when_they_change() {
        let note = "Intro.\n\n## Clues\n\nA ford.\n\n### Detail\n\nRopes.\n\n## End\n\nDusk.\n";
        let clues = |words: &str| words.find("## Clues").unwrap();
        let folded = |after: &dyn Fn(&mut NoteBody)| {
            let mut body = NoteBody::new(note);
            let mut folds = NoteFolds::default();
            folds.follow(&body.snapshot());
            assert!(folds.fold(&body.snapshot(), clues(note)));
            assert!(!folds.fold(&body.snapshot(), clues(note)), "folded already");
            after(&mut body);
            folds.follow(&body.snapshot());
            let words = body.to_string();
            let lines = folds.folds().iter().map(|fold| &words[fold.line.clone()]);
            assert!(lines.clone().all(|line| line == "## Clues"));
            lines.count() == 1
        };
        for (old, new, stays) in [
            ("Intro.", "Intro, longer.", true),
            ("Dusk.", "Dawn.", true),
            ("A ford.", "A ford, cut.", false),
            ("## Clues", "## Leads", false),
            ("Intro.", "```\nIntro.", false),
            ("## End", "### End", false),
        ] {
            let new = note.replace(old, new);
            assert_eq!(folded(&|body| body.act(&new)), stays, "act: {new}");
            assert_eq!(folded(&|body| body.loaded(&new)), stays, "file: {new}");
        }
    }

    #[test]
    fn a_view_hides_the_outermost_fold_and_opens_what_a_selection_reaches() {
        let note = "# A\n\none\n\n## B\n\ntwo\n\n# C\n\nthree\n";
        let now = NoteBody::new(note).snapshot();
        let at = |words: &str| note.find(words).unwrap();
        let mut folds = NoteFolds::default();
        folds.follow(&now);
        assert!(folds.fold(&now, at("## B")) && folds.fold(&now, at("# A")));
        let all = 0..note.len();
        let hidden = |folds: &NoteFolds, window: &Range<usize>, reveal| {
            let hidden = folds.hidden_except(window, reveal).into_iter();
            hidden.map(|fold| fold.line.start).collect::<Vec<_>>()
        };
        assert_eq!(hidden(&folds, &all, None), [0]);
        assert_eq!(hidden(&folds, &all, Some(at("one"))), [at("## B")]);
        assert_eq!(hidden(&folds, &(4..note.len()), None), [at("## B")]);
        assert!(!folds.open_at(3..3, note.len(), &all), "the heading's end");
        assert!(folds.open_points(vec![at("one")], note.len(), &all));
        assert_eq!(hidden(&folds, &all, None), [at("## B")]);
        assert!(folds.open_at(at("two")..at("two"), note.len(), &all));
        assert!(folds.folds().is_empty());
    }
}
