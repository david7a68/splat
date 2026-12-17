//! Field edits belong to the reader. An external change to a text field or a draft recovered
//! with pending values waits for review. The note's text has its own autosave (`texts`).
#![warn(deprecated)] // Its old message functions are gone; the parent file still allows them.
use super::{
    Change, ChangeKind, Go, InlineField, Nav, Reader, link_name, picked_link, reference,
    world_field,
};
use crate::{
    design::{
        self,
        outcome::{Choice, Done, FaultMessage, Lost, MessageChoice, Messages, PaneFrame, Verb},
    },
    lookup::{ContentIndex, Item},
    persistence::Campaign,
    session_notes as sessions,
};
use serde_yaml_ng::Value;
use splat::content::{Entry, Fields as EntryFields, layout::Flag};
use uuid::Uuid;

pub(super) fn saved(name: &str, path: &str) -> String {
    format!("Saved “{name}” in {path}.")
}
/// The faint example in an empty Status field: the rule the value must follow.
pub const STATUS_HINT: &str = "E.g. alive";

/// Only the DM's own world entries change here. A shared identity must be fixed first.
pub fn editable(item: &Item, index: &ContentIndex) -> bool {
    item.entry.kind == "world"
        && item.is_private()
        && !index.duplicate_world.contains_key(&item.entry.path)
}

/// Plain notes in the campaign share the body editor, but have no structured fields.
/// A separate sessions folder can also supply notes from outside the campaign.
pub fn editable_text(item: &Item, index: &ContentIndex) -> bool {
    editable(item, index)
        || (item.is_world_note()
            && item.is_campaign_file()
            && crate::library::note_path_rule(&item.entry.path).is_none())
}

impl Reader {
    /// The result belongs to the source file. Let the same reader show its
    /// guarded Undo when the connection opens that source.
    pub fn link_mention(
        &mut self,
        campaign: &Campaign,
        source: &Item,
        target: &Item,
        patch: impl FnOnce(&str) -> Result<String, String>,
    ) -> bool {
        let entry = &source.entry;
        let result = self
            .held
            .texts
            .write(campaign, &entry.path, entry.id, |file| {
                let file = file.replace("\r\n", "\n");
                let (head, body) = split_text(&file, &entry.name).ok_or("The note changed.")?;
                Ok(format!("{head}{}", patch(body)?))
            })
            .and_then(|written| {
                written.change(
                    campaign.id,
                    &entry.path,
                    format!("Linked to {}.", target.entry.name),
                    ChangeKind::Edit,
                )
            });
        self.written(result, (source, campaign)).is_some()
    }
}

/// The front matter, and the title line that the reader shows as the entry's name, with the
/// blank lines around them. The rest is the text the DM edits.
pub fn split_text<'a>(file: &'a str, name: &str) -> Option<(&'a str, &'a str)> {
    let (front, body) =
        sessions::split_note(file).unwrap_or(("", file.trim_start_matches('\u{feff}')));
    // Use the name in these bytes after an outside rename. Plain notes
    // take their name from the file path and need no entry parse.
    let entry = if front.contains("splat_name") {
        Entry::parse("note.md", file).ok()
    } else {
        None
    };
    let name = entry.as_ref().map_or(name, |entry| entry.name.as_str());
    let text = editor_body(body, name);
    Some((&file[..file.len() - text.len()], text))
}

/// The index and the editor count passage offsets from the same first byte.
pub fn editor_body<'a>(body: &'a str, name: &str) -> &'a str {
    let mut text = body.trim_start_matches(['\r', '\n']);
    let end = text.find('\n').map_or(text.len(), |at| at + 1);
    if text[..end]
        .trim_end()
        .strip_prefix("# ")
        .is_some_and(|title| title.trim().eq_ignore_ascii_case(name.trim()))
    {
        text = text[end..].trim_start_matches(['\r', '\n']);
    }
    text
}

/// The note a value's link opens, as the reader finds it, else the note its key or id names.
pub(super) fn value_target(index: &ContentIndex, value: &Value) -> Option<usize> {
    index
        .world_value_target(value)
        .or_else(|| reference(value).and_then(|reference| index.position_of(&reference)))
}

/// A value's name as the reader shows it: the name of the note its link opens, else the words
/// written in the file.
pub(super) fn value_name(index: &ContentIndex, value: &Value, label: &str) -> String {
    value_target(index, value)
        .map(|at| index.items[at].entry.name.clone())
        .unwrap_or_else(|| {
            if super::empty_optional(value) {
                "not set".into()
            } else {
                link_name(value, label)
            }
        })
}

/// What the file keeps for a chosen entry: its key, or a link Obsidian can follow too.
pub(super) fn stored_value(index: &ContentIndex, mut value: Value) -> Value {
    if let Value::Mapping(fields) = &mut value {
        fields.remove("link");
    }
    reference(&value)
        .and_then(|r| index.position_of(&r))
        .map(|at| picked_link(index, at, false))
        .unwrap_or(value)
}

/// The form's values. The note's text is not one of them (`texts`).
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct Fields {
    #[serde(default)]
    field: InlineField,
    #[serde(rename = "status")]
    words: String,
    #[serde(default)]
    words_unread: Option<String>,
    creature: Option<Value>,
    place: Option<Value>,
    home: Option<Value>,
    groups: Vec<Value>,
    groups_unread: Option<super::fields::Unread>,
}

/// Which values differ from where the form began. Text fields ignore outer spaces.
struct Changed {
    words: bool,
    creature: bool,
    place: bool,
    home: bool,
    groups: bool,
}

impl Fields {
    fn of(entry: &Entry, field: InlineField) -> Self {
        let set = |key| {
            world_field(entry, key)
                .filter(|value| !value.is_null())
                .cloned()
        };
        Self {
            field,
            words: field.read(entry),
            words_unread: field.unread(entry).map(str::to_owned),
            creature: set("creature"),
            place: set("in"),
            home: set("home"),
            groups: super::part_of(entry).into_iter().cloned().collect(),
            groups_unread: super::fields::unread_groups(entry),
        }
    }

    /// Parse a file read from disk. Nothing, when it cannot be read as an entry.
    fn read(path: &str, file: &str, field: InlineField) -> Option<Self> {
        Entry::parse(path, file)
            .ok()
            .map(|entry| Self::of(&entry, field))
    }

    /// The groups Overwrite saves, from the form's start: the draft's additions and removals
    /// applied to the disk list. An unread disk list stays as it is.
    fn overwritten_groups(&self, draft: &Self, disk: &Self, index: &ContentIndex) -> Vec<Value> {
        if disk.groups_unread.is_some() {
            return disk.groups.clone();
        }
        super::merge_groups(index, &self.groups, &draft.groups, &disk.groups)
    }

    fn changed(&self, start: &Self) -> Changed {
        Changed {
            words: self.words.trim() != start.words.trim()
                || self.words_unread != start.words_unread,
            creature: self.creature != start.creature,
            place: self.place != start.place,
            home: self.home != start.home,
            groups: self.groups != start.groups,
        }
    }
}

/// Readers share the IDs of open forms, never the drafts. A Reload keeps a draft
/// for Undo but closes its form. Keep the set up to date as drafts enter and leave,
/// so sharing at the start of a frame needs no walk of either reader's drafts.
#[derive(Default)]
pub(super) struct EditForms {
    drafts: std::collections::HashMap<Uuid, EditDraft>,
    open: imbl::HashSet<Uuid>,
}

impl std::ops::Deref for EditForms {
    type Target = std::collections::HashMap<Uuid, EditDraft>;

    fn deref(&self) -> &Self::Target {
        &self.drafts
    }
}

impl EditForms {
    /// A discard can also appear on another note when its file is gone.
    /// Check the draft's own slot, including a backup held for Undo reload.
    pub(super) fn can_restore(
        &self,
        id: Uuid,
        draft: &EditDraft,
        campaign: &Campaign,
    ) -> Result<(), String> {
        super::owned(draft, campaign)?;
        if self.contains_key(&id) {
            return Err(format!("{} already has a field draft.", draft.name));
        }
        Ok(())
    }

    pub(super) fn insert(&mut self, id: Uuid, draft: EditDraft) {
        if draft.was_reloaded() {
            self.open.remove(&id);
        } else if !self.open.contains(&id) {
            self.open.insert(id);
        }
        self.drafts.insert(id, draft);
    }

    pub(super) fn remove(&mut self, id: &Uuid) -> Option<EditDraft> {
        let draft = self.drafts.remove(id)?;
        self.open.remove(id);
        Some(draft)
    }

    pub(super) fn leave_note(&mut self) {
        self.drafts.retain(|id, draft| {
            if draft.dirty() || draft.was_reloaded() {
                return true;
            }
            self.open.remove(id);
            false
        });
    }

    #[cfg(test)]
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }
}

/// One entry's form. A draft with changes stays while the DM reads other entries.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct EditDraft {
    /// The campaign whose note this is. Its Undo discard and its lost-note warning show only
    /// there: Lookup keeps its reader across a campaign change.
    pub campaign: Uuid,
    /// The note the form edits: its Save writes only while the file is this note.
    id: Uuid,
    pub name: String,
    path: String,
    /// The entry as the index read it, so a draft without changes can follow the file.
    #[serde(skip)]
    seen: (EntryFields, splat::content::SharedText, Vec<Flag>),
    /// A clean form follows these bytes. A recovered dirty form compares only its original
    /// fields (`start`), so a body edit does not stop it or get copied into recovery.
    #[serde(skip)]
    baseline: String,
    start: Fields,
    now: Fields,
    /// The file on disk, with its values, when it changed under the draft.
    #[serde(skip)]
    disk: Option<(String, Option<Fields>)>,
    /// The draft before Reload, with the values it started from (`start`, then `now`), until the
    /// DM edits again. The start lets a later Overwrite count only the DM's own changes.
    #[serde(skip)]
    reloaded: Option<(Fields, Fields)>,
    /// Overwrite kept the note's unread groups in place of the draft's group change.
    #[serde(skip)]
    groups_refused: bool,
    /// The notes a create row asked for, each with the stand-in value the form holds for it
    /// until Save makes the note (`NewNote::make`); a discarded form makes none.
    new_notes: Vec<(Value, super::NewNote)>,
}

/// What Save did.
enum Saved {
    /// The note changed on disk under the draft. The draft waits for the DM to choose.
    Waiting,
    /// The note on disk already reads as the draft would write it, so nothing was written. It
    /// holds that text.
    Unchanged(String),
    Written(Change),
}

/// Where a disk change under the draft stands.
enum Conflict {
    None,
    /// The DM chose their draft: save it now.
    Overwrite,
}

impl EditDraft {
    /// Reload replaced the draft, and it keeps what `Undo reload` brings back.
    pub(super) fn was_reloaded(&self) -> bool {
        self.reloaded.is_some()
    }

    /// `Undo reload`: the draft from before Reload.
    pub fn undo_reload(&mut self) {
        if let Some((_, previous)) = self.reloaded.take() {
            self.now = previous;
        }
    }

    pub(super) fn reload_file(&self, campaign: &Campaign) -> Option<(&str, &str)> {
        (self.campaign == campaign.id && self.was_reloaded())
            .then_some((&self.path, &self.baseline))
    }

    fn open(campaign: &Campaign, entry: &Entry) -> Result<Self, String> {
        let baseline = super::file_fault::read_note(&campaign.path, &entry.path)?;
        Self::from_file(campaign, entry, baseline, InlineField::Status)
    }

    fn from_file(
        campaign: &Campaign,
        entry: &Entry,
        baseline: String,
        field: InlineField,
    ) -> Result<Self, String> {
        let on_disk = Entry::parse(&entry.path, &baseline)?;
        let start = Fields::of(&on_disk, field);
        Ok(Self {
            campaign: campaign.id,
            id: entry.id,
            name: entry.name.clone(),
            path: entry.path.clone(),
            seen: (
                entry.fields.clone(),
                entry.body.clone(),
                entry.flags.clone(),
            ),
            baseline,
            now: start.clone(),
            start,
            disk: None,
            reloaded: None,
            groups_refused: false,
            new_notes: Vec::new(),
        })
    }

    /// Show the same comparison as a form where only the open text field changed.
    pub(super) fn inline_conflict(
        campaign: &Campaign,
        entry: &Entry,
        disk: &str,
        field: InlineField,
        start: &str,
        words: &str,
    ) -> Result<Self, String> {
        let mut draft = Self::from_file(campaign, entry, disk.to_owned(), field)?;
        draft.disk = Some((
            std::mem::take(&mut draft.baseline),
            Some(draft.start.clone()),
        ));
        start.clone_into(&mut draft.start.words);
        words.clone_into(&mut draft.now.words);
        draft.start.words_unread = None;
        draft.now.words_unread = None;
        Ok(draft)
    }

