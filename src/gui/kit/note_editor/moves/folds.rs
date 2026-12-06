//! Heading folds in Write: each view of a note asks the note's one fold owner
//! (`splat_content_ui::note_editor::folds::NoteFolds`, given by the host, `NoteEditor::folds`),
//! so a fold made in one view shows in every view of the note that draws its heading.
//!
//! Per frame the view compares revisions only (`Kept`): the owner follows the draft
//! (`NoteFolds::follow`, O(1) when nothing changed), and the marks the Reader draws are made again
//! only for other words, other folds or another window. A move of this view's selection opens
//! every fold it enters or crosses (`NoteFolds::open_at`); a fold made while this view's caret
//! is inside it and that this view hides (a press here, or in another view) puts the caret at
//! the end of its heading line, so no typed word goes into a hidden body. The find's words open each fold whose body
//! holds a match, once for each query and each change of the words or the folds.
use super::NoteState;
use crate::design::memo::Revised;
use crate::gui::kit::find::FindHandle;
use crate::gui::kit::markdown::{HeadingFolds, HeadingMark};
use gpui::{Context, Entity, Window};
use splat_content_ui::note_editor::Selection;
use splat_content_ui::note_editor::folds::{
    HeadingKey, HeadingSection, NoteFolds, heading_sections,
};
use splat_content_ui::note_editor::history::Snapshot;
use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;

/// What a view keeps of its note's folds between frames, each by the revisions it was made for.
#[derive(Default)]
pub(in crate::gui::kit::note_editor) struct Kept {
    /// The note's sections, for the model's words of one revision (`heading_sections`).
    sections: Option<(
        splat_content_ui::note_editor::Revision,
        Rc<[HeadingSection]>,
    )>,
    /// The marks the Reader draws, for the words, the folds and the window.
    marks: Option<(MarksFor, Rc<Revised<Vec<HeadingMark>>>)>,
    /// The words and the selection whose folds were last opened (`open_entered`), and the
    /// folds' revision seen then.
    checked: Option<(splat_content_ui::note_editor::Revision, Option<Selection>)>,
    folds_seen: u64,
    /// The find's query, the words and the folds it last opened folds for.
    found: Option<(
        crate::design::memo::Revision,
        splat_content_ui::note_editor::Revision,
        u64,
    )>,
}

type MarksFor = (splat_content_ui::note_editor::Revision, u64, Range<usize>);

impl NoteState {
    /// The host's owner of the note's folds, when it gives one: else the view keeps its own.
    pub(in crate::gui::kit::note_editor) fn fold_owner(
        &mut self,
        folds: Option<Entity<NoteFolds>>,
    ) {
        if let Some(folds) = folds
            && folds != self.folds
        {
            self.folds = folds;
            self.folded = Kept::default();
        }
    }

