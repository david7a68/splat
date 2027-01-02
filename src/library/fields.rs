//! The open creature, spell or item in a form. The form changes the words of the draft, so its
//! Save, its Discard and its kept copy are those of the Markdown.
use super::*;
use crate::design::memo::{Memo, Revised};
use splat::content::form;
use std::collections::BTreeMap;
use std::ops::Range;

/// The editor of an entry that has a form.
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum EditAs {
    #[default]
    Form,
    Markdown,
    /// This entry only: the DM went to a line that is not in the form, or the form cannot read it.
    Line,
}

/// What the words of the draft do not say about the form.
#[derive(Default)]
pub(super) struct Fields {
    pub edit_as: EditAs,
    typed: Option<Typed>,
    /// The words of each field that its table cannot hold. The draft is not whole without them.
    pub refused: Revised<BTreeMap<String, String>>,
    pub comparison: Memo<(Revision, Revision), Arc<str>>,
    prose: Kept<Revision, Option<Range<usize>>>,
}

impl Fields {
    fn set_refused(&mut self, label: &str, words: Option<String>) -> bool {
        if self.refused.get(label) == words.as_ref() {
            return false;
        }
        self.refused.revise(|refused| {
            match words {
                Some(words) => refused.insert(label.to_owned(), words),
                None => refused.remove(label),
            };
            design::memo::Changed::Yes
        });
        true
    }

    /// The file has the draft now. The next key in the same field changes these words. An empty
    /// score keeps the words from before it, so a new score still finds what the old one gave.
    pub fn saved(&mut self, now: Arc<str>) {
        let follows = |typed: &Typed| typed.words.is_empty() && form::is_ability(typed.label);
        if let Some(typed) = self.typed.as_mut().filter(|typed| !follows(typed)) {
            typed.before = now;
        }
    }

    /// What only the Markdown can show does not choose the editor of the next entry.
    pub fn leave_line(&mut self) {
        if self.edit_as == EditAs::Line {
            self.edit_as = EditAs::Form;
        }
    }
}

/// The words in the field that the DM changed last, with the draft from before its first change.
struct Typed {
    label: &'static str,
    words: String,
    before: Arc<str>,
    revision: Revision,
}

/// Where the keyboard goes in the form.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FormFocus {
    Field(&'static str),
    /// The words below the fields, at this place or where the caret was.
    Words(Option<usize>),
}

/// How the open entry can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Read,
    Form,
    Markdown,
}

fn field_object(path: &Path, label: &str) -> String {
    format!("field {label} {}", path.display())
}

fn cell(text: &str, label: &str) -> Option<String> {
    form::fields(text)
        .into_iter()
        .find(|field| field.label == label)
        .map(|field| field.value)
}

impl Library {
    fn has_form(&self) -> bool {
        let sound = self.open_note().is_some_and(|note| note.error.is_none());
        let editable = sound && self.editable() && self.disk.is_none();
        editable && self.parsed().is_some_and(|draft| !draft.fields.is_empty())
    }

    /// The editor of the open entry is the form.
    pub fn opens_form(&self) -> bool {
        self.fields.edit_as == EditAs::Form && self.has_form()
    }

    pub fn mode(&self) -> Mode {
        match self.source {
            false => Mode::Read,
            true if self.opens_form() => Mode::Form,
            true => Mode::Markdown,
        }
    }

