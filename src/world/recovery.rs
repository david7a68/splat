//! Pending reader work is independent in World and Lookup. Both use the same store
//! for body text, which World checkpoints once. Restoring a form never invokes its act.
use super::{
    Adding, GoneLog, InlineDraft, JoinOwner, LogSource, Reader, edit::EditDraft, next_order,
};
use crate::{lookup::ContentIndex, persistence::Campaign};
use splat_content::recovery::Drafts;
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(PartialEq)]
pub(super) struct ReaderStamp {
    fields: Vec<(Uuid, u64)>,
    other: Option<serde_json::Value>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ReaderDraft<Form = EditDraft> {
    forms: BTreeMap<Uuid, Form>,
    #[serde(alias = "statuses", deserialize_with = "read_fields")]
    fields: Vec<(Uuid, InlineDraft)>,
    #[serde(default)]
    creations: Vec<(Uuid, String, super::model::FieldCreation)>,
    logs: BTreeMap<Uuid, SavedLog>,
    gone: Vec<(super::GoneField, String, String)>,
    types: BTreeMap<Uuid, String>,
    adding: Vec<(JoinOwner, Adding)>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct SavedLog {
    name: String,
    words: String,
    #[serde(rename = "scene")]
    source: LogSource,
    stamp: Option<super::LogStamp>,
    from: Option<Uuid>,
    check: Option<LogCheck>,
}

/// A crash can follow Add before the draft file catches up. Count exact copies of
/// this stamped line in this note's Log, so a deliberate repeat survives a restart.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct LogCheck {
    path: String,
    line: String,
    before: usize,
}

impl LogCheck {
    fn count(campaign: &Campaign, id: Uuid, path: &str, line: &str) -> Option<usize> {
        let file = super::file_fault::read_note(&campaign.path, path).ok()?;
        if splat::content::file_id(&file).whole() != Some(id) {
            return None;
        }
        let log = super::lines::log_range(&file).map_or("", |range| &file[range]);
        Some(
            log.lines()
                .filter(|row| row.strip_prefix("- ") == Some(line))
                .count(),
        )
    }
}

// Convert the one-field checkpoint on its first read. Every subsequent
// checkpoint stores all the drafts, with each field's original value.
fn read_fields<'de, D: serde::Deserializer<'de>>(
    data: D,
) -> Result<Vec<(Uuid, InlineDraft)>, D::Error> {
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Saved {
        Fields(Vec<(Uuid, InlineDraft)>),
        ByNote(BTreeMap<Uuid, InlineDraft>),
    }
    match serde::Deserialize::deserialize(data)? {
        Saved::Fields(fields) => Ok(fields),
        Saved::ByNote(fields) => Ok(fields.into_iter().collect()),
    }
}

impl Reader {
    /// An inline draft whose field vanished must not keep the campaign locked.
    fn missing_statuses(&mut self, campaign: Uuid, index: &ContentIndex) {
        let gone: Vec<_> = self
            .inline
            .drafts
            .keys()
            .copied()
            .filter(|id| index.position(*id).is_none())
            .collect();
        for id in gone {
            for status in self.inline.gone(id).into_iter().filter(InlineDraft::dirty) {
                self.held.gone_log_lines.push(super::GoneLog {
                    field: match status.field {
                        super::InlineField::Status => super::GoneField::Status,
                        super::InlineField::When => super::GoneField::When,
                        super::InlineField::Until => super::GoneField::Until,
                        field => super::GoneField::Detail(field),
                    },
                    id: super::next_order(),
                    campaign,
                    name: status.name,
                    words: status.words,
                });
            }
        }
    }

