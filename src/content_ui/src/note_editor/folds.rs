//! Heading folds: the sections of a note the DM folded away while the note is open.
//! Each view tracks its own folds against the same draft's words and change log.
//! Nothing here is saved.
//!
//! A fold has one resolved form: its heading's line and the words under it, in bytes of the
//! words at the owner's revision (`Fold`). After each change of the words the owner moves each
//! fold through the draft's log, opens the ones a change touches, and then checks each one
//! against the draft's headings of the new words (`Snapshot::headings`) at its moved place: the
//! same heading line and the same end of its section, else it opens. Every reader takes these
//! ranges; none looks a section up again by its words. A fold is found again by its heading's
//! words only when the words come whole (an outside change, a reload), and then holds only with
//! the bytes it hid. So no path hides words that changed, or other words than the DM folded.
use super::history::{BodyRevision, Change, Snapshot};
use crate::design::memo::{Revised, Revision};
use crate::note_draft::headings::Headings;
use std::collections::HashMap;
use std::hash::{Hash as _, Hasher as _};
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};

fn hash_of(words: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    words.hash(&mut hasher);
    hasher.finish()
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many times an owner checked a fold against the headings on this thread (`follow`): a
/// test of the cost reads it.
#[cfg(any(test, feature = "test-support"))]
pub fn folds_checked() -> usize {
    CHECKS.with(std::cell::Cell::get)
}

/// A heading of `headings` (the heading at `at` of `Headings::as_slice`) as a fold takes it:
/// its line or lines, without the line ending of the last, and the words under it.
fn section(headings: &Headings, words: &str, at: usize) -> (Range<usize>, Range<usize>) {
    let lines = headings.as_slice()[at].lines.clone();
    let line_end = if words[..lines.end].ends_with('\n') {
        lines.end - 1
    } else {
        lines.end
    };
    let body = lines.end..headings.section_end(at).max(lines.end);
    (lines.start..line_end, body)
}

/// The key a fold is found by when the words come whole: the hash of its heading's line as
/// written, and how many headings before it have the same line.
type LineKey = (u64, u32);

/// One folded section, where it is in the words at the owner's revision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fold {
    /// The heading's line (its two lines when underlined), without the line ending of its last.
    pub line: Range<usize>,
    /// The words under the heading: from the line after it to the next heading of its level
    /// or higher, or the words' end.
    pub body: Range<usize>,
    /// Read only when the words come whole (`NoteFolds::follow`).
    key: LineKey,
    /// The hash of the body it hid: read only when the words come whole.
    hid: u64,
}

impl Fold {
    /// Whether a change of `change.at..change.at + change.old` touches the heading or the body:
    /// then the fold opens. A change that ends at the heading's start or starts at the body's
    /// end touches it too.
    fn touched(&self, change: Change) -> bool {
        change.at <= self.body.end && change.at + change.old >= self.line.start
    }

    /// Whether a caret or a selection end at byte `at` is inside the hidden body (at its end
    /// too, when that is the end of the words: nothing visible comes after it).
    fn hides(&self, at: usize, len: usize) -> bool {
        (self.body.start <= at && at < self.body.end) || (at == self.body.end && at == len)
    }

    /// Whether a selection of `range` (bytes of words `len` long) reaches into the hidden body:
    /// an end inside it (`hides`), or the range across some of it.
    pub fn holds(&self, range: Range<usize>, len: usize) -> bool {
        (range.start < self.body.end && self.body.start < range.end)
            || self.hides(range.start, len)
            || self.hides(range.end, len)
    }

    /// Whether a view whose window is `window` draws the heading.
    pub fn drawn_in(&self, window: &Range<usize>) -> bool {
        window.start <= self.line.start && self.line.end <= window.end
    }
}

/// The sections of one note the DM folded, each where it is in the words at revision `at` (see
/// the module). `revision` moves with each change of the folds, so a view gives its Reader other
/// folds only then; a quiet frame compares one revision.
#[derive(Clone, Debug, Default)]
pub struct NoteFolds {
    /// In the words' order, by their heading's start.
    folds: Vec<Fold>,
    at: Option<BodyRevision>,
    revision: u64,
}

