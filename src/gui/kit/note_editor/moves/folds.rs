//! Each editor follows the draft's changes with its own fold owner. A retained
//! caret in another view cannot force this editor's folds open.
//!
//! Per frame the view compares revisions only (`Kept`): the owner follows the draft
//! (`NoteFolds::follow`: no work when nothing changed or no fold exists), and the sections the
//! Reader hides are made again only for other words, other folds or another window. The Reader
//! draws the fold controls from its own parse and keeps the whole note; this view only says
//! which sections it hides.
//!
//! One check of the selection against the folds (`check_selection`), for each words' revision,
//! folds' revision and selection: a selection in a section this view hides opens it, however it
//! got there (a key, a press, a jump, Select all, a reload, an Undo). Only the act that closes a
//! fold over this view's caret moves the caret, to the end of the heading line, and only after
//! the owner says the fold closed (`close`).
use super::NoteState;
use crate::design::memo::{Revised, Revision};
use crate::gui::kit::markdown::{HeadingFolds, HiddenSections};
use gpui::{Context, Window};
#[cfg(test)]
use splat_content_ui::note_editor::folds::FoldOwner;
use splat_content_ui::note_editor::folds::NoteFolds;
use splat_content_ui::note_editor::history::{BodyRevision, Snapshot};
use splat_content_ui::note_editor::{Selection, Stamped};
use std::ops::Range;
use std::rc::Rc;

/// What a view keeps of its note's folds between frames, each by the revisions it was made for.
#[derive(Default)]
pub(in crate::gui::kit::note_editor) struct Kept {
    /// The draft's identity survives a reload, but changes on a switch of notes.
    draft: Option<Revision>,
    /// The draft's snapshot of the last frame: its words, its revision and the fold owner.
    snapshot: Option<Snapshot>,
    /// The sections the Reader hides, for the words, the folds and the window.
    hidden: Option<(HiddenFor, HiddenSections)>,
    /// The words, the folds and the selection the last check was of (`check_selection`).
    checked: Option<Checked>,
    /// The folds crossed by the last drag, before its release opened them.
    drag: Option<(Stamped<Selection>, HiddenSections)>,
}

/// The words' revision, the folds' revision and the window a view's hidden sections are of.
type HiddenFor = (Option<BodyRevision>, u64, Range<usize>);

/// What one check of the selection was of.
type Checked = (
    splat_content_ui::note_editor::Revision,
    u64,
    Option<Selection>,
);

impl NoteState {
    #[cfg(test)]
    pub(super) fn fold_owner(&self) -> FoldOwner {
        self.folded
            .snapshot
            .as_ref()
            .expect("drawn note")
            .folds
            .clone()
    }

    /// The owner follows the draft, then this view checks its selection against the folds and
    /// gives the Reader the sections it hides. Revision compares only on a quiet frame.
    pub(in crate::gui::kit::note_editor) fn keep_folds(
        &mut self,
        snapshot: &Snapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> HeadingFolds {
        let draft = snapshot.folds.scope();
        if self.folded.draft != Some(draft) {
            self.folded = Kept {
                draft: Some(draft),
                ..Kept::default()
            };
        }
        let mut local = snapshot.clone();
        local.folds = self
            .folded
            .snapshot
            .as_ref()
            .map(|old| old.folds.clone())
            .unwrap_or_default();
        let snapshot = &local;
        snapshot.folds.update(|folds| folds.follow(snapshot));
        self.folded.snapshot = Some(snapshot.clone());
        let same = self.same_words(snapshot);
        // Moving a fold during a drag would move the words under the pointer.
        // The final selection opens the folds on release, just like a key.
        if same && !self.note.read().holding() {
            self.check_selection(window, cx);
        }
        if self.drag_folds().is_none() {
            self.folded.drag = None;
        }
        let state = cx.entity();
        let opens = cx.entity();
        HeadingFolds {
            owner: snapshot.folds.clone(),
            hidden: self.hidden_sections(snapshot, same),
            on_press: Rc::new(move |line, open, window, cx| {
                state.update(cx, |state, cx| state.fold_press(line, open, window, cx));
            }),
            on_open: Rc::new(move |bytes, window, cx| {
                let opens = opens.clone();
                window.defer(cx, move |window, cx| {
                    opens.update(cx, |state, cx| state.open_at(bytes, window, cx));
                });
            }),
        }
    }

    /// Keep the ranges that were hidden when the DM dragged across them.
    pub(super) fn remember_drag_folds(&mut self) {
        let model = self.note.read();
        self.folded.drag = self.folded.hidden.as_ref().and_then(|(_, hidden)| {
            if hidden.is_empty() {
                return None;
            }
            Some((model.stamp(model.selection()?), hidden.clone()))
        });
    }

    pub(super) fn drag_folds(&self) -> Option<&HiddenSections> {
        let (selected, hidden) = self.folded.drag.as_ref()?;
        let model = self.note.read();
        (*model.read(selected)? == model.selection()?).then_some(hidden)
    }

    /// Whether the model holds the words of `snapshot`, the words the folds are of: else (an
    /// edit waits, or an input method composes) no fold is drawn or checked.
    fn same_words(&self, snapshot: &Snapshot) -> bool {
        self.cache == Some(snapshot.revision)
            && !self.note.has_edits()
            && snapshot.folds.read(NoteFolds::at) == Some(snapshot.revision)
    }

    /// The window of the note this view draws, bytes of the whole note.
    fn drawn_window(&self) -> Range<usize> {
        let window = self.note.read().window();
        window.start().get()..window.end().get()
    }

    /// The one check of this view's selection against the folds: for each change of the words,
    /// of the folds or of the selection, every fold whose heading this view draws and that the
    /// selection reaches opens (at every depth). A caret at the end of a folded heading line
    /// opens nothing.
    fn check_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(snapshot) = self.folded.snapshot.clone() else {
            return;
        };
        let now = self.checked_now(&snapshot);
        if self.folded.checked.as_ref() == Some(&now) {
            return;
        }
        let drawn = self.drawn_window();
        if let Some(selection) = now.2 {
            let len = self.note.read().source().len();
            if snapshot
                .folds
                .update(|folds| folds.open_at(selection.range(), len, &drawn))
            {
                cx.notify();
                window.refresh();
            }
        }
        self.folded.checked = Some(self.checked_now(&snapshot));
    }

