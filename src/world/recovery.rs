//! Pending reader work is independent in World and Lookup. Both use the same store
//! for body text, which World checkpoints once. Restoring a form never invokes its act.
use super::{
    Adding, GoneLog, InlineDraft, JoinOwner, LogSource, Reader, edit::EditDraft, next_order,
};
use crate::{lookup::ContentIndex, persistence::Campaign};
use splat_content::recovery::Drafts;
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(serde::Serialize, serde::Deserialize)]
struct ReaderDraft<Form = EditDraft> {
    forms: BTreeMap<Uuid, Form>,
    statuses: BTreeMap<Uuid, InlineDraft>,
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

impl Reader {
    fn current_inline(&self) -> Option<(Uuid, InlineDraft)> {
        self.inline_unsaved().then_some(())?;
        Some((self.showing?, self.inline.clone()?))
    }

    pub(super) fn keep_inline(&mut self) {
        if let Some((id, draft)) = self.current_inline() {
            self.inline_drafts.insert(id, draft);
        }
    }

    pub(super) fn resume_inline(&mut self, id: Uuid, entry: Option<&splat::content::Entry>) {
        self.inline = self.inline_drafts.remove(&id).filter(|draft| {
            entry.is_none_or(|entry| draft.words.trim() != draft.field.read(entry).trim())
        });
    }

    /// An inline draft whose field vanished must not keep the campaign locked.
    fn missing_statuses(&mut self, campaign: Uuid, index: &ContentIndex) {
        if let Some(id) = self.showing
            && self.inline_unsaved()
            && index.position(id).is_none()
        {
            self.keep_inline();
            self.inline = None;
        }
        self.inline_drafts.retain(|id, status| {
            if index.position(*id).is_some() {
                return true;
            }
            self.held.gone_log_lines.push(super::GoneLog {
                field: match status.field {
                    super::InlineField::Status => super::GoneField::Status,
                    super::InlineField::When => super::GoneField::When,
                    super::InlineField::Until => super::GoneField::Until,
                    field => super::GoneField::Detail(field),
                },
                id: super::next_order(),
                campaign,
                name: std::mem::take(&mut status.name),
                words: std::mem::take(&mut status.words),
            });
            false
        });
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
                    self.edits.insert(id, edit);
                }
            }
            self.inline_drafts.extend(saved.statuses);
            if let Some(id) = self.showing
                && !self.inline_unsaved()
            {
                let entry = index.and_then(|index| Some(&index.items[index.position(id)?].entry));
                self.resume_inline(id, entry);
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
        let work = ReaderDraft {
            forms: self
                .edits
                .iter()
                .filter(|(_, form)| form.campaign == campaign && form.dirty())
                .map(|(&id, form)| (id, form))
                .collect(),
            statuses: self
                .inline_drafts
                .iter()
                .map(|(&id, draft)| (id, draft.clone()))
                .chain(self.current_inline())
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
        let any = !work.forms.is_empty()
            || !work.statuses.is_empty()
            || !work.logs.is_empty()
            || !work.gone.is_empty()
            || !work.types.is_empty()
            || !work.adding.is_empty();
        draft.changes(drafts, any, || work);
    }
}