impl NoteFolds {
    /// Moves with each change of the folds.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The words' revision the folds are of.
    pub fn at(&self) -> Option<BodyRevision> {
        self.at
    }

    fn changed(&mut self) {
        self.revision += 1;
    }

    /// The folds follow the note to `now`: nothing when they are of its words already, or
    /// when there is no fold (no heading is read). Else through the log, O(the changes × the
    /// folds), then each fold is checked against `now`'s headings at its place (one read of the
    /// headings for each revision, shared with the draft and every view, and one search per
    /// fold); or, when the words come whole, the headings found again by their line.
    pub fn follow(&mut self, now: &Snapshot) {
        if self.at == Some(now.revision) {
            return;
        }
        let way = self.at.and_then(|at| now.since(at));
        self.at = Some(now.revision);
        if self.folds.is_empty() {
            return;
        }
        let before = self.folds.len();
        let headings = now.headings();
        match way {
            Some(way) => {
                for change in way.iter().flat_map(|logged| logged.changes.iter().copied()) {
                    self.folds.retain_mut(|fold| {
                        if fold.touched(change) {
                            return false;
                        }
                        if change.at + change.old < fold.line.start {
                            let moved = |at: usize| at + change.new - change.old;
                            fold.line = moved(fold.line.start)..moved(fold.line.end);
                            fold.body = moved(fold.body.start)..moved(fold.body.end);
                        }
                        true
                    });
                }
                // The same heading line and the same section at the moved place, else open:
                // a change elsewhere can make a line a heading or end a section elsewhere.
                self.folds.retain(|fold| {
                    #[cfg(any(test, feature = "test-support"))]
                    CHECKS.with(|checks| checks.set(checks.get() + 1));
                    headings
                        .starting_at(fold.line.start)
                        .map(|at| section(&headings, &now.words, at))
                        .is_some_and(|(line, body)| line == fold.line && body == fold.body)
                });
            }
            None => {
                let mut seen: HashMap<u64, u32> = HashMap::new();
                let mut found: HashMap<LineKey, usize> = HashMap::new();
                for (at, heading) in headings.as_slice().iter().enumerate() {
                    let (line, _) = section(&headings, &now.words, at);
                    let title = hash_of(&now.words[line]);
                    let nth = seen.entry(title).or_default();
                    found.insert((title, *nth), at);
                    *nth += 1;
                    let _ = heading;
                }
                self.folds.retain_mut(|fold| {
                    let Some(&at) = found.get(&fold.key) else {
                        return false;
                    };
                    let (line, body) = section(&headings, &now.words, at);
                    if now.words.get(body.clone()).map(hash_of) != Some(fold.hid) {
                        return false;
                    }
                    fold.line = line;
                    fold.body = body;
                    true
                });
                self.folds.sort_by_key(|fold| fold.line.start);
            }
        }
        if self.folds.len() != before {
            self.changed();
        }
    }

    /// The folded sections, in order, where they are in the words at `at`.
    pub fn folds(&self) -> &[Fold] {
        &self.folds
    }

    /// Whether the section whose heading starts at byte `line` is folded.
    pub fn is_folded(&self, line: usize) -> bool {
        self.folds.iter().any(|fold| fold.line.start == line)
    }

    /// The DM folds the section whose heading's line starts at byte `line` of `now`'s words,
    /// the words a view drew. Nothing changes, and false, when the folds are of other words (a
    /// press drawn from older words), when no heading starts there, when the section has no
    /// words under its heading, or when it is folded already.
    pub fn fold(&mut self, now: &Snapshot, line: usize) -> bool {
        if self.at != Some(now.revision) || self.is_folded(line) {
            return false;
        }
        let headings = now.headings();
        let Some(at) = headings.starting_at(line) else {
            return false;
        };
        let (line, body) = section(&headings, &now.words, at);
        let words = &now.words;
        if words[body.clone()].trim().is_empty() {
            return false;
        }
        let title = hash_of(&words[line.clone()]);
        let nth = (0..at)
            .filter(|before| hash_of(&words[section(&headings, words, *before).0]) == title)
            .count() as u32;
        let place = self
            .folds
            .partition_point(|fold| fold.line.start < line.start);
        self.folds.insert(
            place,
            Fold {
                hid: hash_of(&words[body.clone()]),
                key: (title, nth),
                line,
                body,
            },
        );
        self.changed();
        true
    }