    /// Only open drafts, by stable note id. No walk of the campaign or its index.
    pub fn recover(
        &mut self,
        drafts: &mut Drafts,
        key: splat_content::recovery::Kind,
        active: &Campaign,
        index: Option<&ContentIndex>,
    ) {
        let campaign = active.id;
        let index = index.filter(|index| index.campaign.as_ref().is_some_and(|c| c.id == campaign));
        let note_path = |id| {
            let index = index?;
            Some(index.items[index.position(id)?].entry.path.as_str())
        };
        let (draft, draft_work) = drafts.claim::<ReaderDraft>(&self.draft_editor, key);
        if let Some(saved) = draft_work {
            for (id, edit) in saved.forms {
                if edit.campaign == campaign && !self.edits.contains_key(&id) {
                    self.start_review(id, edit);
                }
            }
            for (id, field) in saved.fields {
                self.inline.insert(id, field);
            }
            for (id, key, draft) in saved.creations {
                if let Some(&key) = super::CREATION_FIELDS.iter().find(|&&field| field == key) {
                    self.creations.entry((id, key)).or_insert(draft);
                }
            }
            if let Some(position) = self.showing.and_then(|id| index?.position(id))
                && let Some(index) = index
            {
                self.resume_inline(&index.items[position].entry);
            }
            for (
                id,
                SavedLog {
                    name,
                    words,
                    source,
                    stamp,
                    from,
                    check,
                },
            ) in saved.logs
            {
                if let Some(checked) = &check
                    && LogCheck::count(
                        active,
                        id,
                        note_path(id).unwrap_or(&checked.path),
                        &checked.line,
                    )
                    .is_some_and(|now| now > checked.before)
                {
                    continue;
                }
                let open = self.held.log_fields.open((campaign, id));
                if open.field.words.is_empty() {
                    open.field.words = words;
                    open.name = name;
                    open.source = source;
                    open.stamp = stamp;
                    open.from = from;
                    open.check = check;
                }
            }
            self.held
                .gone_log_lines
                .retain(|gone| gone.campaign != campaign);
            self.held
                .gone_log_lines
                .extend(saved.gone.into_iter().map(|(field, name, words)| GoneLog {
                    id: next_order(),
                    field,
                    campaign,
                    name,
                    words,
                }));
            self.other_types.extend(saved.types);
            self.adding.extend(saved.adding);
        }
        if let Some(index) = index {
            self.missing_statuses(campaign, index);
            // Keep the proposal through a missing or duplicate source without locking
            // the campaign. A later load can make the same field available again.
            for (&(id, _), draft) in &mut self.creations {
                draft.source = index
                    .position(id)
                    .map(|at| &index.items[at])
                    .filter(|item| super::edit::editable(item, index))
                    .map(|item| item.entry.name.clone());
            }
        }
        let mut logs = BTreeMap::new();
        let keys: Vec<_> = self.held.log_fields.keys().copied().collect();
        for key @ (owner, id) in keys {
            let words = self.held.log_fields[&key].field.words.trim();
            if owner != campaign || words.is_empty() {
                continue;
            }
            let line = self.stamped_line(key, words);
            let open = self.held.log_fields.get_mut(&key).expect("open field");
            let line = match &open.source {
                LogSource::Reminder(reminder) => reminder.entry(&line),
                _ => line,
            };
            if let Some(path) = note_path(id)
                && open
                    .check
                    .as_ref()
                    .is_none_or(|check| check.line != line || check.path != path)
            {
                open.check = LogCheck::count(active, id, path, &line).map(|before| LogCheck {
                    path: path.to_owned(),
                    line,
                    before,
                });
            }
            logs.insert(
                id,
                SavedLog {
                    name: open.name.clone(),
                    words: open.field.words.clone(),
                    source: open.source.clone(),
                    stamp: open.stamp.clone(),
                    from: open.from,
                    check: open.check.clone(),
                },
            );
        }
        let mut work = ReaderDraft {
            forms: self
                .edits
                .iter()
                .filter(|(_, form)| form.campaign == campaign && form.dirty())
                .map(|(&id, form)| (id, form))
                .collect(),
            fields: Vec::new(),
            creations: self
                .creations
                .iter()
                .map(|(&(id, key), draft)| (id, key.to_owned(), draft.clone()))
                .collect(),
            logs,
            gone: self
                .gone_logs(campaign)
                .map(|gone| (gone.field, gone.name.clone(), gone.words.clone()))
                .collect(),
            types: self
                .other_types
                .iter()
                .map(|(&id, words)| (id, words.clone()))
                .collect(),
            adding: self
                .adding
                .iter()
                .map(|(&owner, form)| (owner, form.clone()))
                .collect(),
        };
        let other = !work.forms.is_empty()
            || !work.creations.is_empty()
            || !work.logs.is_empty()
            || !work.gone.is_empty()
            || !work.types.is_empty()
            || !work.adding.is_empty();
        let fields: Vec<_> = self.inline.unsaved().collect();
        if fields.is_empty() {
            draft.changes(drafts, other, || work);
            return;
        }
        // The same file slot also holds forms and log entries. Keep their
        // existing comparison separate from the potentially long field text.
        let metadata = other.then(|| serde_json::to_value(&work)).transpose();
        let key = fields
            .iter()
            .map(|(id, field)| (*id, field.revision))
            .collect();
        let capture = || {
            work.fields = fields
                .into_iter()
                .map(|(id, field)| (id, field.clone()))
                .collect();
            work
        };
        match metadata {
            Ok(other) => self.field_checkpoint.capture(
                draft,
                drafts,
                Some(ReaderStamp { fields: key, other }),
                capture,
            ),
            Err(_) => draft.update(drafts, capture()),
        }
    }
}