    /// Whether the form is where it began, all its values.
    fn now_is_start(&self) -> bool {
        self.now == self.start
    }

    /// The words the DM typed in the form, for `Copy draft text` of a draft whose
    /// note is gone.
    pub(super) fn typed(&self) -> &str {
        self.now.words.trim()
    }

    /// What the form's save row offers now. While the file changed on disk waits for the DM's
    /// choice, the comparison's two choices take the save row's place: there is no Save. Else
    /// Save works when the form has changes (an open Log line of the note says why it waits,
    /// and does not hold Save). The row draws from this, and Ctrl+S saves only on `Save`.
    pub fn save_offer(&self) -> SaveOffer {
        if self.disk.is_some() {
            SaveOffer::Choosing
        } else if self.dirty() {
            SaveOffer::Save
        } else {
            SaveOffer::NoChanges
        }
    }

    pub fn dirty(&self) -> bool {
        let changed = self.now.changed(&self.start);
        changed.words || changed.creature || changed.place || changed.home || changed.groups
    }

    /// The index read the entry again since the form saw it. Shared fields avoid a front
    /// matter comparison. Flags also change when repair removes an unread property.
    fn index_moved(&mut self, entry: &Entry) -> bool {
        if self.seen.2 != entry.flags {
            return true;
        }
        if std::ptr::eq::<serde_yaml_ng::Mapping>(&*self.seen.0, &*entry.fields)
            && self.seen.1 == entry.body
        {
            return false;
        }
        if *self.seen.0 == *entry.fields && self.seen.1 == entry.body {
            self.seen.0 = entry.fields.clone();
            return false;
        }
        true
    }

    /// Write every changed value in one write, with any unsaved words of the note's text
    /// (`texts::Texts::write`). Values changed on disk under the form are kept, and the draft
    /// waits for the DM to choose.
    fn save(
        &mut self,
        texts: &super::texts::Texts,
        campaign: &Campaign,
        index: &ContentIndex,
        log_as: Option<&str>,
    ) -> Result<Saved, String> {
        // A draft writes only into its own campaign's note.
        let campaign = super::owned(&*self, campaign)?.campaign();
        // The text Splat holds for the note: the file, with any unsaved words of its text.
        let disk = texts.whole(campaign, &self.path, self.id)?;
        let changed = self.now.changed(&self.start);
        // The form waits for the DM's choice only when what it edits changed under it: the
        // values on disk are no longer the ones it began from. An unread Status can
        // span several lines. The warning quotes only part of it, so a repair
        // also checks the exact file the DM reviewed before replacing that value.
        let theirs = Fields::read(&self.path, &disk, self.now.field);
        let moved = theirs.as_ref().is_none_or(|theirs| *theirs != self.start);
        let repair_changed =
            changed.words && self.start.words_unread.is_some() && disk != self.baseline;
        if moved || repair_changed {
            self.disk = Some((disk, theirs));
            return Ok(Saved::Waiting);
        }
        if changed.groups
            && let Some(unread) = &self.start.groups_unread
        {
            return Err(unread.reason.clone());
        }
        // The notes the form's create rows asked for, made now and set in place of their
        // stand-ins. A failure from here on names them, since they stay.
        let made = self.make_new_notes(texts, campaign, index)?;
        let kept = |error: String| {
            let files: Vec<&str> = made.iter().map(super::Created::path).collect();
            match files.as_slice() {
                [] => error,
                [file] => format!("{error} {file} was made and stays."),
                files => format!("{error} {} were made and stay.", files.join(", ")),
            }
        };
        // Each changed value, and a status, place or group that play changed with its Log line,
        // made from the bytes it patches (`set_value`), as it is outside the form.
        let mut after = disk.clone();
        let null = Value::Null;
        let text = self.now.field.value(&self.now.words).map_err(&kept)?;
        let groups = Value::Sequence(self.now.groups.clone());
        for (key, changed, now) in [
            (self.now.field.key(), changed.words, &text),
            (
                "creature",
                changed.creature,
                self.now.creature.as_ref().unwrap_or(&null),
            ),
            (
                "in",
                changed.place,
                self.now.place.as_ref().unwrap_or(&null),
            ),
            (
                "home",
                changed.home,
                self.now.home.as_ref().unwrap_or(&null),
            ),
            ("part_of", changed.groups, &groups),
        ] {
            if !changed {
                continue;
            }
            let stored = match now {
                Value::Sequence(groups) if key == "part_of" => Value::Sequence(
                    groups
                        .iter()
                        .cloned()
                        .map(|value| stored_value(index, value))
                        .collect(),
                ),
                Value::Null => Value::Null,
                value if key == self.now.field.key() => value.clone(),
                value => stored_value(index, value.clone()),
            };
            if let Some(next) = super::set_value(index, &after, key, now, stored, log_as)
                .map_err(&kept)?
                .after
            {
                after = next;
            }
        }
        // For example, Overwrite adds a group that Obsidian added too. A write and an Undo
        // would change nothing.
        if after == disk {
            return Ok(Saved::Unchanged(disk));
        }
        // The one World write: the values and any unsaved words of the note's text together.
        let written = texts
            .write(campaign, &self.path, self.id, |now| {
                if now == disk {
                    Ok(after)
                } else {
                    Err(crate::library::NOTE_CHANGED.as_str().into())
                }
            })
            .map_err(&kept)?;
        written
            .change(
                campaign.id,
                &self.path,
                saved(&self.name, &self.path),
                ChangeKind::Edit,
            )
            .map_err(&kept)
            .map(|change| Saved::Written(change.with_created(made)))
    }

    /// Make each note a create row asked for that the form still holds, and put its value in
    /// place of its stand-in. One that fails keeps its stand-in, and the ones not yet made stay
    /// asked for; the error names the notes already made.
    fn make_new_notes(
        &mut self,
        texts: &super::texts::Texts,
        campaign: &Campaign,
        index: &ContentIndex,
    ) -> Result<Vec<super::Created>, String> {
        let mut made = Vec::new();
        let asked = std::mem::take(&mut self.new_notes);
        let mut rest = asked.into_iter();
        while let Some((stand_in, note)) = rest.next() {
            let held = self.now.place.as_ref() == Some(&stand_in)
                || self.now.home.as_ref() == Some(&stand_in)
                || self.now.groups.contains(&stand_in);
            if !held {
                continue;
            }
            match note.make(texts, campaign, index) {
                Ok((value, created)) => {
                    for slot in [&mut self.now.place, &mut self.now.home] {
                        if slot.as_ref() == Some(&stand_in) {
                            *slot = Some(value.clone());
                        }
                    }
                    for group in &mut self.now.groups {
                        if *group == stand_in {
                            *group = value.clone();
                        }
                    }
                    made.push(created);
                }
                Err(error) => {
                    self.new_notes.push((stand_in, note));
                    self.new_notes.extend(rest);
                    let files: Vec<&str> = made.iter().map(super::Created::path).collect();
                    return Err(if files.is_empty() {
                        error
                    } else {
                        format!("{error} {} was made and stays.", files.join(", "))
                    });
                }
            }
        }
        Ok(made)
    }

    /// What Overwrite does to each field that differs between the draft and the note on disk.
    fn overwrite_effects(
        &self,
        theirs: &Fields,
        index: &ContentIndex,
    ) -> Vec<(&'static str, String)> {
        let changed = self.now.changed(&self.start);
        let named = |value: &Option<Value>, label: &str| {
            value
                .as_ref()
                .map_or_else(|| "not set".into(), |value| value_name(index, value, label))
        };
        // A link names the note it opens and `not set` is no value, so neither has marks. Status
        // words are the DM's own text, so they have curly marks (`status_effect` below).
        let effect = |draft_changed: bool, draft: String, disk: String| {
            if draft_changed {
                format!("Overwrite saves {draft} in place of {disk}.")
            } else {
                format!("Overwrite keeps {disk} from the note.")
            }
        };
        let mut effects = Vec::new();
        let status = |value: &str| {
            if value.trim().is_empty() {
                "not set".to_owned()
            } else {
                value.trim().to_owned()
            }
        };
        // The Read order: Stat block, In, Part of, then Status.
        for (label, draft_changed, now, disk) in [
            (
                "Stat block",
                changed.creature,
                &self.now.creature,
                &theirs.creature,
            ),
            ("Place", changed.place, &self.now.place, &theirs.place),
            ("Home base", changed.home, &self.now.home, &theirs.home),
        ] {
            if now != disk {
                effects.push((
                    label,
                    effect(draft_changed, named(now, label), named(disk, label)),
                ));
            }
        }
        if let Some(super::fields::Unread { line, .. }) = &theirs.groups_unread {
            effects.push((
                "Part of",
                format!("Overwrite keeps the note’s groups. They could not be read (line {line})."),
            ));
        } else if self.now.groups != theirs.groups {
            let saved = self.start.overwritten_groups(&self.now, theirs, index);
            let names = |groups: Vec<&Value>| {
                let names: Vec<_> = groups
                    .into_iter()
                    .map(|group| value_name(index, group, "group"))
                    .collect();
                splat_campaign::and_list(&names)
            };
            // Groups compare by target. Each list is resolved once per frame.
            let saved_keys = super::group_keys(index, &saved);
            let disk_keys = super::group_keys(index, &theirs.groups);
            let start_keys = super::group_keys(index, &self.start.groups);
            let added: Vec<_> = saved
                .iter()
                .zip(&saved_keys)
                .filter(|(_, key)| !disk_keys.contains(key))
                .map(|(group, _)| group)
                .collect();
            let removed: Vec<_> = theirs
                .groups
                .iter()
                .zip(&disk_keys)
                .filter(|(_, key)| !saved_keys.contains(key))
                .map(|(group, _)| group)
                .collect();
            let outside: Vec<_> = theirs
                .groups
                .iter()
                .zip(&disk_keys)
                .filter(|(_, key)| !start_keys.contains(key) && saved_keys.contains(key))
                .map(|(group, _)| group)
                .collect();
            let mut parts = Vec::new();
            if !added.is_empty() {
                parts.push(format!("adds {}", names(added)));
            }
            if !removed.is_empty() {
                parts.push(format!("removes {}", names(removed)));
            }
            if !outside.is_empty() {
                parts.push(format!("keeps {} from the note", names(outside)));
            }
            if parts.is_empty() {
                parts.push("keeps the note’s groups".into());
            }
            let words = splat_campaign::and_list(&parts);
            effects.push(("Part of", format!("Overwrite {words}.")));
        }
        if let Some(warning) = &theirs.words_unread
            && changed.words
        {
            let action = if self.now.words.trim().is_empty() {
                "Overwrite clears this value.".to_owned()
            } else {
                format!(
                    "Overwrite replaces this value with “{}”.",
                    self.now.words.trim()
                )
            };
            effects.push((self.now.field.name(), format!("{warning} {action}")));
        } else if self.now.words.trim() != theirs.words.trim() {
            let quoted = |value: &str| match status(value) {
                words if value.trim().is_empty() => words,
                words => format!("“{words}”"),
            };
            effects.push((
                self.now.field.name(),
                effect(
                    changed.words,
                    quoted(&self.now.words),
                    quoted(&theirs.words),
                ),
            ));
        }
        effects
    }

    /// Apply the DM's choice between the draft and the file on disk.
    fn resolve(
        &mut self,
        disk: String,
        theirs: Option<Fields>,
        choice: design::DiskConflictChoice,
        index: &ContentIndex,
    ) -> Conflict {
        self.groups_refused = false;
        if let Some(theirs) = theirs {
            match choice {
                design::DiskConflictChoice::Reload => {
                    let previous = std::mem::replace(&mut self.now, theirs.clone());
                    self.reloaded = Some((self.start.clone(), previous));
                }
                design::DiskConflictChoice::Overwrite => {
                    // Only what the DM changed overwrites. The disk version supplies the rest.
                    let changed = self.now.changed(&self.start);
                    let now = &mut self.now;
                    if !changed.words {
                        now.words.clone_from(&theirs.words);
                        now.words_unread.clone_from(&theirs.words_unread);
                    }
                    if !changed.creature {
                        now.creature.clone_from(&theirs.creature);
                    }
                    if !changed.place {
                        now.place.clone_from(&theirs.place);
                    }
                    if !changed.home {
                        now.home.clone_from(&theirs.home);
                    }
                    self.groups_refused = changed.groups && theirs.groups_unread.is_some();
                    now.groups = self.start.overwritten_groups(now, &theirs, index);
                    now.groups_unread.clone_from(&theirs.groups_unread);
                }
            }
            self.start = theirs;
        }
        self.baseline = disk;
        match choice {
            design::DiskConflictChoice::Overwrite => Conflict::Overwrite,
            design::DiskConflictChoice::Reload => Conflict::None,
        }
    }
}

/// The campaign this index was read for; nil for an index with none.
fn index_campaign(index: &ContentIndex) -> Uuid {
    index
        .campaign
        .as_ref()
        .map_or(Uuid::nil(), |campaign| campaign.id)
}