    /// The section whose heading's line starts at byte `line` opens. True when it was folded.
    pub fn open(&mut self, line: usize) -> bool {
        let before = self.folds.len();
        self.folds.retain(|fold| fold.line.start != line);
        let opened = self.folds.len() != before;
        if opened {
            self.changed();
        }
        opened
    }

    /// The folds a view hides whose headings it draws (`Fold::drawn_in`), each not inside
    /// another one it hides. A fold whose heading the view does not draw hides nothing there:
    /// a view never hides words it gives no way to open.
    pub fn hidden(&self, window: &Range<usize>) -> Vec<&Fold> {
        self.hidden_except(window, None)
    }

    /// Reveal just the path to the current match. A previously hidden sibling
    /// remains folded even while its parent is temporarily visible.
    pub fn hidden_except(&self, window: &Range<usize>, reveal: Option<usize>) -> Vec<&Fold> {
        let mut hidden: Vec<&Fold> = Vec::new();
        let mut until = 0;
        for fold in &self.folds {
            if fold.line.start < until
                || !fold.drawn_in(window)
                || reveal.is_some_and(|at| fold.body.contains(&at))
            {
                continue;
            }
            until = fold.body.end;
            hidden.push(fold);
        }
        hidden
    }

    /// Every fold whose heading a view of `window` draws and that a selection of `range`
    /// reaches (`Fold::holds`: a caret that entered, a selection across it, a find's match, a
    /// jump's target) opens, at every depth. `len`: the words' length. True when one did.
    pub fn open_at(&mut self, range: Range<usize>, len: usize, window: &Range<usize>) -> bool {
        self.open_where(window, |fold| fold.holds(range.clone(), len))
    }

    /// Open the sections containing Find matches or a jump. Visit each fold
    /// once, even when a common word matches thousands of times.
    pub fn open_points(
        &mut self,
        mut points: Vec<usize>,
        len: usize,
        window: &Range<usize>,
    ) -> bool {
        points.sort_unstable();
        self.open_where(window, |fold| {
            let first = points.partition_point(|at| *at < fold.body.start);
            points.get(first).is_some_and(|at| fold.hides(*at, len))
        })
    }

    fn open_where(&mut self, window: &Range<usize>, matches: impl Fn(&Fold) -> bool) -> bool {
        let before = self.folds.len();
        self.folds
            .retain(|fold| !(fold.drawn_in(window) && matches(fold)));
        let opened = self.folds.len() != before;
        if opened {
            self.changed();
        }
        opened
    }
}

