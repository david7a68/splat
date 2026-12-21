//! The folded sections of one editor. A fold hides rows only: the words stay in the note.
use super::state::{Ed, NoteState, edit};
use crate::design::memo::Revision;
use crate::gui::kit::markdown::{HeadingFolds, HiddenSections, hidden_sections};
use splat_content_ui::note_editor::folds::NoteFolds;
use splat_content_ui::note_editor::history::{BodyRevision, Snapshot};
use splat_content_ui::note_editor::{Selection, Stamped};
use std::ops::Range;
use std::rc::Rc;

#[derive(Default)]
pub(super) struct Kept {
    draft: Option<Revision>,
    snapshot: Option<Snapshot>,
    hidden: Option<(
        (Option<(Option<BodyRevision>, u64)>, Range<usize>),
        HiddenSections,
    )>,
    /// What a drag selected over folded sections: a copy leaves these out.
    drag: Option<(Stamped<Selection>, HiddenSections)>,
}

#[cfg(test)]
impl Kept {
    pub(super) fn owner(&self) -> splat_content_ui::note_editor::folds::FoldOwner {
        self.snapshot.as_ref().expect("drawn note").folds.clone()
    }
}

impl NoteState {
    pub(super) fn remember_drag_folds(&mut self) {
        let hidden = self.folded.hidden.as_ref().map(|hidden| hidden.1.clone());
        let selection = self.model.selection().map(|now| self.model.stamp(now));
        self.folded.drag = selection.zip(hidden.filter(|hidden| !hidden.is_empty()));
    }

    pub(super) fn drag_folds(&self) -> Option<&HiddenSections> {
        let (selected, hidden) = self.folded.drag.as_ref()?;
        (self.model.read(selected).copied() == self.model.selection()).then_some(hidden)
    }

    /// The note the folds are for, while the editor holds the same words.
    fn folded_note(&self) -> Option<&Snapshot> {
        self.folded.snapshot.as_ref().filter(|now| {
            let at = Some(now.revision);
            self.cache == at && self.edits.is_empty() && now.folds.read(NoteFolds::at) == at
        })
    }

    fn hidden(&mut self) -> HiddenSections {
        let drawn = self.window();
        let now = self.folded_note();
        let kept = now.map(|now| now.folds.read(|folds| (folds.at(), folds.revision())));
        let key = (kept, drawn.clone());
        if self
            .folded
            .hidden
            .as_ref()
            .is_none_or(|hidden| hidden.0 != key)
        {
            let find = |folds: &NoteFolds| hidden_sections(folds, &drawn, None);
            let hidden = now.map(|now| now.folds.read(find));
            self.folded.hidden = Some((key, hidden.unwrap_or_default()));
        }
        self.folded.hidden.as_ref().expect("kept").1.clone()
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
        let selection = self.model.selection().filter(|_| !self.model.holding());
        if let Some(range) = selection.map(Selection::range) {
            self.change_folds(|folds, now, drawn| folds.open_at(range, now.words.len(), drawn));
        }
        if self.drag_folds().is_none() {
            self.folded.drag = None;
        }
        let (presses, opens) = (self.cx.entity(), self.cx.entity());
        HeadingFolds {
            owner,
            hidden: self.hidden(),
            on_press: Rc::new(move |line, fold, window, cx| {
                edit(&presses, window, cx, |ed| {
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
                    edit(&opens, window, cx, |ed| {
                        ed.change_folds(|folds, now, drawn| {
                            folds.open_points(bytes, now.words.len(), drawn)
                        });
                    });
                });
            }),
        }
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

    /// Folds the section that the caret is in, or opens the fold of the heading at the caret.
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