/// A gone Log line's notice: the entry's name and the DM's words, as they typed them.
pub(super) fn gone_words(gone: &super::GoneLog) -> String {
    let result = match gone.field {
        super::GoneField::Status => "The status was not saved",
        super::GoneField::When => "The start date was not saved",
        super::GoneField::Until => "The end date was not saved",
        super::GoneField::Detail(field) => {
            return format!(
                "“{}” was deleted. {} was not saved: “{}”",
                gone.name,
                field.name(),
                gone.words.trim()
            );
        }
        super::GoneField::Log => "The Log line was not added",
    };
    format!(
        "\u{201c}{}\u{201d} was deleted. {result}: \u{201c}{}\u{201d}",
        gone.name,
        gone.words.trim()
    )
}

impl Reader {
    /// A waiting field can reach review without another keystroke.
    pub(super) fn start_review(&mut self, id: Uuid, draft: EditDraft) {
        self.end(super::Slot::Discarded(draft.campaign, id));
        self.edits.insert(id, draft);
    }

    /// A real edit ends this note's reload backup. Opening a field leaves it alone.
    pub(super) fn end_field_reload(&mut self, id: Uuid) {
        if let Some(draft) = self.edits.get(&id).filter(|draft| draft.was_reloaded()) {
            self.end(super::Slot::Reloaded(draft.campaign, id));
            self.edits.remove(&id);
        }
    }

    /// Seed a saved draft for the recovery tests.
    #[cfg(test)]
    pub(super) fn begin_edit(&mut self, campaign: &Campaign, item: &Item) {
        match EditDraft::open(campaign, &item.entry) {
            Ok(draft) => {
                self.start_review(item.entry.id, draft);
                self.kept = None;
                self.picker = None;
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }

    /// A form is open for this campaign's note. A draft from another campaign with the same
    /// note id (a copied note) is never selected: Lookup keeps its reader across a change.
    pub fn editing(&self, id: Uuid, campaign: &Campaign) -> bool {
        self.edits
            .get(&id)
            .is_some_and(|draft| draft.campaign == campaign.id && !draft.was_reloaded())
    }

    /// Whether this campaign's open form of the note would save now, as its `Save changes`
    /// would: it has changes (a clean form's Save says `No changes to save.`). An open Log line
    /// of the note does not hold the form's own Save (`LOG_WAITS_FOR_SAVE` is a sentence on the
    /// save row, not a block), so it does not hold Ctrl+S. Ctrl+S follows this in both readers.
    pub fn draft_can_save(&self, id: Uuid, campaign: &Campaign) -> bool {
        self.edits.get(&id).is_some_and(|draft| {
            draft.campaign == campaign.id && draft.save_offer() == SaveOffer::Save
        })
    }

    /// An edit form with changes, Status words, a Log line with typed words, or a world
    /// entry's text with words its file does not hold, that is not saved.
    pub fn has_unsaved_edits(&self) -> bool {
        self.any_unsaved_field(|_, _| true) || self.held.texts.any_unsaved()
    }

    /// Whether note `id` has work here that is not saved: its edit form, its Status words, a
    /// typed Log line, or its text. The one answer for its list row, its title and the leave
    /// question (`unsaved_edits` names the same sources). A look-up by the note's id over what
    /// the DM has open, never over the notes.
    pub fn unsaved(&self, id: Uuid) -> bool {
        self.unsaved_in(id, self.place())
    }

    pub fn unsaved_in(&self, id: Uuid, place: super::texts::Place) -> bool {
        self.unsaved_fields(id, None) || self.held.texts.unsaved_at(id, place)
    }

    fn unsaved_fields(&self, id: Uuid, campaign: Option<Uuid>) -> bool {
        let here = |owner| campaign.is_none_or(|campaign| campaign == owner);
        self.edits
            .get(&id)
            .is_some_and(|draft| here(draft.campaign) && draft.dirty())
            || self
                .inline
                .drafts
                .get(&id)
                .is_some_and(|drafts| drafts.iter().any(super::InlineDraft::dirty))
            || super::CREATION_FIELDS
                .iter()
                .any(|key| self.has_creation(id, key))
            || self.held.log_fields.all().any(|((owner, at), open)| {
                *at == id && here(*owner) && !open.field.words.trim().is_empty()
            })
    }

    /// Reader-local drafts survive a move to another note. Both readers
    /// must agree before a creation receipt can remove the file.
    pub(super) fn protects_note(&self, campaign: Uuid, id: Uuid) -> bool {
        self.unsaved_fields(id, Some(campaign))
            || self.other_types.contains_key(&id)
            || self.adding.keys().any(|(_, note)| *note == id)
    }

    /// An Undo of New must also keep links the DM has not saved yet, including
    /// a value chosen on another note's hidden Edit form.
    pub(super) fn protects(
        &self,
        target: &super::creation::Target,
        campaign: Uuid,
        index: Option<&ContentIndex>,
    ) -> bool {
        let linked = |id, words: &str| target.in_entry(index, id, words);
        self.protects_note(campaign, target.id)
            || self
                .creations
                .values()
                .any(|draft| draft.place == Some(target.id))
            || self.edits.values().any(|draft| {
                draft.campaign == campaign
                    && draft.dirty()
                    && (draft.path == target.path
                        || target.linked(&draft.path, &draft.now.words)
                        || draft
                            .now
                            .place
                            .iter()
                            .chain(&draft.now.home)
                            .chain(&draft.now.creature)
                            .chain(&draft.now.groups)
                            .any(|value| target.field(value)))
            })
            || self.held.log_fields.all().any(|((owner, id), open)| {
                *owner == campaign && !open.field.words.is_empty() && linked(*id, &open.field.words)
            })
            || self
                .inline
                .unsaved()
                .any(|(id, draft)| linked(id, &draft.words))
    }

    /// Stop at the first match. A closed rail needs only the first two
    /// distinct destinations and never copies or sorts their names.
    pub fn any_edit_in_reader(
        &self,
        place: super::texts::Place,
        mut found: impl FnMut(Uuid, &str) -> bool,
    ) -> bool {
        self.any_unsaved_field(&mut found) || self.held.texts.any_edit_in(place, found)
    }

    fn any_unsaved_field(&self, mut found: impl FnMut(Uuid, &str) -> bool) -> bool {
        self.edits
            .iter()
            .any(|(&id, draft)| draft.dirty() && found(id, &draft.name))
            || self.typed_log_lines().any(|(id, name)| found(id, name))
            || self.creations.iter().any(|(&(id, _), draft)| {
                draft.source.as_deref().is_some_and(|name| found(id, name))
            })
            || self
                .inline
                .unsaved()
                .any(|(id, draft)| found(id, &draft.name))
    }

    /// Name every pending edit on an explicit request to choose or close.
    #[cfg(any(test, feature = "test-support"))]
    pub fn unsaved_edits(&self) -> Vec<(Uuid, String)> {
        self.unsaved_edits_in(self.place())
    }

    pub fn unsaved_edits_in(&self, place: super::texts::Place) -> Vec<(Uuid, String)> {
        let mut names = Vec::new();
        self.any_edit_in_reader(place, |id, name| {
            names.push((id, name.to_owned()));
            false
        });
        names.sort_by(|a, b| a.1.cmp(&b.1));
        names.dedup();
        names
    }

    /// Escape cancels a picker, and leaves a field of the form, before it closes a panel.
    pub fn takes_escape(&self) -> bool {
        self.picker.is_some() || self.form_focused
    }

    fn reset_view(&mut self) -> Self {
        let mut next = Self::new(self.held.texts.clone(), self.held.renames.clone());
        std::mem::swap(&mut self.held, &mut next.held);
        next
    }

    /// A campaign change keeps the reader's Log lines and results.
    pub fn keep_log_lines(&mut self) {
        *self = self.reset_view();
    }

    /// Start again with nothing on show. Unsaved changes stay.
    pub fn clear(&mut self) {
        self.inline.leave(self.showing);
        *self = Self {
            // The same forms still own their checkpoint, even between keystrokes and the next save.
            draft_editor: std::mem::take(&mut self.draft_editor),
            inline: std::mem::take(&mut self.inline),
            other_types: std::mem::take(&mut self.other_types),
            adding: std::mem::take(&mut self.adding),
            creations: std::mem::take(&mut self.creations),
            edits: std::mem::take(&mut self.edits),
            ..self.reset_view()
        };
    }

    /// The Log lines with typed words, by entry and name.
    fn typed_log_lines(&self) -> impl Iterator<Item = (Uuid, &str)> + '_ {
        self.held
            .log_fields
            .all()
            .filter(|(_, open)| !open.field.words.trim().is_empty())
            .map(|((_, id), open)| (*id, open.name.as_str()))
    }

    /// Drop the Log fields of this index's campaign whose entry is gone (deleted, or another
    /// note took its ID), so no guard waits on words that no field can show. Typed words are
    /// not lost without a word: the pane's footer says them, with `Copy text`, until the DM
    /// dismisses them.
    pub fn forget_gone_log_lines(&mut self, index: &ContentIndex) {
        if self.held.log_fields.is_empty() {
            return;
        }
        let campaign = index_campaign(index);
        let gone: Vec<_> = self
            .held
            .log_fields
            .keys()
            .filter(|(owner, id)| *owner == campaign && index.position(*id).is_none())
            .copied()
            .collect();
        for key in gone {
            while let Some(open) = self.held.log_fields.remove(&key) {
                if open.field.words.trim().is_empty() {
                    continue;
                }
                // Each lost draft keeps its own notice, also a second one from the same entry.
                self.held.gone_log_lines.push(super::GoneLog {
                    field: super::GoneField::Log,
                    id: super::next_order(),
                    campaign: key.0,
                    name: open.name,
                    words: open.field.words,
                });
            }
        }
    }

    /// The words of Log lines whose entry is gone, as footer faults (they wait for the DM), for
    /// the campaign that is open, each with `Copy text` and its close icon; then each one the DM
    /// dismissed, with its Undo (ruling R3: typed words never go without an Undo). Each shows,
    /// whatever the reader shows, until the DM dismisses it; another campaign's waits,
    /// unseen, for its campaign.
    pub fn gone_log_messages<'f>(
        &self,
        frame: &'f PaneFrame,
        messages: &mut Messages<'f, super::FooterAct>,
        campaign: Option<Uuid>,
    ) {
        let Some(campaign) = campaign else {
            return;
        };
        for gone in self.gone_logs(campaign) {
            messages.outcome(
                FaultMessage::new(&super::ReaderFault::Waiting(gone_words(gone)))
                    .choice(Choice::new(
                        MessageChoice::Choice(match gone.field {
                            super::GoneField::Status => "Copy status",
                            super::GoneField::When => "Copy start date",
                            super::GoneField::Until => "Copy end date",
                            super::GoneField::Detail(_) => "Copy field text",
                            super::GoneField::Log => "Copy Log text",
                        }),
                        super::FooterAct::GoneCopy(gone.id),
                    ))
                    .choice(Choice::new(
                        MessageChoice::Dismiss(Lost::TypedWords),
                        super::FooterAct::GoneDismiss(gone.id),
                    )),
            );
        }
        let results = &self.held.dismissed;
        let rows = self.held.dismissed_rows.positions(results, campaign);
        for shown in results.visible(frame, &rows) {
            messages.kept(shown.outcome(frame, |dismissed| {
                let label = match dismissed.0.field {
                    super::GoneField::Status => "status",
                    super::GoneField::When => "start date",
                    super::GoneField::Until => "end date",
                    super::GoneField::Detail(field) => field.name(),
                    super::GoneField::Log => "Log line",
                };
                Done::new(Verb::Dismiss, format!("{}’s {label}", dismissed.0.name))
                    .undo(super::FooterAct::UndoDismiss)
                    .into()
            }));
        }
    }

    /// The notices of Log lines whose entry is gone, in this campaign.
    pub(crate) fn gone_logs(&self, campaign: Uuid) -> impl Iterator<Item = &super::GoneLog> {
        self.held
            .gone_log_lines
            .iter()
            .filter(move |gone| gone.campaign == campaign)
    }

    /// The close icon of a gone Log line's notice: the notice goes, and its words wait in
    /// `dismissed` for `Undo dismiss` (ruling R3).
    pub(crate) fn dismiss_gone_log(&mut self, id: u64) {
        if let Some(at) = self
            .held
            .gone_log_lines
            .iter()
            .position(|gone| gone.id == id)
        {
            let gone = self.held.gone_log_lines.remove(at);
            self.held.dismissed.record(super::DismissedLog(gone));
        }
    }

