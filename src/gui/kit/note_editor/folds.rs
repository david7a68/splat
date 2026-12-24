//! The folded sections of one editor. A fold hides rows only: the words stay in the note.
use super::state::{Ed, NoteState, event};
use crate::design::memo::Revision;
use crate::gui::kit::markdown::{HeadingFolds, HiddenSections, hidden_sections};
use splat_content_ui::note_editor::folds::NoteFolds;
use splat_content_ui::note_editor::history::Snapshot;
use splat_content_ui::note_editor::{Selection, Stamped};
use std::ops::Range;
use std::rc::Rc;

/// What the hidden sections come from: the selection, the drawn part, the folds' revision, and
/// whether the folds are of these words.
type Seen = (Stamped<Option<Selection>>, Range<usize>, u64, bool);

#[derive(Default)]
pub(super) struct Kept {
    draft: Option<Revision>,
    snapshot: Option<Snapshot>,
    hidden: HiddenSections,
    seen: Option<Seen>,
}

const HELD_WORDS: &str = "The selection had closed words. They are open now. Press again.";

#[cfg(test)]
impl Kept {
    pub(super) fn owner(&self) -> splat_content_ui::note_editor::folds::FoldOwner {
        self.snapshot.as_ref().expect("drawn note").folds.clone()
    }
}

impl NoteState {
    /// The note the folds are for, while the editor holds the same words.
    fn folded_note(&self) -> Option<&Snapshot> {
        self.folded.snapshot.as_ref().filter(|now| {
            let at = Some(now.revision);
            self.cache == at && self.edits.is_empty() && now.folds.read(NoteFolds::at) == at
        })
    }

    /// The selection that opens the folds over it. A drag opens none, and a selection at rest only
    /// the one that hides its head.
    fn folding_selection(&self) -> Option<Selection> {
        let selection = self.model.selection().filter(|_| !self.model.dragging())?;
        let resting = self.model.resting();
        Some(if resting {
            self.model.caret(selection.head.get())
        } else {
            selection
        })
    }

    fn seen(&self) -> Seen {
        let selection = self.folding_selection();
        let folds = self.folded.snapshot.as_ref().map(|now| &now.folds);
        let revision = folds.map_or(0, |folds| folds.read(NoteFolds::revision));
        let known = self.folded_note().is_some();
        (self.model.stamp(selection), self.window(), revision, known)
    }

    fn hide(&mut self) {
        let drawn = self.window();
        #[cfg(test)]
        super::tests::count_read();
        let find = |folds: &NoteFolds| hidden_sections(folds, &drawn, None);
        let hidden = self.folded_note().map(|now| now.folds.read(find));
        let hidden = hidden.unwrap_or_default();
        // The Reader keeps its rows while this value stays.
        if **hidden != **self.folded.hidden {
            self.folded.hidden = hidden;
        }
    }
}

impl Ed<'_, '_> {
    /// This frame's folds: a fold that holds the selection opens first.
    pub(super) fn keep_folds(&mut self, snapshot: &Snapshot) -> HeadingFolds {
        let draft = Some(snapshot.folds.scope());
        if self.folded.draft != draft {
            self.folded = Kept {
                draft,
                ..Kept::default()
            };
        }
        let mut now = snapshot.clone();
        let kept = self.folded.snapshot.take();
        now.folds = kept.map(|kept| kept.folds).unwrap_or_default();
        now.folds.update(|folds| folds.follow(&now));
        let owner = now.folds.clone();
        self.folded.snapshot = Some(now);
        if self.folded.seen != Some(self.seen()) {
            let selection = self.folding_selection();
            if let Some(range) = selection.map(Selection::range) {
                self.change_folds(|folds, now, drawn| folds.open_at(range, now.words.len(), drawn));
            }
            self.hide();
            self.folded.seen = Some(self.seen());
        }
        let (presses, opens) = (self.cx.entity(), self.cx.entity());
        HeadingFolds {
            owner,
            hidden: self.folded.hidden.clone(),
            on_press: Rc::new(move |line, fold, window, cx| {
                event(&presses, window, cx, |ed| {
                    if fold {
                        ed.fold(line);
                    } else {
                        ed.change_folds(|folds, _, _| folds.open(line));
                    }
                });
            }),
            on_open: Rc::new(move |bytes, window, cx| {
                let opens = opens.clone();
                window.defer(cx, move |window, cx| {
                    event(&opens, window, cx, |ed| {
                        ed.change_folds(|folds, now, drawn| {
                            folds.open_points(bytes, now.words.len(), drawn)
                        });
                    });
                });
            }),
        }
    }

