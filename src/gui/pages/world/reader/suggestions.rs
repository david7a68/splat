//! A searchable list of saved spellings inside a World text field.
use super::{Host, SplatRoot, kit};
use crate::world::{FieldDraft, InlineField, Suggestions};
use gpui::{AnyElement, Context, ElementId, IntoElement, Window};
use std::ops::Range;
use uuid::Uuid;

#[derive(Clone, Copy)]
pub(super) enum Target<'a> {
    Field(&'a FieldDraft),
    RelationshipName,
}

impl Target<'_> {
    fn field(self) -> InlineField {
        match self {
            Self::Field(draft) => draft.field,
            Self::RelationshipName => InlineField::Relationships,
        }
    }

    pub(super) fn id(self, host: Host, note: Uuid) -> ElementId {
        let key = match self {
            Self::Field(draft) => draft.field.key(),
            Self::RelationshipName => "relationship-name",
        };
        host.id(format!("world-suggestions-{note}-{key}"))
    }

    pub(super) fn render(
        self,
        owner: (Host, Uuid),
        index: &crate::lookup::ContentIndex,
        label: &'static str,
        mut field: kit::TextField,
        window: &mut Window,
        cx: &mut Context<SplatRoot>,
    ) -> AnyElement {
        let key = self.field();
        let edit = field.search_edit(window, cx);
        let (host, note) = owner;
        let Some(values) = index.field_suggestions(key) else {
            return field.into_any_element();
        };
        let suggestion = match self {
            Self::Field(draft) => Some(draft.suggestion(edit.caret(cx))),
            Self::RelationshipName => None,
        };
        let filter = suggestion
            .as_ref()
            .map_or(edit.words.as_ref(), |plan| plan.filter());
        let partial = (!filter.is_empty()
            && key != InlineField::Relationships
            && index
                .position(note)
                .is_some_and(|at| values.only_on(&index.items[at], key, filter)))
        .then(|| filter.to_owned());
        let current = edit.words.trim();
        let chosen = (partial.is_none() && values.contains(current)).then(|| current.to_owned());
        let source = Existing { key, partial };
        kit::Picker::new(self.id(host, note), label, source, cx)
            .chosen(edit.words.clone(), chosen)
            .in_field(field, filter.to_owned())
            .wide_rows(super::values::FIELD_WIDTH)
            .on_pick(move |root, pick, window, cx| {
                if let kit::Pick::Row(value) = pick {
                    let reader = host.reader(root);
                    if reader.showing() != Some(note) {
                        return kit::Answer::Took;
                    }
                    let words = match &suggestion {
                        Some(plan) => {
                            if reader.field_words(key) != Some(edit.words.as_ref()) {
                                return kit::Answer::Took;
                            }
                            let Some(words) = reader.suggest_field(key, plan, value) else {
                                return kit::Answer::Took;
                            };
                            words
                        }
                        None => value,
                    };
                    edit.replace(words, window, cx);
                }
                kit::Answer::Took
            })
            .into_any_element()
    }
}

struct Existing {
    key: InlineField,
    partial: Option<String>,
}

impl kit::PickerSource<SplatRoot> for Existing {
    type Key = String;
    type Matches = Suggestions;
    type Revision = Option<u64>;

    fn revision(&self, root: &SplatRoot) -> Self::Revision {
        root.app.lookup.index().map(|index| index.generation())
    }

    fn find(&self, root: &SplatRoot, words: &str) -> Self::Matches {
        root.app
            .lookup
            .index()
            .and_then(|index| {
                index
                    .field_suggestions(self.key)
                    .map(|list| list.matching(words))
            })
            .unwrap_or_default()
    }

    fn count(&self, found: &Self::Matches) -> usize {
        found.len()
    }

    fn preselect(&self, _: &SplatRoot, found: &Suggestions, _: &str) -> Option<usize> {
        // Keep the spelling available, but Enter should still take the completion.
        let skip = found.len() > 1 && self.partial.as_deref() == Some(found.words(0));
        Some(usize::from(skip))
    }

    fn suggests(&self, _: &SplatRoot) -> bool {
        true
    }

    fn rows(
        &self,
        _: &SplatRoot,
        found: &Suggestions,
        range: Range<usize>,
    ) -> Vec<kit::PickerRow<String>> {
        range
            .map(|row| {
                let words = found.words(row);
                kit::PickerRow {
                    key: words.to_owned(),
                    words: words.to_owned().into(),
                    detail: None,
                }
            })
            .collect()
    }

    fn position(&self, _: &SplatRoot, found: &Suggestions, key: &String) -> Option<usize> {
        found.position(key)
    }
}