    /// `Undo dismiss`: the notice and its words come back. A replaced or ended result does
    /// nothing.
    pub fn undo_dismiss(&mut self, ticket: crate::design::results::Ticket) {
        if let Ok((super::DismissedLog(gone), ())) =
            self.held.dismissed.undo_by(ticket, |_| Ok::<_, ()>(()))
        {
            self.held.gone_log_lines.push(gone);
        }
    }

    /// Whether this reader's save row names a waiting Log field of the note: its edit form is
    /// open here, and a Log field of the note is open in either reader (ruling Q-t).
    pub(super) fn save_row_names_log(&self, key: super::LogKey) -> bool {
        self.edits
            .get(&key.1)
            .is_some_and(|draft| draft.campaign == key.0 && !draft.was_reloaded())
            && self.log_waits(key)
    }

    /// Whether a Log field of the note is open in either reader.
    fn log_waits(&self, key: super::LogKey) -> bool {
        self.held.log_fields.contains_key(&key) || self.logs_elsewhere.contains(&key)
    }

    /// Whether this reader's footer names its own waiting Log field: the note's edit form is
    /// open in the other reader, whose save row is not on screen. One cause, one place.
    pub(super) fn footer_names_log(&self, key: super::LogKey) -> bool {
        self.held.log_fields.contains_key(&key)
            && !self.save_row_names_log(key)
            && !self
                .edits
                .get(&key.1)
                .is_some_and(|draft| !draft.was_reloaded())
            && self.edited_elsewhere.contains(&key.1)
            && self.form_shown_elsewhere != Some(key.1)
    }

    /// Exchange the forms, Log fields and visible save rows from the last draw.
    pub fn sync_forms(&mut self, other: &mut Self) {
        self.share_with(other);
        other.share_with(self);
    }

    fn share_with(&self, other: &mut Self) {
        other.edited_elsewhere = self.edits.open.clone();
        // Copied again only when a field here opened or closed (its stamp), not each pass.
        if other.logs_elsewhere_from != self.held.log_fields.keys {
            #[cfg(any(test, feature = "test-support"))]
            super::LOG_KEY_SHARES.with(|count| count.set(count.get() + 1));
            other.logs_elsewhere.clear();
            other
                .logs_elsewhere
                .extend(self.held.log_fields.keys().copied());
            other.logs_elsewhere_from = self.held.log_fields.keys;
        }
        other.form_shown_elsewhere = self.form_drawn.filter(|id| self.edits.contains_key(id));
    }

    /// A frame starts to draw: no edit form of this reader is on screen until the view draws
    /// one (`draft_view`). The shell calls it after the frame logic and before the pages draw,
    /// so `sync_forms` reads what the last frame showed.
    pub fn begin_draw(&mut self) {
        self.form_drawn = None;
    }

    /// Whether a field of this reader that owns Escape (Log, Status or Text) has the keyboard, as the view found it when it drew. While one has, Escape is
    /// the field's, not Lookup's (`takes_escape`).
    pub fn set_fields_focused(&mut self, focused: bool) {
        self.form_focused = focused;
    }

    /// Drafts whose note was deleted or given a new identity outside Splat, as footer notices
    /// of the reader's pane (round 27 FE6): they are no note's state, so they never sit in the
    /// body of the note on show. They cannot open again, so the DM copies the text or lets the
    /// draft go (`FooterAct::LostCopy`, `FooterAct::LostDiscard`). Each shows for its own
    /// campaign only, whatever note is open, in the order of the names. A draft let go stays in
    /// `discarded` for one `Undo discard` in the pane's footer (`discarded_line`, the one place
    /// for it) until the next Edit, the next Discard or the Undo.
    pub(super) fn lost_messages(
        &self,
        messages: &mut Messages<'_, super::FooterAct>,
        index: &ContentIndex,
    ) {
        for (id, name) in self.lost_drafts(index) {
            messages.outcome(
                FaultMessage::new(&super::ReaderFault::Waiting(format!(
                    "The note for your unsaved changes to {name} is gone. It was deleted, or another note took its place."
                )))
                .choice(
                    Choice::new(
                        MessageChoice::Choice("Copy draft text"),
                        super::FooterAct::LostCopy(id),
                    )
                )
                .choice(
                    Choice::new(
                        MessageChoice::Lose("Discard draft"),
                        super::FooterAct::LostDiscard(id),
                    )
                ),
            );
        }
        // A world entry's text with unsaved words whose note no editor shows now: gone, not
        // readable, or no longer the DM's to write. Its words wait here, in the reader where
        // the DM last wrote them, until the DM saves or discards them.
        let here = index_campaign(index);
        let place = self.place();
        let writable = |id: Uuid| {
            index
                .position(id)
                .is_some_and(|at| editable_text(&index.items[at], index))
        };
        for (id, name, gone) in self.held.texts.waiting(here, place, writable) {
            let words = if gone {
                format!(
                    "The note for your unsaved text of {name} is gone from its folder. It was deleted or moved out of the campaign."
                )
            } else {
                format!(
                    "Your unsaved text of {name} waits: its note changed on disk and cannot be written now. Copy the text, or repair the note."
                )
            };
            messages.outcome(
                FaultMessage::new(&super::ReaderFault::Waiting(words))
                    .choice(Choice::new(
                        MessageChoice::Choice("Copy draft text"),
                        super::FooterAct::TextCopy(id),
                    ))
                    .choice(Choice::new(
                        MessageChoice::Lose("Discard draft"),
                        super::FooterAct::TextDiscard(id),
                    )),
            );
        }
    }

    /// This reader's place for a world entry's text: Lookup's compact reader, else World's.
    fn place(&self) -> super::texts::Place {
        if self.compact {
            super::texts::Place::Lookup
        } else {
            super::texts::Place::World
        }
    }

    /// The drafts of this index's campaign whose note is gone, by name.
    pub(super) fn lost_drafts(&self, index: &ContentIndex) -> Vec<(Uuid, &str)> {
        let here = index_campaign(index);
        let mut lost: Vec<_> = self
            .edits
            .iter()
            .filter(|(id, draft)| {
                draft.campaign == here && index.position(**id).is_none() && draft.dirty()
            })
            .map(|(id, draft)| (*id, draft.name.as_str()))
            .collect();
        lost.sort_by(|a, b| a.1.cmp(b.1));
        lost
    }

    /// `Discard draft` of a lost draft: it waits in the reader's store for `Undo discard`.
    pub(super) fn discard_lost(&mut self, id: Uuid) {
        if let Some(draft) = self.edits.remove(&id) {
            self.held
                .results
                .record(super::ReaderResult::Discarded(id, Box::new(draft)));
        }
    }

    /// Whether the Undo of a Discard that dropped changes shows: while the DM reads that entry
    /// again, or whatever entry is open when the draft's note is gone, in its own campaign. Its
    /// draft's name, when it shows.
    #[cfg(test)]
    pub(super) fn discarded_shows(
        &self,
        campaign: &Campaign,
        id: Uuid,
        index: &ContentIndex,
    ) -> Option<&str> {
        // Its own note's draft by its owner; one whose note is gone from the campaign's index of
        // drafts and texts let go (`kept::Kept::anywhere_in`).
        let own = self
            .held
            .results
            .get(&super::Slot::Discarded(campaign.id, id));
        own.into_iter()
            .chain(
                self.held
                    .results
                    .anywhere_in(&PaneFrame::new(), campaign.id, Some(id), index),
            )
            .find_map(|shown| match shown.value() {
                super::ReaderResult::Discarded(at, draft)
                    if *at == id || index.position(*at).is_none() =>
                {
                    Some(draft.name.as_str())
                }
                _ => None,
            })
    }

    /// The draft follows its file: a rename in Obsidian keeps the identity, and a draft with no
    /// changes takes a new load of the note; a file that changed again after Reload brings the
    /// DM's held draft back with the choice.
    fn follow_file(&mut self, draft: &mut EditDraft, item: &Item, campaign: &Campaign) {
        // A rename in Obsidian keeps the identity, so the draft follows the file.
        draft.path.clone_from(&item.entry.path);
        draft.name.clone_from(&item.entry.name);
        if !draft.dirty() && draft.disk.is_none() && draft.index_moved(&item.entry) {
            match EditDraft::open(campaign, &item.entry) {
                // The draft already holds this file, as after a save conflict's reload. Keep it,
                // so `Undo reload` stays until the file changes again.
                Ok(fresh) if fresh.baseline == draft.baseline => draft.seen = fresh.seen,
                // The file changed again after Reload. The DM's held draft comes back and the
                // choice shows again, so it is not lost to a version the DM has not seen.
                Ok(fresh) if draft.reloaded.is_some() => {
                    if let Some((start, previous)) = draft.reloaded.take() {
                        // Its own start too, so changes on disk do not count as the DM's.
                        draft.start = start;
                        draft.now = previous;
                    }
                    let theirs = Fields::read(&draft.path, &fresh.baseline, draft.now.field);
                    draft.disk = Some((fresh.baseline, theirs));
                    draft.seen = fresh.seen;
                }
                Ok(fresh) => *draft = fresh,
                Err(error) => {
                    // Try again when the index next changes, not on every frame.
                    draft.seen = (
                        item.entry.fields.clone(),
                        item.entry.body.clone(),
                        item.entry.flags.clone(),
                    );
                    self.error = Some(error);
                }
            }
        }
    }

    /// Discard or Cancel of the form: a draft with changes waits for `Undo discard`.
    fn discard_taken(&mut self, id: Uuid, draft: EditDraft) {
        self.error = None;
        self.picker = None;
        self.form_focused = false;
        if draft.dirty() {
            self.held
                .results
                .record(super::ReaderResult::Discarded(id, Box::new(draft)));
        }
    }

    /// Save of the form, with the draft out of `edits`: the write and its result, the note that
    /// already held every change, or a disk change that the draft waits on. A failed write keeps
    /// the draft and says why.
    fn save_taken(
        &mut self,
        id: Uuid,
        mut draft: EditDraft,
        campaign: &Campaign,
        index: &ContentIndex,
    ) -> Option<Go> {
        let texts = self.held.texts.clone();
        match draft.save(&texts, campaign, index, self.log_as().as_deref()) {
            Ok(Saved::Written(change)) => {
                self.picker = None;
                self.form_focused = false;
                let owner = index
                    .position(id)
                    .and_then(|at| super::NoteOwner::of(&index.items[at], campaign));
                self.keep(owner, |owner| super::ReaderResult::Change(owner, change));
                self.kept = None;
                return Some(Go::Reload(id));
            }
            Ok(Saved::Unchanged(disk)) => {
                self.picker = None;
                self.form_focused = false;
                if let Some(at) = index.position(id) {
                    self.end_change_of(&index.items[at], campaign);
                }
                // A refused group change is not in the note. The note's own warning says why.
                self.kept = (!draft.groups_refused).then(|| (draft.path.clone(), disk));
                return Some(Go::Reload(id));
            }
            Ok(Saved::Waiting) => {
                // The note changed on disk. Read it again for its list row and header count,
                // as a refused Part of write does. The draft waits for the DM's choice.
                self.edits.insert(id, draft);
                return Some(Go::Reload(id));
            }
            Err(error) => self.error = Some(error),
        }
        self.edits.insert(id, draft);
        None
    }
}

#[cfg(test)]
impl Saved {
    fn change(self) -> Change {
        match self {
            Self::Written(change) => change,
            _ => panic!("Save wrote nothing"),
        }
    }

    fn waiting(&self) -> bool {
        matches!(self, Self::Waiting)
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;
    use crate::content_workspace::EntryRef;
    use crate::world::Picker;
    use splat::content::layout::{Field, FlagKind};
    use std::fs;

    #[test]
    fn the_title_line_and_front_matter_stay_out_of_the_text() {
        let file = "---\nsplat_name: Rook\n---\n\n# Rook\n\nKeeps the gate.\n";
        assert_eq!(
            split_text(file, "Rook"),
            Some((
                "---\nsplat_name: Rook\n---\n\n# Rook\n\n",
                "Keeps the gate.\n"
            ))
        );
        // Another first heading is part of the text.
        let file = "---\na: 1\n---\n# Patrol\nAt midnight.\n";
        assert_eq!(
            split_text(file, "Rook").unwrap().1,
            "# Patrol\nAt midnight.\n"
        );
        assert_eq!(split_text("---\na: 1\n---", "Rook").unwrap().1, "");
    }

    #[test]
    fn iter8_fd5_object_groups_are_rejected_by_the_note_reader() {
        let file = format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: Rook\nsplat_type: npc\nsplat_part_of:\n- '[[Zarel|the Archdevil]]'\n- {{id: {}, link: '[[Lost Guild|the lost]]'}}\n---\n",
            Uuid::new_v4(),
            Uuid::new_v4()
        );
        let entry = Entry::parse("NPCs/Rook.md", &file).unwrap();
        assert!(
            entry
                .flags
                .iter()
                .any(|flag| flag.kind == FlagKind::Unread(Field::PartOf)
                    && flag
                        .message
                        .contains("Write each group as a link, such as [[Arena Guild]].")),
            "FD-5-object-input: an object group is explicitly flagged"
        );
        assert!(
            super::super::part_of(&entry).is_empty(),
            "FD-5-object-input: rejected values never reach stored_value"
        );
    }