    /// The owner follows the draft, then this view opens the folds its selection or the find
    /// reaches, and gives the Reader its marks. One revision compare each on a quiet frame.
    pub(in crate::gui::kit::note_editor) fn keep_folds(
        &mut self,
        snapshot: &Snapshot,
        find: Option<&FindHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> HeadingFolds {
        self.folds.update(cx, |folds, _| folds.follow(snapshot));
        // The folds are of the draft's words: the model's are those only while no edit waits.
        let same_words = self.cache.is_some()
            && self.folds.read(cx).at() == self.cache
            && !self.note.has_edits();
        if same_words {
            self.open_found(find, cx);
            self.open_entered(window, cx);
        }
        let marks = self.heading_marks(cx);
        let state = cx.entity();
        HeadingFolds {
            marks,
            on_press: Rc::new(move |key, open, window, cx| {
                state.update(cx, |state, cx| state.fold_press(key, open, window, cx));
            }),
        }
    }

    /// The window of the note this view draws, bytes of the whole note.
    fn drawn_window(&self) -> Range<usize> {
        let window = self.note.read().window();
        window.start().get()..window.end().get()
    }

    /// A move of this view's selection on the same words (a key, a press, a jump, a find's
    /// match) opens every fold it enters or crosses, also one another view hides: the fold is
    /// the note's. A selection that only went with changed words (an edit elsewhere) opens
    /// nothing; an edit that touches a fold opens it by itself (`NoteFolds::follow`). A fold
    /// made while this view's selection is in it, and that this view hides (a press here, a
    /// press in another view), puts the caret at the end of its heading line.
    fn open_entered(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let model = self.note.read();
        let now = (model.revision(), model.selection());
        let (len, drawn) = (model.source().len(), self.drawn_window());
        let before = self.folded.checked.replace(now);
        if let (Some((words, was)), Some(selection)) = (before, now.1)
            && words == now.0
            && was != now.1
        {
            self.folds
                .update(cx, |folds, _| folds.open_at(selection.range(), len));
        }
        let folds_now = self.folds.read(cx).revision();
        if self.folded.folds_seen != folds_now
            && let Some(selection) = now.1
        {
            let heading = self
                .folds
                .read(cx)
                .hidden(drawn)
                .into_iter()
                .find(|fold| fold.holds(selection.range(), len))
                .map(|fold| fold.line.end);
            if let Some(at) = heading {
                self.note
                    .program(window, cx, |model| model.set_selection(model.caret(at)));
                let model = self.note.read();
                self.folded.checked = Some((model.revision(), model.selection()));
            }
        }
        self.folded.folds_seen = folds_now;
    }

    /// The find's words open each fold this view hides whose body holds a match: once for each
    /// query, words and folds.
    fn open_found(&mut self, find: Option<&FindHandle>, cx: &mut Context<Self>) {
        let Some(query) = find.and_then(FindHandle::query) else {
            self.folded.found = None;
            return;
        };
        let model = self.note.read();
        let now = (
            query.revision(),
            model.revision(),
            self.folds.read(cx).revision(),
        );
        if self.folded.found == Some(now) {
            return;
        }
        let words = model.source();
        let found: Vec<HeadingKey> = self
            .folds
            .read(cx)
            .hidden(self.drawn_window())
            .into_iter()
            .filter(|fold| !query.matches(words, fold.body.clone()).is_empty())
            .map(|fold| fold.key)
            .collect();
        self.folds.update(cx, |folds, _| {
            for key in found {
                folds.open(key);
            }
        });
        let folds_now = self.folds.read(cx).revision();
        self.folded.found = Some((now.0, now.1, folds_now));
    }

    /// The note's sections for the model's words now: read once for each revision of them.
    fn sections(&mut self) -> Rc<[HeadingSection]> {
        let model = self.note.read();
        match &self.folded.sections {
            Some((at, sections)) if *at == model.revision() => sections.clone(),
            _ => {
                let sections: Rc<[HeadingSection]> = heading_sections(model.source()).into();
                self.folded.sections = Some((model.revision(), sections.clone()));
                sections
            }
        }
    }

    /// The marks the Reader draws: each heading in the window with words under it, folded when
    /// this view hides its body (`NoteFolds::hidden`). Made again only for other words, other
    /// folds or another window.
    fn heading_marks(&mut self, cx: &mut Context<Self>) -> Rc<Revised<Vec<HeadingMark>>> {
        let drawn = self.drawn_window();
        let now = (
            self.note.read().revision(),
            self.folds.read(cx).revision(),
            drawn.clone(),
        );
        if let Some((made, marks)) = &self.folded.marks
            && *made == now
        {
            return marks.clone();
        }
        let sections = self.sections();
        let hidden: HashSet<HeadingKey> = self
            .folds
            .read(cx)
            .hidden(drawn.clone())
            .into_iter()
            .map(|fold| fold.key)
            .collect();
        let words = self.note.read().source();
        let marks: Vec<HeadingMark> = sections
            .iter()
            .filter(|section| drawn.start <= section.line.start && section.line.end <= drawn.end)
            .filter(|section| {
                words
                    .get(section.body.clone())
                    .is_some_and(|body| !body.trim().is_empty())
            })
            .map(|section| HeadingMark {
                line: section.line.clone(),
                key: section.key,
                body: section.body.clone(),
                folded: hidden.contains(&section.key),
            })
            .collect();
        let marks = Rc::new(Revised::new(marks));
        self.folded.marks = Some((now, marks.clone()));
        marks
    }

    /// A press on a heading's fold control: an open section folds, a folded one opens.
    fn fold_press(
        &mut self,
        key: HeadingKey,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if open {
            self.fold(key, window, cx);
        } else {
            self.folds.update(cx, |folds, _| folds.open(key));
        }
        cx.notify();
    }

    /// The section headed by `key` folds, when the owner is of the words this view holds.
    fn fold(&mut self, key: HeadingKey, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let _ = window;
        let Some(revision) = self.cache.filter(|_| !self.note.has_edits()) else {
            return false;
        };
        let sections = self.sections();
        let Some(section) = sections.iter().find(|section| section.key == key) else {
            return false;
        };
        let words = self.note.read().source().to_owned();
        self.folds
            .update(cx, |folds, _| folds.fold(revision, &words, section))
    }

    /// Ctrl+Shift+[ folds the innermost section the caret is in whose heading this view draws,
    /// and puts the caret at the end of its heading line; Ctrl+Shift+] opens the fold of the
    /// heading the caret is on. True when a fold changed.
    pub(in crate::gui::kit::note_editor) fn fold_key(
        &mut self,
        fold: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(selection) = self.note.read().selection() else {
            return false;
        };
        let caret = selection.head.get();
        let drawn = self.drawn_window();
        let sections = self.sections();
        let drawn_heading = |section: &&HeadingSection| {
            drawn.start <= section.line.start && section.line.end <= drawn.end
        };
        let done = if fold {
            let inner = sections
                .iter()
                .filter(drawn_heading)
                .filter(|section| section.line.start <= caret && caret <= section.body.end)
                .filter(|section| !self.folds.read(cx).is_folded(section.key))
                .max_by_key(|section| section.line.start)
                .cloned();
            match inner {
                Some(section) => {
                    let at = section.line.end;
                    self.note
                        .program(window, cx, |model| model.set_selection(model.caret(at)));
                    self.folded.checked = {
                        let model = self.note.read();
                        Some((model.revision(), model.selection()))
                    };
                    self.fold(section.key, window, cx)
                }
                None => false,
            }
        } else {
            let on = sections
                .iter()
                .find(|section| section.line.start <= caret && caret <= section.line.end)
                .map(|section| section.key);
            on.is_some_and(|key| self.folds.update(cx, |folds, _| folds.open(key)))
        };
        cx.notify();
        done
    }
}