    pub fn modes(&self) -> &'static [(Mode, &'static str)] {
        const READ: (Mode, &str) = (Mode::Read, "Read");
        const MARKDOWN: (Mode, &str) = (Mode::Markdown, "Markdown");
        match self.has_form() {
            true => &[READ, (Mode::Form, "Edit"), MARKDOWN],
            false => &[READ, MARKDOWN],
        }
    }

    /// The DM chose how the entry shows. The next entries with a form open in the same editor.
    pub fn show_as(&mut self, mode: Mode) {
        if self.mode() == mode {
            return;
        }
        match mode {
            Mode::Read => {}
            Mode::Form => self.fields.edit_as = EditAs::Form,
            Mode::Markdown if self.has_form() => self.fields.edit_as = EditAs::Markdown,
            Mode::Markdown => {}
        }
        if self.source && mode != Mode::Read {
            self.focus = Some(Focus::Kept);
        }
        self.set_source(mode != Mode::Read);
    }

    /// An entry that opened as Markdown stays so when a Save makes it readable for the form.
    pub(super) fn keep_markdown(&mut self) {
        if self.fields.edit_as == EditAs::Form && !self.has_form() {
            self.fields.edit_as = EditAs::Line;
        }
    }

    /// Put the keyboard on a line: in its field of the form, or else in the Markdown.
    pub(super) fn focus_line(&mut self, line: usize) {
        let fields = self.parsed().filter(|_| self.mode() == Mode::Form);
        let here = |field: &form::Field| field.line == Some(line) && field.whole;
        if fields.is_some_and(|draft| !draft.fields.iter().any(here)) {
            self.fields.edit_as = EditAs::Line;
        }
        self.focus = Some(Focus::Line(line));
    }

    /// Where the keyboard goes now, if something asked for it.
    pub fn take_form_focus(&mut self) -> Option<FormFocus> {
        let focus = self.focus.take()?;
        let draft = self.parsed()?;
        let mut fields = draft.fields.iter();
        let field = match focus {
            Focus::Kept | Focus::Body => {
                let typed = self.fields.typed.as_ref();
                let typed = typed.filter(|typed| typed.revision == self.draft.revision());
                typed.and_then(|typed| fields.find(|field| field.label == typed.label))
            }
            Focus::Line(line) => fields.find(|field| field.line == Some(line)),
            Focus::Gap(gap) => match fields.find(|field| field.label == gap) {
                None => {
                    let at = self.caret(focus)?;
                    let start = self.words_place()?.start;
                    return Some(FormFocus::Words(at.checked_sub(start)));
                }
                field => field,
            },
        };
        let field = field.or_else(|| draft.fields.first())?;
        Some(FormFocus::Field(field.label))
    }

    /// What the DM typed in a field, and whether the table cannot hold it.
    pub fn typed(&self, label: &str) -> Option<(&str, bool)> {
        if let Some(words) = self.fields.refused.get(label) {
            return Some((words, true));
        }
        let typed = self.typed_now(label)?;
        Some((&typed.words, false))
    }

    fn typed_now(&self, label: &str) -> Option<&Typed> {
        let typed = self.fields.typed.as_ref()?;
        (typed.label == label && typed.revision == self.draft.revision()).then_some(typed)
    }

    pub fn set_field(&mut self, label: &'static str, words: &str) {
        if self.typed_now(label).is_none()
            && let Some(file) = self.open_file()
        {
            self.acts.end(field_object(&file, label));
        }
        let before = match self.typed_now(label) {
            Some(typed) => Arc::clone(&typed.before),
            None => self.draft.shared(),
        };
        let text = form::with(&before, label, words);
        // The table has all the words of the field or none, so no part of them stays after a discard.
        self.edit_draft(text.as_deref().unwrap_or(&before));
        self.refuse_words(label, text.is_none().then(|| words.to_owned()));
        self.fields.typed = Some(Typed {
            label,
            words: words.to_owned(),
            before,
            revision: self.draft.revision(),
        });
    }

    fn refuse_words(&mut self, label: &str, words: Option<String>) {
        if self.fields.set_refused(label, words)
            && let Some(file) = self.open_file()
        {
            self.acts.changed(entry::draft_object(&file));
        }
    }

    /// The draft starts again from these words.
    pub(super) fn start_draft(&mut self, words: impl Into<String>) {
        self.draft_check = None;
        self.draft_origin = entry::DraftOrigin::Catalogue;
        self.fields.refused = Revised::default();
        self.fields.comparison.forget();
        self.draft.replace(words);
    }

    /// The words that a table cannot hold and that no field on the page shows.
    pub fn words_outside(&self) -> Vec<(String, String)> {
        let form = self.parsed().filter(|_| self.mode() == Mode::Form);
        let shown = |label: &str| {
            let mut fields = form.iter().flat_map(|draft| &draft.fields);
            fields.any(|field| field.label == label)
        };
        let refused = self.fields.refused.iter();
        let outside = refused.filter(|(label, _)| !shown(label));
        outside
            .map(|(label, words)| (label.clone(), words.clone()))
            .collect()
    }

    /// Leave out the words of a field that its table cannot hold.
    pub fn drop_words(&mut self, label: &str) {
        let Some(words) = self.fields.refused.get(label).cloned() else {
            return;
        };
        let Some(file) = self.open_file() else { return };
        self.refuse_words(label, None);
        self.fields.typed.take_if(|typed| typed.label == label);
        let Some(note) = self.open_note() else { return };
        let name = self.draft_name(note);
        let said = format!("Discarded the words in “{label}” in {name}.");
        let undo = format!("Undo discard of {label} in {name}");
        let label = label.to_owned();
        let value = cell(&self.draft, &label);
        let (mut expected, mut replacement) = (None, Some(words));
        self.remember_edit(
            field_object(&file, &label),
            said,
            undo,
            move |text, refused| {
                if refused.get(&label) != expected.as_ref() || cell(text, &label) != value {
                    return false;
                }
                std::mem::swap(&mut expected, &mut replacement);
                match &expected {
                    Some(words) => refused.insert(label.clone(), words.clone()),
                    None => refused.remove(&label),
                };
                true
            },
        );
    }

    /// The place of the words below the fields. It stays while the DM writes there, whatever the
    /// words are.
    fn words_place(&mut self) -> Option<Range<usize>> {
        let make = |_: &_| form::prose(&self.draft);
        kept(&mut self.fields.prose, self.draft.revision(), make).clone()
    }

    pub fn form_words(&mut self) -> String {
        let place = self.words_place();
        place.map_or_else(String::new, |place| self.draft.as_str()[place].to_owned())
    }

    pub fn set_form_words(&mut self, words: &str) {
        let Some(place) = self.words_place() else {
            return;
        };
        let (text, place) = form::with_prose(&self.draft, place, words);
        self.edit_draft(&text);
        self.fields.prose = Some((self.draft.revision(), Some(place)));
    }
}