    #[test]
    fn iter11_d_fd2_unread_values_name_their_text_and_line() {
        let help = "Write each group as a link, such as [[Arena Guild]].";
        for (front, expected) in [
            (
                "splat_part_of: [Guild, {id: 1}] # A note.\n".to_owned(),
                Some(format!("Line 7: Part of “[Guild, {{id: 1}}]” was not read. {help}")),
            ),
            (
                "splat_part_of: 17\n".to_owned(),
                Some(format!("Line 7: Part of “17” was not read. {help}")),
            ),
            (
                "splat_part_of: # Kept.\n- '[[Zarel]]'\n- [[Verori]]\n\n- {link: '[[Lost]]'} # Old.\n"
                    .to_owned(),
                Some(format!("Line 11: Part of “{{link: '[[Lost]]'}}” was not read. {help}")),
            ),
            (
                "splat_part_of:\n- '[[Zarel]]'\n- [[Verori]]\n".to_owned(),
                None,
            ),
            // A key with no value is an empty list, not an unread value.
            ("splat_part_of:\n".to_owned(), None),
        ] {
            let file = format!(
                "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: Rook\nsplat_type: npc\n{front}splat_status: alive\n---\n",
                Uuid::new_v4()
            );
            let entry = Entry::parse("NPCs/Rook.md", &file).unwrap();
            let unread = super::super::fields::unread_groups(&entry);
            assert_eq!(
                unread.as_ref().map(|unread| unread.reason.clone()),
                expected,
                "FD2-{front}"
            );
            // Neighbour: the flag and the message name the same line.
            if let Some(unread) = unread {
                assert!(unread.reason.starts_with(&format!("Line {}: ", unread.line)));
            }
        }
        // The last key's scan stops at the closing `---`: the note's text is never a value.
        for (front, expected) in [
            (
                "splat_part_of:\n  x: 1\n",
                Some(format!("Line 7: Part of “” was not read. {help}")),
            ),
            ("splat_part_of:\n", None),
            (
                "splat_in:\n  x: 1\n",
                Some("Line 7: In “” was not read. Use one place name or link.".to_owned()),
            ),
        ] {
            let file = format!(
                "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: Rook\nsplat_type: npc\n{front}---\n# Notes\n- HP: 30\n- Lair: cave\n",
                Uuid::new_v4()
            );
            let entry = Entry::parse("NPCs/Rook.md", &file).unwrap();
            let messages: Vec<_> = entry
                .flags
                .iter()
                .map(|flag| flag.message.clone())
                .collect();
            assert_eq!(
                messages,
                expected.into_iter().collect::<Vec<_>>(),
                "FD2-last-key-{front}"
            );
        }
        // Neighbour: an unread Status keeps its own words and is not a Part of fault.
        let file = format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: Rook\nsplat_type: npc\nsplat_status: [alive] # Old.\naliases:\n- Rook\n- 17\n---\n",
            Uuid::new_v4()
        );
        let entry = Entry::parse("NPCs/Rook.md", &file).unwrap();
        assert!(super::super::fields::unread_groups(&entry).is_none());
        assert!(entry.flags.iter().any(|flag| flag.line == 7
            && flag.kind == FlagKind::Unread(Field::Status)
            && flag.message
                == "Line 7: Status “[alive]” was not read. Use a short word, such as alive."));
        assert!(InlineField::Status.unread(&entry).is_some());
        // Contract F: World finds its flags by kind. Other words on every flag change nothing; a
        // plain flag that has the old Status words is not a Status fault.
        let file = format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: Rook\nsplat_type: npc\nsplat_part_of: 17\nsplat_status: [alive]\n---\n",
            Uuid::new_v4()
        );
        let mut entry = Entry::parse("NPCs/Rook.md", &file).unwrap();
        let unread = super::super::fields::unread_groups(&entry).unwrap();
        assert_eq!(entry.flags.len(), 2);
        for flag in &mut entry.flags {
            flag.message = "Other words".into();
        }
        assert!(InlineField::Status.unread(&entry).is_some());
        let (notices, _) = super::super::GroupFault::flags(&entry, Some(&unread));
        assert_eq!(
            notices
                .iter()
                .map(|(shown, _)| shown.as_str())
                .collect::<Vec<_>>(),
            ["Other words"],
            "only Status; Part of is the unread list"
        );
        entry.flags = vec![splat::content::layout::Flag::new(
            8,
            "Status “[alive]” was not read.".into(),
        )];
        assert!(InlineField::Status.unread(&entry).is_none());
    }

    #[test]
    fn iter8_fd5_adding_a_group_keeps_untouched_stored_values() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Campaign::local(Uuid::new_v4(), "Sample", dir.path());
        super::super::create_entry(&campaign, "Zarel", &super::super::WorldType::NPC).unwrap();
        super::super::create_entry(
            &campaign,
            "Arena Guild",
            &super::super::WorldType::from_words("faction"),
        )
        .unwrap();
        let id =
            super::super::create_entry(&campaign, "Rook", &super::super::WorldType::NPC).unwrap();
        let path = dir.path().join("NPCs/Rook.md");
        let missing = Uuid::new_v4();
        let file = format!(
            "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: world\nsplat_name: Rook\nsplat_type: npc\nsplat_part_of:\n- '[[Zarel|the Archdevil]]'\n- '[[Lost Guild|the lost]] %% splat id={missing} %%'\n---\n\n# Rook\n\nKeeps the gate.\n"
        );
        fs::write(&path, &file).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let entry = &index.items[index.position(id).unwrap()].entry;
        let before: Vec<_> = super::super::part_of(entry).into_iter().cloned().collect();
        assert_eq!(
            before.len(),
            2,
            "FD-5-fixture: both original groups must be read"
        );
        assert_eq!(before[0].as_str(), Some("[[Zarel|the Archdevil]]"));
        assert_eq!(
            before[1].as_str(),
            Some(format!("[[Lost Guild|the lost]] %% splat id={missing} %%").as_str())
        );
        let mut draft = EditDraft::open(&campaign, entry).unwrap();
        draft
            .now
            .groups
            .push(Value::String("[[Arena Guild]]".into()));
        let change = draft
            .save(&crate::world::texts::Texts::new(), &campaign, &index, None)
            .unwrap()
            .change();
        let after = fs::read_to_string(&path).unwrap();
        let saved = Entry::parse("NPCs/Rook.md", &after).unwrap();
        for (position, value) in before.iter().enumerate() {
            assert_eq!(
                serde_yaml_ng::to_string(super::super::part_of(&saved)[position])
                    .unwrap()
                    .as_bytes(),
                serde_yaml_ng::to_string(value).unwrap().as_bytes(),
                "FD-5-untouched-{position}: stored group values must be identical"
            );
        }
        assert_eq!(super::super::part_of(&saved).len(), 3);
        change
            .undo(&crate::world::texts::Texts::new(), &campaign)
            .unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), file);
    }

    fn unread_group_note() -> (tempfile::TempDir, Campaign, ContentIndex, Uuid, String) {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Campaign::local(Uuid::new_v4(), "Sample", dir.path());
        let id =
            super::super::create_entry(&campaign, "Rook", &super::super::WorldType::NPC).unwrap();
        super::super::create_entry(
            &campaign,
            "Arena Guild",
            &super::super::WorldType::from_words("faction"),
        )
        .unwrap();
        let file = format!(
            "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: world\nsplat_name: Rook\nsplat_type: npc\nsplat_part_of: # Keep these exact bytes.\n- '[[Zarel|the Archdevil]]'\n- {{id: {}, link: '[[Lost Guild|the lost]]'}}\nsplat_status: alive\n---\n\n# Rook\n\nKeeps the gate.\n",
            Uuid::new_v4()
        );
        fs::write(dir.path().join("NPCs/Rook.md"), &file).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        (dir, campaign, index, id, file)
    }

    /// The Part of reason for `unread_group_note`: the object on line 9, and how to write a group.
    /// The object is longer than 40 characters, so the reason quotes its first and last 12
    /// characters around `…` (round 25 FD4).
    fn unread_reason(file: &str) -> String {
        let value: Vec<char> = format!(
            "{{id:{}",
            file.lines()
                .find_map(|line| line.strip_prefix("- {id:"))
                .unwrap()
        )
        .chars()
        .collect();
        assert!(value.len() > 40, "the fixture's value is long");
        let start: String = value[..12].iter().collect();
        let end: String = value[value.len() - 12..].iter().collect();
        format!(
            "Line 9: Part of “{start}…{end}” was not read. Write each group as a link, such as [[Arena Guild]]."
        )
    }

    #[test]
    fn iter9_d_read_and_live_changes_keep_reported_unread_disk_bytes() {
        for played in [None, Some("[[Session 1]]".to_owned())] {
            let (dir, campaign, _, id, file) = unread_group_note();
            // The picker opened on a readable file. The index is deliberately stale.
            let path = dir.path().join("NPCs/Rook.md");
            let start = file.find("- {id:").unwrap();
            let end = file[start..].find('\n').unwrap() + start;
            fs::write(&path, format!("{}{}", &file[..start], &file[end + 1..])).unwrap();
            let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
            let stale = &index.items[index.position(id).unwrap()];
            fs::write(&path, &file).unwrap();
            let mut reader = Reader {
                played,
                picker: Some(Picker {
                    key: "part_of",
                    ..Default::default()
                }),
                ..Default::default()
            };
            let result = reader.change(
                &campaign,
                stale,
                &index,
                "part_of",
                Value::Sequence(vec!["[[Arena Guild]]".into()]),
            );
            assert_eq!(
                fs::read(dir.path().join("NPCs/Rook.md")).unwrap(),
                file.as_bytes(),
                "SD1/AD1/AT1: unread disk groups must keep every raw byte"
            );
            assert!(
                matches!(result, Some(Go::Reload(reloaded)) if reloaded == id),
                "SD2/FD1: a refused write reads the note again"
            );
            assert!(reader.picker.is_none());
            assert_eq!(reader.error.as_deref(), Some(unread_reason(&file).as_str()));
        }
    }

    #[test]
    fn iter9_d_readable_group_add_keeps_raw_group_text() {
        let (dir, campaign, _, id, file) = unread_group_note();
        let start = file.find("- {id:").unwrap();
        let end = file[start..].find('\n').unwrap() + start;
        let file = format!("{}{}", &file[..start], &file[end + 1..]);
        let file = file.replace(
            "- '[[Zarel|the Archdevil]]'",
            "- \"[[Zarel|the Archdevil]]\" # Keep the alias and comment.",
        );
        fs::write(dir.path().join("NPCs/Rook.md"), &file).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &index.items[index.position(id).unwrap()];
        let mut groups: Vec<_> = super::super::part_of(&item.entry)
            .into_iter()
            .cloned()
            .collect();
        groups.push("[[Arena Guild]]".into());
        let mut reader = Reader::default();
        assert!(
            reader
                .change(&campaign, item, &index, "part_of", Value::Sequence(groups))
                .is_some()
        );
        let saved = fs::read_to_string(dir.path().join("NPCs/Rook.md")).unwrap();
        assert!(
            saved.contains("- \"[[Zarel|the Archdevil]]\" # Keep the alias and comment.\n"),
            "SD1-raw-readable: adding a group keeps the other group's raw text"
        );
        reader
            .last_change()
            .unwrap()
            .undo(&crate::world::texts::Texts::new(), &campaign)
            .unwrap();
        assert_eq!(
            fs::read(dir.path().join("NPCs/Rook.md")).unwrap(),
            file.as_bytes()
        );
    }

    #[test]
    fn iter9_d_readable_list_layouts_keep_raw_groups() {
        for field in [
            "splat_part_of: [\"[[Zarel|the Archdevil]]\"] # Keep the flow list.\n",
            "splat_part_of: # Keep the header.\n  [\"[[Zarel|the Archdevil]]\"] # Keep the flow list.\n",
            "splat_part_of:\n  - '[[Zarel|the Archdevil]]' # Keep the indent.\n",
            "splat_part_of:\n- Zarel # Keep the plain name.\n",
            "splat_part_of:\n- >-\n  [[Zarel|the Archdevil]]\n",
        ] {
            let (dir, campaign, _, id, file) = unread_group_note();
            let start = file.find("splat_part_of:").unwrap();
            let end = file.find("splat_status:").unwrap();
            let before = format!("{}{field}{}", &file[..start], &file[end..]);
            let path = dir.path().join("NPCs/Rook.md");
            fs::write(&path, &before).unwrap();
            let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
            let item = &index.items[index.position(id).unwrap()];
            let mut groups: Vec<_> = super::super::part_of(&item.entry)
                .into_iter()
                .cloned()
                .collect();
            assert_eq!(groups.len(), 1, "fixture: {field}");
            groups.push("[[Arena Guild]]".into());
            let mut reader = Reader::default();
            assert!(
                reader
                    .change(&campaign, item, &index, "part_of", Value::Sequence(groups))
                    .is_some(),
                "{field}: {:?}",
                reader.error
            );
            let saved = fs::read_to_string(&path).unwrap();
            let original = if field.contains("[\"") {
                "\"[[Zarel|the Archdevil]]\""
            } else {
                field.lines().find(|line| line.contains("Zarel")).unwrap()
            };
            assert!(saved.contains(original), "SD1-raw-layout: {field}");
            if field.contains("Keep the flow list") {
                assert!(saved.contains("] # Keep the flow list."));
            }
            reader
                .last_change()
                .unwrap()
                .undo(&crate::world::texts::Texts::new(), &campaign)
                .unwrap();
            assert_eq!(fs::read(&path).unwrap(), before.as_bytes());
        }
    }

    #[test]
    fn iter9_d_source_preparation_stays_behind_the_generation_cache() {
        let (_dir, _campaign, index, id, file) = unread_group_note();
        let item = &index.items[index.position(id).unwrap()];
        let mut reader = Reader::default();
        let mut reads = Vec::new();
        for (call, generation) in [1, 1, 2].into_iter().enumerate() {
            reader.refresh_group_fault(item, generation, || {
                reads.push(call);
                Some(file.clone())
            });
        }
        assert_eq!(
            reads,
            [0, 2],
            "only the first call of each generation reads"
        );
        assert_eq!(
            reader
                .group_fault
                .as_ref()
                .unwrap()
                .unread
                .as_ref()
                .unwrap()
                .line,
            9
        );
    }

    #[test]
    fn iter9_d_failed_reads_and_two_faults_keep_disk_bytes() {
        for fault in ["missing", "invalid yaml", "two fields"] {
            let (dir, campaign, index, id, file) = unread_group_note();
            let item = &index.items[index.position(id).unwrap()];
            let path = dir.path().join("NPCs/Rook.md");
            match fault {
                "missing" => fs::remove_file(&path).unwrap(),
                "invalid yaml" => fs::write(&path, "---\nsplat_part_of: [\n---\n").unwrap(),
                _ => fs::write(
                    &path,
                    file.replace("splat_part_of:", "aliases: [Rook, 17]\nsplat_part_of:"),
                )
                .unwrap(),
            }
            let before = fs::read(&path).ok();
            let mut reader = Reader {
                picker: Some(Picker {
                    key: "part_of",
                    ..Default::default()
                }),
                ..Default::default()
            };
            let result = reader.change(
                &campaign,
                item,
                &index,
                "part_of",
                Value::Sequence(vec!["[[Arena Guild]]".into()]),
            );
            // Only an unread list reads the note again; a file that cannot be read stays put.
            assert_eq!(
                result.is_some(),
                fault == "two fields",
                "SD2-read-fault: {fault}"
            );
            assert!(reader.picker.is_none());
            assert!(reader.error.is_some());
            assert_eq!(fs::read(&path).ok(), before, "SD1-read-fault: {fault}");
        }
    }

    #[test]
    fn iter8_d2_unread_object_groups_cannot_be_replaced_by_edit() {
        let (dir, campaign, index, id, file) = unread_group_note();
        let item = &index.items[index.position(id).unwrap()];
        assert!(editable(item, &index));
        assert!(super::super::part_of(&item.entry).is_empty());
        let mut draft = EditDraft::open(&campaign, &item.entry).unwrap();
        draft.now.groups.push("[[Arena Guild]]".into());
        draft.now.words = "missing".into();
        let result = draft.save(&crate::world::texts::Texts::new(), &campaign, &index, None);
        let saved = fs::read_to_string(dir.path().join("NPCs/Rook.md")).unwrap();
        assert_eq!(
            saved, file,
            "D2-object-save: refused save must preserve the whole file"
        );
        assert_eq!(result.err().as_deref(), Some(unread_reason(&file).as_str()));
    }

    #[test]
    fn iter12_d_ad2_overwrite_that_only_changes_unread_groups_writes_nothing() {
        let (dir, campaign, _, id, file) = unread_group_note();
        // The form opens on a readable note. Obsidian then writes groups the app cannot read.
        let path = dir.path().join("NPCs/Rook.md");
        let start = file.find("- {id:").unwrap();
        let end = file[start..].find('\n').unwrap() + start;
        fs::write(&path, format!("{}{}", &file[..start], &file[end + 1..])).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let entry = &index.items[index.position(id).unwrap()].entry;
        let mut draft = EditDraft::open(&campaign, entry).unwrap();
        draft.now.groups.push("[[Arena Guild]]".into());
        fs::write(&path, &file).unwrap();
        assert!(
            draft
                .save(&crate::world::texts::Texts::new(), &campaign, &index, None)
                .unwrap()
                .waiting()
        );
        let (disk, theirs) = draft.disk.take().unwrap();
        draft.resolve(disk, theirs, design::DiskConflictChoice::Overwrite, &index);
        assert!(
            draft.groups_refused,
            "AD2-refused: the form knows the group change did not go in"
        );
        assert!(matches!(
            draft.save(&crate::world::texts::Texts::new(), &campaign, &index, None).unwrap(),
            Saved::Unchanged(text) if text == file
        ));
        assert_eq!(fs::read(&path).unwrap(), file.as_bytes(), "AD2-refused-raw");
    }

    #[test]
    fn iter8_d2_other_edits_keep_unread_group_bytes() {
        let (dir, campaign, index, id, file) = unread_group_note();
        let item = &index.items[index.position(id).unwrap()];
        let mut draft = EditDraft::open(&campaign, &item.entry).unwrap();
        draft.now.words = "missing".into();
        let change = draft
            .save(&crate::world::texts::Texts::new(), &campaign, &index, None)
            .unwrap()
            .change();
        let saved = fs::read_to_string(dir.path().join("NPCs/Rook.md")).unwrap();
        let group_bytes = |text: &str| {
            text.split_once("splat_part_of:")
                .unwrap()
                .1
                .split_once("splat_status:")
                .unwrap()
                .0
                .to_owned()
        };
        assert_eq!(
            group_bytes(&saved),
            group_bytes(&file),
            "D2-other-save: unread groups must stay byte-identical"
        );
        let parsed = Entry::parse("NPCs/Rook.md", &saved).unwrap();
        assert_eq!(super::super::status(&parsed), "missing");
        assert_eq!(
            split_text(&saved, "Rook").map(|(_, text)| text),
            split_text(&file, "Rook").map(|(_, text)| text),
            "the form leaves the text"
        );
        change
            .undo(&crate::world::texts::Texts::new(), &campaign)
            .unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join("NPCs/Rook.md")).unwrap(),
            file
        );
    }

    #[test]
    fn iter8_d2_clean_edit_notices_repair_when_another_field_is_still_unread() {
        let (dir, campaign, _, _, file) = unread_group_note();
        // Two rejected lists: repairing Part of must work while Aliases is still unread.
        let file = file.replace("splat_part_of:", "aliases: [Rook, 17]\nsplat_part_of:");
        let path = dir.path().join("NPCs/Rook.md");
        fs::write(&path, &file).unwrap();
        let entry = Entry::parse("NPCs/Rook.md", &file).unwrap();
        assert_eq!(entry.flags.len(), 2);
        let mut draft = EditDraft::open(&campaign, &entry).unwrap();
        let start = file.find("splat_part_of:").unwrap();
        let end = file.find("splat_status:").unwrap();
        let repaired_file = format!("{}{}", &file[..start], &file[end..]);
        fs::write(&path, &repaired_file).unwrap();
        let repaired = Entry::parse("NPCs/Rook.md", &repaired_file).unwrap();
        assert_eq!(repaired.flags.len(), 1);
        assert_eq!(*entry.fields, *repaired.fields);
        assert!(!draft.dirty());
        assert!(
            draft.index_moved(&repaired),
            "D2-repair-refresh: changed read flags must refresh a clean form even when parsed fields are unchanged"
        );
    }

    /// The readable note that `world-part-of-safety` reports, byte for byte.
    fn safe_rook() -> (
        tempfile::TempDir,
        Campaign,
        Uuid,
        std::path::PathBuf,
        String,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Campaign::local(Uuid::new_v4(), "Sample", dir.path());
        super::super::create_entry(
            &campaign,
            "Added Guild",
            &super::super::WorldType::from_words("faction"),
        )
        .unwrap();
        super::super::create_entry(
            &campaign,
            "Outside Guild",
            &super::super::WorldType::from_words("faction"),
        )
        .unwrap();
        let id = Uuid::new_v4();
        let readable = format!(
            "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: world\nsplat_name: Safe Rook\nsplat_type: npc\nsplat_part_of: # Keep the stored groups.\n- \"[[Zarel|the Archdevil]]\" # Keep the alias.\nsplat_status: alive\n---\n\n# Safe Rook\n\nKeeps the gate.\n"
        );
        let path = dir.path().join("NPCs/Safe Rook.md");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, &readable).unwrap();
        (dir, campaign, id, path, readable)
    }

    const ZAREL: &str = "- \"[[Zarel|the Archdevil]]\" # Keep the alias.\n";
    const OUTSIDE: &str = "- '[[Outside Guild]]' # Added in Obsidian.\n";

    /// The draft after Overwrite, its index and campaign, the note's path, the disk text before
    /// Overwrite, the folder that holds them, and what the comparison said Overwrite would do.
    type Overwritten = (
        EditDraft,
        ContentIndex,
        Campaign,
        std::path::PathBuf,
        String,
        tempfile::TempDir,
        Vec<(&'static str, String)>,
    );

    /// Open the form, change the draft, let Obsidian add a group, then choose Overwrite.
    fn overwrite_after_outside_group(
        change: impl FnOnce(&mut EditDraft, &ContentIndex),
    ) -> Overwritten {
        overwrite_after(
            |readable| readable.replace(ZAREL, &format!("{ZAREL}{OUTSIDE}")),
            change,
        )
    }

    /// Open the form, change the draft, let Obsidian change the file, then choose Overwrite.
    fn overwrite_after(
        outside: impl FnOnce(&str) -> String,
        change: impl FnOnce(&mut EditDraft, &ContentIndex),
    ) -> Overwritten {
        let (dir, campaign, id, path, readable) = safe_rook();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let entry = &index.items[index.position(id).unwrap()].entry;
        let mut draft = EditDraft::open(&campaign, entry).unwrap();
        change(&mut draft, &index);
        let disk = outside(&readable);
        assert_ne!(disk, readable, "fixture: Obsidian changes the note");
        fs::write(&path, &disk).unwrap();
        assert!(
            draft
                .save(&crate::world::texts::Texts::new(), &campaign, &index, None)
                .unwrap()
                .waiting()
        );
        let (disk_text, theirs) = draft.disk.take().unwrap();
        assert_eq!(disk_text, disk, "fixture: the outside change is on disk");
        let effects = draft.overwrite_effects(theirs.as_ref().unwrap(), &index);
        assert!(matches!(
            draft.resolve(
                disk_text,
                theirs,
                design::DiskConflictChoice::Overwrite,
                &index
            ),
            Conflict::Overwrite
        ));
        (draft, index, campaign, path, disk, dir, effects)
    }

    #[test]
    fn iter10_d_sd1_overwrite_adds_the_draft_group_and_keeps_the_outside_group() {
        let added = std::cell::RefCell::new(Value::Null);
        let (mut draft, index, campaign, path, disk, _dir, effects) =
            overwrite_after_outside_group(|draft, index| {
                let at = index
                    .items
                    .iter()
                    .position(|item| item.entry.name == "Added Guild")
                    .unwrap();
                let link: Value = index.link_to(at).into();
                *added.borrow_mut() = link.clone();
                draft.now.groups.push(link);
            });
        assert_eq!(
            effects,
            [(
                "Part of",
                "Overwrite adds Added Guild and keeps Outside Guild from the note.".into()
            )],
            "SD1-preview-add: the choice names the group it adds and the one it keeps"
        );
        let change = draft
            .save(&crate::world::texts::Texts::new(), &campaign, &index, None)
            .unwrap()
            .change();
        let stored = stored_value(&index, added.into_inner());
        let added_line = format!(
            "- {}\n",
            serde_yaml_ng::to_string(&stored).unwrap().trim_end()
        );
        let expected = disk.replace(OUTSIDE, &format!("{OUTSIDE}{added_line}"));
        assert_eq!(
            fs::read(&path).unwrap(),
            expected.as_bytes(),
            "SD1-add: Overwrite saves A, B and C, with A and C as raw text"
        );
        change
            .undo(&crate::world::texts::Texts::new(), &campaign)
            .unwrap();
        assert_eq!(fs::read(&path).unwrap(), disk.as_bytes());
    }

    #[test]
    fn iter10_d_sd1_overwrite_removes_only_the_draft_group() {
        let (mut draft, index, campaign, path, disk, _dir, effects) =
            overwrite_after_outside_group(|draft, _| {
                draft.now.groups.clear();
            });
        assert_eq!(
            effects,
            [(
                "Part of",
                "Overwrite removes the Archdevil and keeps Outside Guild from the note.".into()
            )],
            "SD1-preview-remove: the choice names the group it removes and the one it keeps"
        );
        // Round 24 FD8: Status words are the DM's own text, so each has curly marks; `not set`
        // and link names have none.
        let mut theirs = draft.now.clone();
        theirs.words = "alive".into();
        let mut probe = draft.now.clone();
        probe.words = "ready".into();
        let now = std::mem::replace(&mut draft.now, probe);
        let start_status = std::mem::take(&mut draft.start.words);
        let status = |effects: Vec<(&str, String)>| {
            effects
                .into_iter()
                .find(|(label, _)| *label == "Status")
                .map(|(_, words)| words)
        };
        assert_eq!(
            status(draft.overwrite_effects(&theirs, &index)).as_deref(),
            Some("Overwrite saves “ready” in place of “alive”."),
            "iter-24-FD8-changed"
        );
        draft.start.words = "ready".into();
        draft.now.words = "ready".into();
        theirs.words = " ".into();
        assert_eq!(
            status(draft.overwrite_effects(&theirs, &index)).as_deref(),
            Some("Overwrite keeps not set from the note."),
            "iter-24-FD8-not-set"
        );
        draft.now = now;
        draft.start.words = start_status;
        draft
            .save(&crate::world::texts::Texts::new(), &campaign, &index, None)
            .unwrap()
            .change();
        assert_eq!(
            fs::read(&path).unwrap(),
            disk.replace(ZAREL, "").as_bytes(),
            "SD1-remove: Overwrite saves C alone, as raw text"
        );
    }

    const RESPELLED: &str = "- \"[[Zarel]]\" # Respelled in Obsidian.\n";
    const OTHER_SPELLING: &str = "- \"[[Factions/Added Guild|Guild]]\" # Added in Obsidian.\n";

    #[test]
    fn iter11_d_sd1_overwrite_removes_a_group_obsidian_respelled() {
        let (mut draft, index, campaign, path, disk, _dir, effects) = overwrite_after(
            |readable| readable.replace(ZAREL, RESPELLED),
            |draft, _| draft.now.groups.clear(),
        );
        assert_eq!(
            effects,
            [("Part of", "Overwrite removes Zarel.".into())],
            "SD1-preview-respelled: the choice names the respelled group it removes"
        );
        let change = draft
            .save(&crate::world::texts::Texts::new(), &campaign, &index, None)
            .unwrap()
            .change();
        let saved = fs::read_to_string(&path).unwrap();
        let entry = Entry::parse("NPCs/Safe Rook.md", &saved).unwrap();
        assert!(
            super::super::part_of(&entry).is_empty() && !saved.contains("Zarel"),
            "SD1-respelled: Overwrite removes the group whatever its spelling: {saved}"
        );
        // Neighbour: every other byte of the note stays as Obsidian left it.
        let part_of = "splat_part_of: # Keep the stored groups.\n";
        assert_eq!(
            saved,
            disk.replace(&format!("{part_of}{RESPELLED}"), ""),
            "SD1-respelled-raw"
        );
        change
            .undo(&crate::world::texts::Texts::new(), &campaign)
            .unwrap();
        assert_eq!(fs::read(&path).unwrap(), disk.as_bytes());
    }

    #[test]
    fn iter11_d_sd1_overwrite_adds_a_group_once_when_obsidian_added_it_too() {
        let (mut draft, index, campaign, path, disk, _dir, effects) = overwrite_after(
            |readable| readable.replace(ZAREL, &format!("{ZAREL}{OTHER_SPELLING}")),
            |draft, _| draft.now.groups.push("[[Added Guild]]".into()),
        );
        assert!(
            effects.iter().all(|(_, words)| !words.contains("adds")),
            "SD1-preview-same: the choice does not add a group the note has: {effects:?}"
        );
        // An old time on the file shows whether Save wrote it, even with the same bytes.
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let saved = draft
            .save(&crate::world::texts::Texts::new(), &campaign, &index, None)
            .unwrap();
        assert!(
            matches!(&saved, Saved::Unchanged(text) if *text == disk),
            "AD2-no-undo: nothing written, no Change"
        );
        assert_eq!(
            fs::metadata(&path).unwrap().modified().unwrap(),
            old,
            "AD2-no-write: the note is not written again"
        );
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            disk,
            "SD1-same-raw: one line for the group, in the note's own spelling"
        );
    }

    #[test]
    fn iter11_d_sd1_groups_compare_by_target() {
        let (_dir, campaign, _, _, _) = safe_rook();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let value = |text: &str| Value::String(text.into());
        let same = |a: &str, b: &str| super::super::has_group(&index, &[value(a)], &value(b));
        // Found notes: the target decides, whatever the folder, alias or case.
        assert!(same("[[Added Guild]]", "[[Factions/Added Guild|Guild]]"));
        assert!(same("[[added guild]]", "[[Factions/Added Guild.md]]"));
        assert!(!same("[[Added Guild]]", "[[Outside Guild]]"));
        // Missing notes: the link target, without alias or heading.
        assert!(same("[[Zarel|the Archdevil]]", "[[Zarel]]"));
        assert!(same("[[Zarel#Court]]", "[[zarel]]"));
        assert!(!same("[[Zarel]]", "[[Devils/Zarel]]"));
        // Plain text compares as written.
        assert!(same("Night Market", "Night Market"));
        assert!(!same("Night Market", "night market"));
        assert!(!same("Zarel", "[[Zarel]]"));
    }

    #[test]
    fn a_field_reload_waits_for_a_readable_note() {
        let (_dir, campaign, id, path, text) = safe_rook();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &index.items[index.position(id).unwrap()];
        let mut reader = Reader::default();
        let draft = EditDraft::inline_conflict(
            &campaign,
            &item.entry,
            &text,
            InlineField::Status,
            "away",
            "missing",
        )
        .unwrap();
        reader.edits.insert(id, draft);
        reader.resolve_conflict(item, &index, &campaign, design::DiskConflictChoice::Reload);
        let slot = super::super::Slot::Reloaded(campaign.id, id);
        let ticket = |reader: &Reader| {
            reader
                .held
                .results
                .get(&slot)
                .unwrap()
                .ticket_for_caller_test()
        };
        let press = ticket(&reader);
        crate::file_batch::fail_read(Some(&path));
        reader.check_disk(&index, Some(&campaign));
        reader.undo_result(press, Some(id), &campaign);
        crate::file_batch::fail_read(None);
        assert!(
            reader
                .error
                .as_deref()
                .is_some_and(|error| error.contains("Safe Rook.md")),
            "Undo reload names the unreadable note"
        );
        reader.undo_result(ticket(&reader), Some(id), &campaign);
        assert_eq!(
            reader.edits[&id].typed(),
            "missing",
            "retry restores the discarded status"
        );
    }

    #[test]
    fn undo_discard_keeps_a_later_field_conflict() {
        use splat_content::recovery::{Drafts, Kind};

        let (_dir, campaign, id, path, original) = safe_rook();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &index.items[index.position(id).unwrap()];
        let other = index
            .items
            .iter()
            .find(|i| i.entry.name == "Added Guild")
            .unwrap();
        let field = InlineField::Occupation;
        let outside = |job: &str| {
            original.replace(
                "splat_type: npc",
                &format!("splat_type: npc\nsplat_occupation: {job}"),
            )
        };
        let undo = |reader: &mut Reader| {
            reader
                .footer_plain(item, &index, Some(&campaign), |_, _| {})
                .into_iter()
                .find_map(|line| line.press_undo())
        };
        for compact in [false, true] {
            let new_reader = || Reader {
                compact,
                ..Reader::default()
            };
            let kind = || {
                if compact {
                    Kind::LOOKUP_READER
                } else {
                    Kind::WORLD_READER
                }
            };
            let restart = |reader: &mut Reader| {
                let mut drafts = Drafts::new(Some(campaign.id));
                reader.recover(&mut drafts, kind(), &campaign, Some(&index));
                drafts.restart();
                *reader = new_reader();
                reader.recover(&mut drafts, kind(), &campaign, Some(&index));
                reader.open_item(item);
            };
            fs::write(&path, &original).unwrap();
            let mut reader = new_reader();
            reader.open_item(item);
            reader.press_change(field.key(), item);
            reader.set_field_text(campaign.id, field, "Scout");
            fs::write(&path, outside("Guard")).unwrap();
            reader.save_field(field, item, &index, &campaign);
            restart(&mut reader);
            reader.discard_draft(id);

            reader.open_item(other);
            reader.press_change("relationships", other);
            reader.set_field_text(campaign.id, InlineField::Relationships, "Owes Rook");
            reader.open_item(item);
            reader.press_change(field.key(), item);
            let stale = undo(&mut reader).expect("another note and inspection keep Undo");
            reader.set_field_text(campaign.id, field, "Pilot");
            let offered = undo(&mut reader).is_some();
            let file = outside("Captain");
            fs::write(&path, &file).unwrap();
            if compact {
                reader.accept_field(field, item, &index, &campaign);
            } else {
                reader.save_fields_due(reader.next_field_save().unwrap(), &index, &campaign);
            }
            reader.footer_press(stale, Some(id), &campaign, None);
            restart(&mut reader);
            assert_eq!(
                reader.edits.get(&id).map(EditDraft::typed),
                Some("Pilot"),
                "keep the second conflict"
            );
            assert!(!offered, "typing ends the review Undo");
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                file,
                "keep the outside file"
            );
            reader.open_item(other);
            assert_eq!(
                reader.field_words(InlineField::Relationships),
                Some("Owes Rook"),
                "keep the unrelated draft"
            );
            let mut drafts = Drafts::new(Some(campaign.id));
            for _ in 0..3 {
                reader.recover(&mut drafts, kind(), &campaign, Some(&index));
                drafts.finish();
            }
            assert_eq!(
                drafts.encodings(kind()),
                1,
                "idle reader fields, compact {compact}"
            );
        }
    }

    #[test]
    fn lead_review_a_discarded_draft_belongs_to_its_campaign() {
        // Lookup keeps its reader across a campaign change. A draft let go in one campaign
        // offers its Undo discard (and its lost-note warning) only there.
        let campaign = |dir: &std::path::Path| Campaign::local(Uuid::new_v4(), "Sample", dir);
        let (home_dir, other_dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (home, other) = (campaign(home_dir.path()), campaign(other_dir.path()));
        let id = super::super::create_entry(&home, "Rook", &super::super::WorldType::NPC).unwrap();
        let index = ContentIndex::load(&[], Some(&home)).unwrap();
        let entry = &index.items[index.position(id).unwrap()].entry;
        let mut draft = EditDraft::open(&home, entry).unwrap();
        draft.now.words = "gone".into();
        let mut reader = Reader::default();
        reader
            .held
            .results
            .record(super::super::ReaderResult::Discarded(id, Box::new(draft)));
        // Review finding 6: the edit form of another note (Vell) leaves Rook's draft let go.
        let vell =
            super::super::create_entry(&home, "Vell", &super::super::WorldType::NPC).unwrap();
        let index = ContentIndex::load(&[], Some(&home)).unwrap();
        reader.begin_edit(&home, &index.items[index.position(vell).unwrap()]);
        assert!(
            reader
                .held
                .results
                .get(&super::super::Slot::Discarded(home.id, id))
                .is_some(),
            "finding-6-other-form-keeps-it"
        );
        // The note goes in its own campaign: the Undo is offered there.
        fs::remove_file(home_dir.path().join(&entry.path)).unwrap();
        let home_index = ContentIndex::load(&[], Some(&home)).unwrap();
        // R3f X42 and round 27 FC1: its Undo is in the pane's footer, whatever entry is open
        // there, by the draft's own name, from one place (`discarded_shows`).
        let open = Uuid::new_v4();
        assert_eq!(
            reader.discarded_shows(&home, open, &home_index),
            Some("Rook"),
            "owner-home"
        );
        // The lost draft's notices hold no second Undo of it.
        assert!(reader.lost_drafts(&home_index).is_empty(), "one-place");
        // Another campaign has no such note either, but the draft is not its own.
        let other_index = ContentIndex::load(&[], Some(&other)).unwrap();
        assert!(
            reader.discarded_shows(&other, open, &other_index).is_none(),
            "owner-other"
        );
        // A press queued before the campaign switch must leave the ticket
        // available back home, even with a different note on screen.
        let ticket = |reader: &Reader| {
            reader
                .held
                .results
                .get(&super::super::Slot::Discarded(home.id, id))
                .unwrap()
                .ticket_for_caller_test()
        };
        reader.undo_result(ticket(&reader), Some(open), &other);
        assert!(
            !reader.edits.contains_key(&id),
            "refuse a different campaign"
        );
        reader.undo_result(ticket(&reader), Some(vell), &home);
        assert_eq!(
            reader.edits.get(&id).map(EditDraft::typed),
            Some("gone"),
            "restore the missing note's draft"
        );
    }

    #[test]
    fn save_writes_every_change_once_keeps_the_identity_and_undoes() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Campaign::local(Uuid::new_v4(), "Sample", dir.path());
        let place = super::super::create_entry(
            &campaign,
            "Watch House",
            &super::super::WorldType::LOCATION,
        )
        .unwrap();
        let id = super::super::create_generated(
            &campaign,
            &crate::npc_generator::Generated {
                name: "Rook".into(),
                attributes: ["A scar".into(), "Quiet".into(), "The gate key".into()],
            },
        )
        .unwrap();
        let path = dir.path().join("NPCs/Rook.md");
        let before = fs::read_to_string(&path).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let entry = &index.items[index.position(id).unwrap()].entry;
        let mut draft = EditDraft::open(&campaign, entry).unwrap();
        assert!(!draft.dirty());
        draft
            .now
            .groups
            .push(Value::String("[[Watch House]]".into()));
        assert!(
            draft.dirty(),
            "FD6-group-dirty: a group-only edit is unsaved"
        );
        draft.now.groups.clear();
        assert!(!draft.dirty());
        // The text is not the form's: the DM writes it where it is read, and the form's Save
        // saves its unsaved words first, then writes the values.
        let texts = crate::world::texts::Texts::new();
        let item = &index.items[index.position(id).unwrap()];
        let words = texts
            .view(&campaign, item, crate::world::texts::Place::World)
            .unwrap()
            .words;
        assert!(words.starts_with("- **Look:** A scar"), "{words}");
        let typed = format!("{words}\nOwes Nell a favour.\n");
        texts.edited(campaign.id, id, crate::world::texts::Place::World, &typed);
        draft.now.home = Some("[[East Gate]]".into());
        assert!(draft.dirty(), "a home base alone marks the form as changed");
        draft.now.words = " missing ".into();
        draft.now.place = serde_yaml_ng::to_value(EntryRef::id(place)).ok();
        draft.now.groups = vec![Value::String("[[Watch House]]".into())];
        assert!(draft.dirty());
        let mut drafts = splat_content::recovery::Drafts::new(Some(campaign.id));
        let mut reader = Reader::default();
        reader.edits.insert(id, draft);
        reader.recover(
            &mut drafts,
            splat_content::recovery::Kind::WORLD_READER,
            &campaign,
            Some(&index),
        );
        drafts.restart();
        let mut restored = Reader::default();
        restored.recover(
            &mut drafts,
            splat_content::recovery::Kind::WORLD_READER,
            &campaign,
            Some(&index),
        );
        let mut draft = restored.edits.remove(&id).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        let change = draft
            .save(&texts, &campaign, &index, None)
            .unwrap()
            .change();
        let after = fs::read_to_string(&path).unwrap();
        let saved = Entry::parse("NPCs/Rook.md", &after).unwrap();
        assert_eq!(saved.id, id);
        assert_eq!(super::super::status(&saved), "missing");
        assert_eq!(
            world_field(&saved, "in").and_then(Value::as_str),
            Some("[[Locations/Watch House|Watch House]]")
        );
        assert_eq!(
            world_field(&saved, "home").and_then(Value::as_str),
            Some("[[East Gate]]")
        );
        assert_eq!(
            super::super::part_of(&saved),
            vec![&Value::String("[[Watch House]]".into())]
        );
        assert!(after.contains("\n# Rook\n"));
        assert!(after.ends_with("Owes Nell a favour.\n"));
        // What it undoes to: exactly the bytes the write replaced, which hold the typed words:
        // they were saved first (`Texts::whole`), so Undo keeps them.
        assert_eq!(
            (change.before(), change.word.as_str()),
            (
                format!("{before}\nOwes Nell a favour.\n").as_str(),
                "Saved “Rook” in NPCs/Rook.md."
            )
        );
        drop(texts);
        change
            .undo(&crate::world::texts::Texts::new(), &campaign)
            .unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), change.before());
        fs::write(&path, &after).unwrap();

        // Words added on disk under a draft of values are not the form's: Save keeps them and
        // writes the value.
        let entry = Entry::parse("NPCs/Rook.md", &after).unwrap();
        let mut draft = EditDraft::open(&campaign, &entry).unwrap();
        draft.now.words = "dead".into();
        let outside = format!("{after}From Obsidian.\n");
        fs::write(&path, &outside).unwrap();
        let kept = draft
            .save(&crate::world::texts::Texts::new(), &campaign, &index, None)
            .unwrap()
            .change();
        assert!(kept.after().ends_with("From Obsidian.\n") && kept.after().contains("dead"));
        assert_eq!(kept.before(), outside);
        // X1: the file at the path now holds another note with the same values: the form is
        // bound to its note's id, so its Save writes nothing there.
        let entry = Entry::parse("NPCs/Rook.md", kept.after()).unwrap();
        let mut draft = EditDraft::open(&campaign, &entry).unwrap();
        draft.now.words = "waiting".into();
        let stranger = kept
            .after()
            .replace(&id.to_string(), &Uuid::new_v4().to_string());
        assert_ne!(stranger, kept.after(), "another note's id");
        fs::write(&path, &stranger).unwrap();
        assert!(
            draft
                .save(&crate::world::texts::Texts::new(), &campaign, &index, None)
                .is_err(),
            "X1: another note is not this one"
        );
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            stranger,
            "X1: its bytes kept"
        );
        fs::write(&path, kept.after()).unwrap();
        // A value changed on disk under the draft writes nothing: the DM chooses.
        let entry = Entry::parse("NPCs/Rook.md", kept.after()).unwrap();
        let mut draft = EditDraft::open(&campaign, &entry).unwrap();
        draft.now.words = "ready".into();
        fs::write(&path, kept.after().replace("dead", "fled")).unwrap();
        assert!(
            draft
                .save(&crate::world::texts::Texts::new(), &campaign, &index, None)
                .unwrap()
                .waiting()
        );
        assert!(draft.disk.is_some());
        let invalid = "---\nsplat_schema: 2\nsplat_id: [\n---\n";
        fs::write(&path, invalid).unwrap();
        draft.now.groups.clear();
        assert!(
            draft
                .save(&crate::world::texts::Texts::new(), &campaign, &index, None)
                .unwrap()
                .waiting()
        );
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            invalid,
            "FD6-two-faults: an unreadable disk file and group draft do not write"
        );
    }
}