    /// The words, the folds and the selection now.
    fn checked_now(&self, snapshot: &Snapshot) -> Checked {
        let model = self.note.read();
        (
            model.revision(),
            snapshot.folds.read(NoteFolds::revision),
            model.selection(),
        )
    }

    /// The sections the Reader hides: each fold whose heading this view draws, outermost only
    /// (`NoteFolds::hidden`). Made again only for other words, other folds or another window;
    /// none while the model holds other words than the folds' (`same_words`).
    fn hidden_sections(&mut self, snapshot: &Snapshot, same: bool) -> HiddenSections {
        let drawn = self.drawn_window();
        let (at, revision) = snapshot.folds.read(|folds| (folds.at(), folds.revision()));
        let now = (same.then_some(at).flatten(), revision, drawn.clone());
        if let Some((made, hidden)) = &self.folded.hidden
            && *made == now
        {
            return hidden.clone();
        }
        let hidden: Vec<(usize, Range<usize>)> = if same {
            snapshot.folds.read(|folds| {
                folds
                    .hidden(&drawn)
                    .into_iter()
                    .map(|fold| (fold.line.start, fold.body.clone()))
                    .collect()
            })
        } else {
            Vec::new()
        };
        let hidden = Rc::new(Revised::new(hidden));
        self.folded.hidden = Some((now, hidden.clone()));
        hidden
    }

    /// A jump's target in rows this view hides (`HeadingFolds::on_open`):
    /// every fold this view draws the heading of that holds one opens, at every depth.
    fn open_at(&mut self, bytes: Vec<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(snapshot) = self.folded.snapshot.clone() else {
            return;
        };
        if !self.same_words(&snapshot) {
            return;
        }
        let (len, drawn) = (self.note.read().source().len(), self.drawn_window());
        let opened = snapshot
            .folds
            .update(|folds| folds.open_points(bytes, len, &drawn));
        if opened {
            cx.notify();
            window.refresh();
        }
    }

    /// A press on a heading's fold control (the start of its line): an open section folds, a
    /// folded one opens.
    fn fold_press(&mut self, line: usize, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if open {
            self.close(line, window, cx);
        } else if let Some(snapshot) = &self.folded.snapshot {
            snapshot.folds.update(|folds| folds.open(line));
        }
        cx.notify();
        window.refresh();
    }

    /// The section whose heading's line starts at `line` folds, in the words this view drew;
    /// only when the owner says it did, a caret of this view inside it goes to the end of the
    /// heading line, so no typed word goes into hidden words. True when it folded.
    fn close(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(snapshot) = self.folded.snapshot.clone() else {
            return false;
        };
        if !self.same_words(&snapshot) {
            return false;
        }
        if !snapshot.folds.update(|folds| folds.fold(&snapshot, line)) {
            return false;
        }
        let len = self.note.read().source().len();
        let heading = snapshot.folds.read(|folds| {
            let fold = folds.folds().iter().find(|fold| fold.line.start == line)?;
            let selection = self.note.read().selection()?;
            fold.holds(selection.range(), len).then_some(fold.line.end)
        });
        if let Some(at) = heading {
            self.note
                .program(window, cx, |model| model.set_selection(model.caret(at)));
        }
        // The caret was moved for this fold: the check does not open it again.
        self.folded.checked = Some(self.checked_now(&snapshot));
        true
    }

    /// Ctrl+Shift+[ folds the innermost section whose heading this view draws and whose heading
    /// line or words hold the caret; Ctrl+Shift+] opens the fold of the heading line the caret
    /// is on. Nothing moves when nothing folds (a heading with no words under it). True when a
    /// fold changed.
    pub(in crate::gui::kit::note_editor) fn fold_key(
        &mut self,
        fold: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (Some(selection), Some(snapshot)) =
            (self.note.read().selection(), self.folded.snapshot.clone())
        else {
            return false;
        };
        if !self.same_words(&snapshot) {
            return false;
        }
        let caret = selection.head.get();
        let done = if fold {
            // The headings are read here, for the key, once for these words.
            let headings = snapshot.headings();
            let drawn = self.drawn_window();
            let inner = headings
                .as_slice()
                .iter()
                .enumerate()
                .take_while(|(_, heading)| heading.lines.start <= caret)
                .filter(|(at, heading)| {
                    let words = &snapshot.words;
                    let line_end =
                        heading.lines.end - usize::from(words[..heading.lines.end].ends_with('\n'));
                    let end = headings.section_end(*at);
                    drawn.start <= heading.lines.start
                        && line_end <= drawn.end
                        && (caret < end || (caret == end && end == words.len()))
                })
                .map(|(_, heading)| heading.lines.start)
                .last();
            inner.is_some_and(|line| self.close(line, window, cx))
        } else {
            let on = snapshot.folds.read(|folds| {
                folds
                    .folds()
                    .iter()
                    .find(|fold| fold.line.start <= caret && caret <= fold.line.end)
                    .map(|fold| fold.line.start)
            });
            on.is_some_and(|line| snapshot.folds.update(|folds| folds.open(line)))
        };
        cx.notify();
        done
    }
}