/// A set of heading folds (`NoteFolds`). Clones are the same owner.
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
    /// Stable through edits and reloads. A separate copy of the note starts
    /// another scope even if it has the same body revision.
    pub fn scope(&self) -> Revision {
        self.scope
    }

    /// What `read` answers from the folds now.
    pub fn read<R>(&self, read: impl FnOnce(&NoteFolds) -> R) -> R {
        read(&self.folds.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// A change of the folds.
    pub fn update<R>(&self, update: impl FnOnce(&mut NoteFolds) -> R) -> R {
        update(&mut self.folds.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::note_editor::history::Versions;

    const NOTE: &str = "# Session\n\nIntro.\n\n## Clues\n\nA ford.\n\n### Detail\n\nRopes.\n\n\
                        ## Clues\n\nSecond.\n\n> ## Quoted\n\n%% ## Hidden %%\n\n## End\n";

    /// The start of the `nth` line `line` of `words`.
    fn line_of(words: &str, line: &str, nth: usize) -> usize {
        words
            .match_indices(line)
            .map(|(at, _)| at)
            .filter(|at| *at == 0 || words.as_bytes()[at - 1] == b'\n')
            .nth(nth)
            .expect("the line")
    }

    fn at<'a>(folds: &NoteFolds, words: &'a str, line: usize) -> (&'a str, &'a str) {
        let fold = folds
            .folds()
            .iter()
            .find(|fold| fold.line.start == line)
            .expect("folded");
        (&words[fold.line.clone()], &words[fold.body.clone()])
    }

    fn lines(folds: &NoteFolds, words: &str) -> Vec<String> {
        folds
            .folds()
            .iter()
            .map(|fold| words[fold.line.clone()].to_owned())
            .collect()
    }

    /// A fold holds while its body has its bytes: a change above moves it, a change that
    /// touches its heading or body opens it (through the log: a check over the folds), and the
    /// same bytes back (an Undo) do not fold it again. After a change, each fold is checked at
    /// its place against the headings: a change elsewhere that ends its section elsewhere opens
    /// it. Words that come whole are read once: the fold holds only where its heading has the
    /// body it hid.
    #[test]
    fn a_fold_holds_while_its_words_are_the_ones_it_hid() {
        let mut versions = Versions::new();
        let mut words = String::new();
        versions.loaded(&mut words, NOTE);
        let folds = versions.snapshot(&words).folds;
        let follow = |versions: &Versions, words: &str| {
            let now = versions.snapshot(words);
            now.folds.update(|folds| folds.follow(&now));
            now
        };
        let all = |words: &str| 0..words.len();
        let now = follow(&versions, &words);
        let first = line_of(&words, "## Clues", 0);
        assert!(folds.update(|folds| folds.fold(&now, first)));
        assert!(
            !folds.update(|folds| folds.fold(&now, first)),
            "already folded"
        );
        assert!(
            !folds.update(|folds| folds.fold(&now, line_of(&words, "## End", 0))),
            "nothing under it"
        );
        assert!(
            !folds.update(|folds| folds.fold(&now, line_of(&words, "> ## Quoted", 0))),
            "a quoted heading heads no section"
        );
        assert!(
            !folds.update(|folds| folds.fold(&now, first + 1)),
            "no heading starts there"
        );
        folds.read(|folds| {
            assert_eq!(
                at(folds, &words, first),
                ("## Clues", "\nA ford.\n\n### Detail\n\nRopes.\n\n")
            );
            assert_eq!(folds.hidden(&all(&words)).len(), 1);
        });
        // A change above: the fold moves with its words, and a quiet follow changes nothing.
        let old = versions.snapshot(&words);
        versions.reset(&mut words, &NOTE.replace("Intro.", "Intro, longer."));
        let revision = folds.read(NoteFolds::revision);
        follow(&versions, &words);
        follow(&versions, &words);
        assert_eq!(folds.read(NoteFolds::revision), revision);
        assert!(
            !folds.update(|folds| folds.fold(&old, 0)),
            "a press drawn from older words than the folds'"
        );
        let first = line_of(&words, "## Clues", 0);
        folds.read(|folds| {
            assert_eq!(
                at(folds, &words, first),
                ("## Clues", "\nA ford.\n\n### Detail\n\nRopes.\n\n")
            );
        });
        // The caret at the heading's end does not open it; one byte inside the body does.
        let (line, inside) =
            folds.read(|folds| (folds.folds()[0].line.end, folds.folds()[0].body.start + 2));
        assert!(!folds.update(|folds| folds.open_at(line..line, words.len(), &all(&words))));
        assert!(
            !folds.update(|folds| folds.open_at(
                inside..inside,
                words.len(),
                &(inside..words.len())
            )),
            "a view that does not draw the heading opens nothing"
        );
        assert!(folds.update(|folds| folds.open_at(inside..inside, words.len(), &all(&words))));
        assert!(folds.read(NoteFolds::revision) > revision);
        // A change inside the body opens it, and the old bytes back do not fold it again.
        let now = follow(&versions, &words);
        assert!(folds.update(|folds| folds.fold(&now, first)));
        versions.reset(&mut words, &NOTE.replace("A ford.", "A ford, cut."));
        follow(&versions, &words);
        assert!(folds.read(|folds| folds.folds().is_empty()));
        versions.reset(&mut words, NOTE);
        let now = follow(&versions, &words);
        assert!(
            folds.read(|folds| folds.folds().is_empty()),
            "the Undo's bytes are not folded again"
        );
        // A change of the heading line opens it.
        let first = line_of(&words, "## Clues", 0);
        assert!(folds.update(|folds| folds.fold(&now, first)));
        versions.reset(&mut words, &NOTE.replacen("## Clues", "## Clues!", 1));
        follow(&versions, &words);
        assert!(folds.read(|folds| folds.folds().is_empty()));
        // Three headings of one line: the middle one folded, the first renamed. The fold stays
        // the middle one's, where its words moved.
        let three = NOTE.replace("## End", "## Clues\n\nThird.\n\n## End");
        versions.reset(&mut words, &three);
        let now = follow(&versions, &words);
        let middle = line_of(&words, "## Clues", 1);
        assert!(folds.update(|folds| folds.fold(&now, middle)));
        versions.reset(&mut words, &three.replacen("## Clues", "## Leads", 1));
        follow(&versions, &words);
        let middle = line_of(&words, "## Clues", 0);
        folds.read(|folds| {
            assert_eq!(
                at(folds, &words, middle).1.trim_start(),
                "Second.\n\n> ## Quoted\n\n%% ## Hidden %%\n\n"
            );
        });
        // A heading after the fold's section made a lower one: the section would take its
        // words, so the fold opens.
        versions.reset(&mut words, NOTE);
        let now = follow(&versions, &words);
        assert!(
            folds.read(|folds| folds.folds().is_empty()),
            "a change at its section's end opens it"
        );
        let detail = line_of(&words, "### Detail", 0);
        assert!(folds.update(|folds| folds.fold(&now, detail)));
        versions.reset(
            &mut words,
            &NOTE.replacen("## Clues\n\nSecond", "#### Clues\n\nSecond", 1),
        );
        follow(&versions, &words);
        assert!(
            folds.read(|folds| folds.folds().is_empty()),
            "the section ends elsewhere"
        );
        // A fence opened above the heading makes it no heading: the fold opens.
        versions.reset(&mut words, NOTE);
        let now = follow(&versions, &words);
        let first = line_of(&words, "## Clues", 0);
        assert!(folds.update(|folds| folds.fold(&now, first)));
        versions.reset(&mut words, &NOTE.replace("Intro.", "```\nIntro."));
        follow(&versions, &words);
        assert!(
            folds.read(|folds| folds.folds().is_empty()),
            "no heading any more"
        );
        // Words from the file: the fold holds where its heading has the body it hid.
        versions.loaded(&mut words, NOTE);
        let now = follow(&versions, &words);
        assert!(folds.update(|folds| folds.fold(&now, first)));
        versions.loaded(&mut words, &NOTE.replace("Intro.", "Intro, from the file."));
        follow(&versions, &words);
        assert_eq!(lines(&folds.read(Clone::clone), &words), ["## Clues"]);
        assert_eq!(
            folds.read(|folds| folds.folds()[0].line.start),
            line_of(&words, "## Clues", 0)
        );
        versions.loaded(&mut words, &NOTE.replace("Ropes.", "Ropes, cut."));
        follow(&versions, &words);
        assert!(folds.read(|folds| folds.folds().is_empty()));
        // A folded section inside a folded one: only the outer body is hidden; a place in the
        // inner one opens both. A view whose window starts under a heading (a tile of one
        // section) hides nothing of that heading's fold.
        versions.loaded(&mut words, NOTE);
        let now = follow(&versions, &words);
        assert!(folds.update(|folds| folds.fold(&now, detail)));
        assert!(folds.update(|folds| folds.fold(&now, first)));
        folds.read(|folds| {
            let hidden = |window: Range<usize>| -> Vec<&str> {
                folds
                    .hidden(&window)
                    .iter()
                    .map(|fold| &NOTE[fold.line.clone()])
                    .collect()
            };
            assert_eq!(hidden(all(NOTE)), ["## Clues"]);
            let first_match = NOTE.find("A ford.").unwrap();
            let nested_match = NOTE.find("Ropes.").unwrap();
            let leaf = folds.hidden_except(&all(NOTE), Some(first_match));
            assert_eq!(leaf.len(), 1);
            assert_eq!(leaf[0].line.start, detail);
            assert!(
                folds
                    .hidden_except(&all(NOTE), Some(nested_match))
                    .is_empty()
            );
            assert_eq!(hidden(all(NOTE)), ["## Clues"], "Find is temporary");
            let body = folds.folds()[0].body.clone();
            assert_eq!(hidden(body.clone()), ["### Detail"]);
            assert!(hidden(body.start..detail + 3).is_empty());
        });
        let ropes = NOTE.find("Ropes").unwrap();
        assert!(folds.update(|folds| folds.open_at(ropes..ropes, words.len(), &all(&words))));
        assert!(folds.read(|folds| folds.folds().is_empty()), "both open");
        // A copy of the draft is another document: its folds are its own.
        let now = follow(&versions, &words);
        assert!(folds.update(|folds| folds.fold(&now, first)));
        let copy = versions.copy_as_new();
        assert_eq!(folds.scope(), now.folds.scope());
        assert_ne!(folds.scope(), copy.snapshot(&words).folds.scope());
        assert!(
            copy.snapshot(&words)
                .folds
                .read(|folds| folds.folds().is_empty())
        );
        assert_eq!(
            versions
                .snapshot(&words)
                .folds
                .read(|folds| folds.folds().len()),
            1
        );
    }

    /// The cost of the folds per change of the words: with no fold, a change reads no heading;
    /// with folds, one read of the headings for the revision and one check per fold, the same
    /// for a note twice as long, with twice the headings and comments.
    #[test]
    fn a_change_costs_the_folds_one_read_of_the_headings() {
        let note = |sections: usize| -> String {
            (0..sections)
                .map(|at| {
                    format!(
                        "## Part {at}\n\nWords %% a note {at} %% here.\n\n%% ## Not {at} %%\n\n"
                    )
                })
                .collect()
        };
        let mut checks = Vec::new();
        for sections in [200, 400] {
            let mut versions = Versions::new();
            let mut words = String::new();
            versions.loaded(&mut words, &note(sections));
            let now = versions.snapshot(&words);
            let folds = now.folds.clone();
            folds.update(|folds| folds.follow(&now));
            // No fold: a typed letter reads no heading.
            let read = crate::note_draft::headings::headings_read();
            let typed = format!("{}x", words);
            versions.reset(&mut words, &typed);
            let now = versions.snapshot(&words);
            folds.update(|folds| folds.follow(&now));
            assert_eq!(
                crate::note_draft::headings::headings_read(),
                read,
                "no fold reads nothing"
            );
            // Five folds: a typed letter reads the headings once and checks each fold once.
            for part in [1, 3, 5, 7, 9] {
                let line = line_of(&words, &format!("## Part {part}\n"), 0);
                assert!(folds.update(|folds| folds.fold(&now, line)));
            }
            let (read, checked) = (
                crate::note_draft::headings::headings_read(),
                folds_checked(),
            );
            let typed = format!("{}y", words);
            versions.reset(&mut words, &typed);
            let now = versions.snapshot(&words);
            folds.update(|folds| folds.follow(&now));
            folds.update(|folds| folds.follow(&now));
            now.headings();
            assert_eq!(folds.read(|folds| folds.folds().len()), 5);
            assert_eq!(crate::note_draft::headings::headings_read() - read, 1);
            checks.push(folds_checked() - checked);
        }
        assert_eq!(checks, [5, 5], "one check per fold, at either size");
    }
}