/// The values on disk changed under the draft: what Overwrite would do to each.
pub struct ConflictView {
    /// `<name> changed on disk. Your draft is safe until you choose.`
    pub words: String,
    pub effects: Vec<(String, String)>,
}

/// What a pending draft allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveOffer {
    /// The file changed on disk: the comparison's choices stand in the save row's place.
    Choosing,
    /// Save is off: `No changes to save.`
    NoChanges,
    /// Save writes the form.
    Save,
}

pub struct DraftView {
    /// The values to review before applying a recovered draft.
    pub changes: Vec<(&'static str, String)>,
    pub conflict: Option<ConflictView>,
    /// What the save row offers (`EditDraft::save_offer`): the one rule of its `Save changes`
    /// and of Ctrl+S.
    pub save: SaveOffer,
    /// A Log field of this note waits for the form.
    pub log_waits: bool,
}

impl Reader {
    /// The open edit form of the note `item`, following its file first (`follow_file`). It
    /// also ends `Undo reload` once the DM edits after a Reload.
    pub fn draft_view(
        &mut self,
        item: &Item,
        index: &ContentIndex,
        campaign: &Campaign,
    ) -> Option<DraftView> {
        let id = item.entry.id;
        // Borrow the draft for this draw without closing and reopening the form.
        let mut draft = self.edits.drafts.remove(&id)?;
        if draft.campaign != campaign.id {
            self.edits.insert(id, draft);
            return None;
        }
        // The form and its save row are on screen this frame (`sync_forms`).
        self.form_drawn = Some(id);
        self.follow_file(&mut draft, item, campaign);
        if draft.reloaded.is_some() && !draft.now_is_start() {
            draft.reloaded = None;
            self.end(super::Slot::Reloaded(campaign.id, id));
        }
        let mut changes = Vec::new();
        let changed = draft.now.changed(&draft.start);
        for (label, changed, value) in [
            ("Stat block", changed.creature, &draft.now.creature),
            ("Place", changed.place, &draft.now.place),
            ("Home base", changed.home, &draft.now.home),
        ] {
            if changed {
                changes.push((
                    label,
                    value
                        .as_ref()
                        .map_or_else(|| "not set".into(), |value| value_name(index, value, label)),
                ));
            }
        }
        if changed.groups {
            changes.push((
                "Part of",
                if draft.now.groups.is_empty() {
                    "not set".into()
                } else {
                    draft
                        .now
                        .groups
                        .iter()
                        .map(|value| value_name(index, value, "group"))
                        .collect::<Vec<_>>()
                        .join(", ")
                },
            ));
        }
        if changed.words {
            changes.push((
                draft.now.field.label(item),
                if draft.now.words.trim().is_empty() {
                    "not set".into()
                } else {
                    draft.now.words.clone()
                },
            ));
        }
        let conflict = draft.disk.as_ref().map(|(_, theirs)| {
            let effects = theirs
                .as_ref()
                .map(|theirs| draft.overwrite_effects(theirs, index))
                .unwrap_or_default()
                .into_iter()
                .map(|(label, words)| (label.to_string(), words.to_string()))
                .collect();
            ConflictView {
                words: format!(
                    "{} changed on disk. Your draft is safe until you choose.",
                    draft.name
                ),
                effects,
            }
        });
        let view = DraftView {
            changes,
            conflict,
            save: draft.save_offer(),
            log_waits: super::takes_log(item, index) && self.log_waits((campaign.id, id)),
        };
        self.edits.insert(id, draft);
        Some(view)
    }