    /// For an act that takes the selected words away. `true`: a closed section or a closed callout
    /// hid some of them. It opens, and the act waits for the next press.
    pub(super) fn shows_hidden(&mut self) -> bool {
        let range = self.model.selection().map(Selection::range);
        let Some(range) = range.filter(|range| !range.is_empty()) else {
            return false;
        };
        let probe = self.probe.clone();
        let callouts = probe.open_callouts(&range, self.cx);
        let hides = |body: &Range<usize>| body.start < range.end && range.start < body.end;
        let sections = self.folded.hidden.iter().any(|(_, body)| hides(body));
        if sections {
            self.change_folds(|folds, now, drawn| folds.open_at(range, now.words.len(), drawn));
        }
        if callouts || sections {
            self.say_at_caret(HELD_WORDS);
            self.window.refresh();
        }
        callouts || sections
    }

    fn change_folds(
        &mut self,
        change: impl FnOnce(&mut NoteFolds, &Snapshot, &Range<usize>) -> bool,
    ) -> bool {
        let drawn = self.window();
        let changed = self
            .folded_note()
            .is_some_and(|now| now.folds.update(|folds| change(folds, now, &drawn)));
        if changed {
            self.cx.notify();
            self.window.refresh();
        }
        changed
    }

    /// Folds the section of the heading at `line`. A caret in it goes to the heading's end.
    fn fold(&mut self, line: usize) {
        let folded = self.change_folds(|folds, now, _| folds.fold(now, line));
        let selection = self.model.selection().filter(|_| folded);
        let Some((selection, now)) = selection.zip(self.folded.snapshot.as_ref()) else {
            return;
        };
        let len = self.model.source().len();
        let end = now.folds.read(|folds| {
            let fold = folds.folds().iter().find(|fold| fold.line.start == line)?;
            fold.holds(selection.range(), len).then_some(fold.line.end)
        });
        if let Some(at) = end {
            self.program(|model| model.set_selection(model.caret(at)));
        }
    }

    pub(super) fn fold_key(&mut self, fold: bool) {
        let Some((selection, now)) = self.model.selection().zip(self.folded_note()) else {
            return;
        };
        let caret = selection.head.get();
        if !fold {
            self.change_folds(|folds, _, _| {
                let mut all = folds.folds().iter();
                let line = all.find(|fold| (fold.line.start..=fold.line.end).contains(&caret));
                let line = line.map(|fold| fold.line.start);
                line.is_some_and(|line| folds.open(line))
            });
            return;
        }
        let (headings, words, drawn) = (now.headings(), &now.words, self.window());
        let around = headings.as_slice().iter().enumerate();
        let around = around.take_while(|(_, heading)| heading.lines.start <= caret);
        let line = around.filter(|(at, heading)| {
            let Range { start, end } = heading.lines;
            let line_end = end - usize::from(words[..end].ends_with('\n'));
            let section = headings.section_end(*at);
            let holds = caret < section || (caret == section && section == words.len());
            drawn.start <= start && line_end <= drawn.end && holds
        });
        if let Some(line) = line.last().map(|(_, heading)| heading.lines.start) {
            self.fold(line);
        }
    }
}
