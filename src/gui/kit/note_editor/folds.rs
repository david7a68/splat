//! The folded sections of one editor. A fold hides rows only: the words stay in the note.
use super::state::NoteState;
use crate::design::memo::Revision;
use crate::gui::kit::markdown::{HeadingFolds, HiddenSections, hidden_sections};
use gpui::{Context, Window};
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
        (Option<BodyRevision>, u64, Range<usize>),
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
    /// This frame's folds: a fold that holds the selection opens first.
    pub(super) fn keep_folds(
        &mut self,
        snapshot: &Snapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> HeadingFolds {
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
        if !self.model.holding()
            && let Some(selection) = self.model.selection()
        {
            let range = selection.range();
            self.change_folds(window, cx, |folds, _, len, drawn| {
                folds.open_at(range, len, drawn)
            });
        }
        if self.drag_folds().is_none() {
            self.folded.drag = None;
        }
        let (presses, opens) = (cx.entity(), cx.entity());
        HeadingFolds {
            owner,
            hidden: self.hidden(),
            on_press: Rc::new(move |line, fold, window, cx| {
                presses.update(cx, |state, cx| {
                    if fold {
                        state.fold(line, window, cx);
                    } else {
                        state.change_folds(window, cx, |folds, _, _, _| folds.open(line));
                    }
                });
            }),
            on_open: Rc::new(move |bytes, window, cx| {
                let opens = opens.clone();
                window.defer(cx, move |window, cx| {
                    opens.update(cx, |state, cx| {
                        state.change_folds(window, cx, |folds, _, len, drawn| {
                            folds.open_points(bytes, len, drawn)
                        });
                    });
                });
            }),
        }
    }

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

    fn change_folds(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut NoteFolds, &Snapshot, usize, &Range<usize>) -> bool,
    ) -> bool {
        let Some(now) = self.folded_note() else {
            return false;
        };
        let (len, drawn) = (self.model.source().len(), self.window());
        let changed = now.folds.update(|folds| change(folds, now, len, &drawn));
        if changed {
            cx.notify();
            window.refresh();
        }
        changed
    }

    fn hidden(&mut self) -> HiddenSections {
        let drawn = self.window();
        let Some((at, revision, folds)) = self.folded_note().map(|now| {
            let (at, revision) = now.folds.read(|folds| (folds.at(), folds.revision()));
            (at, revision, now.folds.clone())
        }) else {
            return self.keep_hidden((None, 0, drawn), HiddenSections::default);
        };
        self.keep_hidden((at, revision, drawn.clone()), || {
            folds.read(|folds| hidden_sections(folds, &drawn, None))
        })
    }

    fn keep_hidden(
        &mut self,
        key: (Option<BodyRevision>, u64, Range<usize>),
        find: impl FnOnce() -> HiddenSections,
    ) -> HiddenSections {
        if self.folded.hidden.as_ref().is_none_or(|kept| kept.0 != key) {
            self.folded.hidden = Some((key, find()));
        }
        self.folded.hidden.as_ref().expect("kept").1.clone()
    }

    /// Folds the section of the heading at `line`. A caret in it goes to the heading's end.
    fn fold(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let folded = self.change_folds(window, cx, |folds, now, _, _| folds.fold(now, line));
        if folded
            && let Some(selection) = self.model.selection()
            && let Some(now) = &self.folded.snapshot
        {
            let len = self.model.source().len();
            let end = now.folds.read(|folds| {
                let fold = folds.folds().iter().find(|fold| fold.line.start == line)?;
                fold.holds(selection.range(), len).then_some(fold.line.end)
            });
            if let Some(at) = end {
                self.program(window, cx, |model| model.set_selection(model.caret(at)));
            }
        }
        folded
    }

    pub(super) fn fold_key(&mut self, fold: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((selection, now)) = self.model.selection().zip(self.folded_note()) else {
            return;
        };
        let caret = selection.head.get();
        if !fold {
            self.change_folds(window, cx, |folds, _, _, _| {
                let on = |fold: &&_| holds_caret(fold, caret);
                let line = folds.folds().iter().find(on).map(|fold| fold.line.start);
                line.is_some_and(|line| folds.open(line))
            });
            return;
        }
        let (headings, words, drawn) = (now.headings(), &now.words, self.window());
        let around = headings.as_slice().iter().enumerate();
        let line = around
            .take_while(|(_, heading)| heading.lines.start <= caret)
            .filter(|(at, heading)| {
                let Range { start, end } = heading.lines;
                let line_end = end - usize::from(words[..end].ends_with('\n'));
                let section = headings.section_end(*at);
                drawn.start <= start
                    && line_end <= drawn.end
                    && (caret < section || (caret == section && section == words.len()))
            })
            .map(|(_, heading)| heading.lines.start)
            .last();
        if let Some(line) = line {
            self.fold(line, window, cx);
        }
    }
}

fn holds_caret(fold: &splat_content_ui::note_editor::folds::Fold, caret: usize) -> bool {
    (fold.line.start..=fold.line.end).contains(&caret)
}