    #[cfg(test)]
    pub(super) fn set_draft_status(&mut self, id: Uuid, words: &str) {
        if let Some(draft) = self.edits.drafts.get_mut(&id) {
            words.clone_into(&mut draft.now.words);
        }
    }

    /// A recovered draft can contain several edits. Keep testing their conflict handling
    /// through the reader even though ordinary edits now commit one field at a time.
    #[cfg(any(test, feature = "test-support"))]
    pub fn restore_group_draft(
        &mut self,
        campaign: &Campaign,
        item: &Item,
        group: &str,
        status: Option<&str>,
    ) {
        let mut draft = EditDraft::open(campaign, &item.entry).expect("recoverable note");
        draft.now.groups.push(format!("[[{group}]]").into());
        if let Some(status) = status {
            status.clone_into(&mut draft.now.words);
        }
        self.edits.insert(item.entry.id, draft);
    }

    /// The DM's choice between the draft and the note on disk: Overwrite saves the draft's own
    /// changes over the file; Reload takes the file, with `Undo reload`.
    pub fn resolve_conflict(
        &mut self,
        item: &Item,
        index: &ContentIndex,
        campaign: &Campaign,
        choice: crate::design::DiskConflictChoice,
    ) -> Option<Nav> {
        let id = item.entry.id;
        let mut draft = self.edits.remove(&id)?;
        let Some((disk, theirs)) = draft.disk.take() else {
            self.edits.insert(id, draft);
            return None;
        };
        let overwrite = matches!(
            draft.resolve(disk, theirs, choice, index),
            Conflict::Overwrite
        );
        if !overwrite && draft.reloaded.is_some() {
            self.held
                .results
                .record(super::ReaderResult::Reloaded(campaign.id, id));
        }
        if overwrite {
            let go = self.save_taken(id, draft, campaign, index)?;
            return self.settle(go);
        }
        self.edits.insert(id, draft);
        None
    }

    /// `Save changes`.
    pub fn save_draft(
        &mut self,
        item: &Item,
        index: &ContentIndex,
        campaign: &Campaign,
    ) -> Option<Nav> {
        let id = item.entry.id;
        let draft = self.edits.remove(&id)?;
        if draft.campaign != campaign.id {
            self.edits.insert(id, draft);
            return None;
        }
        let go = self.save_taken(id, draft, campaign, index)?;
        self.settle(go)
    }

    /// `Discard` (a form with changes, which waits for its Undo) or `Cancel` (a clean form).
    pub fn discard_draft(&mut self, id: Uuid) {
        if let Some(draft) = self.edits.remove(&id) {
            self.discard_taken(id, draft);
        }
    }
}
