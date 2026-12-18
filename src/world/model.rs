//! The reader as plain data and acts, for the GPUI reader (`gui::pages::world::reader`). Each act
//! (`Reader::rename_note`, `rename_file`, `separate`, `check_disk`, `title_facts`) writes, records its result and says what the page does next in one place.
//!
//! Nothing here draws. A view reads the facts (`TitleFacts`, `BodyFacts`, `ValueRow`, …), draws
//! them its own way, and calls the act a press asks for. An act returns the `Nav` the page takes,
//! and the reader follows it.
use super::rename_file::{Ended, RenameMove};
use super::*;
use crate::design::outcome::{Messages, plain};

/// The title line: the title, its kind line, and which actions follow it.
pub struct TitleFacts {
    pub title: String,
    pub kind_line: String,
    /// The reader can add a Log entry to this note.
    pub add_log: bool,
    /// `Start fight`, with its fight; `start_blocked` says why it waits.
    pub start: Option<StartFight>,
    /// `Add to fight` while a run is open.
    pub add: Option<StartFight>,
}

/// A press on the title line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TitleAct {
    StartFight,
    AddToFight(Option<AddToFight>),
    AddToLog,
}

/// The note's file line: its path and whether `Edit in Obsidian` may open it.
pub struct FileLineFacts {
    pub path: String,
    pub editor: bool,
    /// Another note has its name: the line names the file whole.
    pub shared_name: bool,
}

/// How a file rename ended at a frame (`Reader::follow_rename`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenameEnd {
    /// Its files are written.
    Written,
    /// It did not happen, and its row says why.
    Refused,
}

/// What the read view draws between the title and the values, and how the body reads.
pub struct BodyFacts {
    pub file_line: Option<FileLineFacts>,
    /// The Part of list that could not be read: the reason cut and whole, and whether the file
    /// line above has the editor link (else the warning has its own).
    pub unread: Option<(String, String)>,
    /// Every other value not read: the words cut and whole.
    pub notices: Vec<(String, String)>,
    /// The file's name is not the note's: the file's stem, and the file that takes the note's
    /// name when it can.
    pub rename: Option<(String, Option<String>)>,
    /// This note's file rename is checking the files (`rename_file`).
    pub renaming: bool,
    /// Why the file rename waits: this note's check runs, or another note's.
    pub rename_blocked: Option<&'static str>,
    /// Why the last file rename of this note did not happen.
    pub rename_refused: Option<String>,
    /// Two files claim this note: each file with its repair's words and help, first the one to
    /// keep.
    pub duplicates: Vec<(DuplicateCopy, String, Option<String>)>,
    /// The index's warnings on this note.
    pub warnings: Vec<String>,
    /// The note is a World entry with editable values (Stat block, Place, Part of, Status).
    pub values: bool,
    /// The note is a duplicate: its values read only.
    pub duplicate_values: bool,
    /// The note has prose to read.
    pub has_prose: bool,
    /// Choose a type or change the existing type in either reader.
    pub make_type: bool,
    /// The reader shows the body as a plain note (Markdown and related), else as an entry.
    pub plain_note: bool,
}

/// What a value row shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValueShown {
    /// A link to the note at this place in the index.
    Link(usize, String),
    /// A link that matches several notes: its warning words, which open the chooser.
    PlaceChoices(String),
    /// A link to no note: its words, with ` · Not found`.
    Missing(String),
    NotSet,
    NotRead,
    /// A text field's words.
    Words(String),
    /// A list of notes, each as a link or a missing name.
    Groups(Vec<(String, Option<usize>)>),
}

impl ValueShown {
    fn linked(item: &Item, index: &ContentIndex, key: &str, label: &str, use_cache: bool) -> Self {
        let entry = &item.entry;
        if is_link_list(key) {
            let shown = |name: &str, target: Option<usize>| {
                (
                    target.map_or_else(|| name.to_owned(), |at| index.shown_name(at)),
                    target,
                )
            };
            return Self::Groups(if use_cache && key == "part_of" {
                index
                    .groups_of(entry)
                    .iter()
                    .map(|(name, target)| shown(name, *target))
                    .collect()
            } else {
                link_values(entry, key)
                    .iter()
                    .map(|value| shown(&link_name(value, label), index.world_value_target(value)))
                    .collect()
            });
        }
        let Some(value) = reader_field(entry, key) else {
            return Self::NotSet;
        };
        let place = use_cache && key == "in";
        let target = if place {
            index.place_of(entry.id)
        } else {
            index.world_value_target(value)
        };
        if let Some(at) = target {
            Self::Link(at, index.shown_name(at))
        } else if place && !index.place_choices(entry.id).is_empty() {
            Self::PlaceChoices(place_choices_words(
                &link_name(value, label),
                index.place_choices(entry.id).len(),
            ))
        } else {
            Self::Missing(link_name(value, label))
        }
    }
}

pub const FINISH_FIELD_EDIT: Sentence =
    crate::sentence!("Finish editing this note’s fields in World or Lookup first.");

/// One labelled value of an entry, with its Change.
pub struct ValueRow {
    pub key: &'static str,
    pub label: &'static str,
    pub value: ValueShown,
    /// Why Change waits, while the value is not read.
    pub blocked: Option<String>,
}

/// The open picker of a value.
pub struct PickerView {
    pub key: &'static str,
    /// The search field's name and placeholder (`Find a location`).
    pub label: &'static str,
    /// The search is to open, once, as the picker opens.
    pub focus: bool,
}

/// A press in an open picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickAct {
    /// A match, by its place in the index.
    Match(usize),
    /// Remove one link by its place in the list.
    Remove(usize),
    /// `Clear value`.
    Clear,
    Cancel,
    /// Create the suggested type immediately.
    Create(String, Option<Uuid>),
    /// Commit the type and parent chosen in the preview.
    CreateChosen,
}

/// A type and parent chosen before the target file exists.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FieldCreation {
    /// Only a source the DM can open belongs in the list of drafts to finish.
    #[serde(skip)]
    pub(super) source: Option<String>,
    pub name: String,
    pub kind: WorldType,
    pub place: Option<Uuid>,
}

impl FieldCreation {
    fn suggested(item: &Item, key: &str, name: &str, place: Option<Uuid>) -> Option<Self> {
        let kind = field_creation(key)?.kind();
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        Some(Self {
            source: Some(item.entry.name.clone()),
            name: name.to_owned(),
            kind,
            place,
        })
    }
}

/// What a picker press hands the writer: a value, or a note to make that then becomes the value
/// (Place) or joins the list (Part of).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Chosen {
    Value(FieldValue),
    New(FieldCreation),
}

/// A picker returns one note, a list of notes, or no note. Clearing a list
/// removes only the links the DM saw, so later additions on disk stay.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum FieldValue {
    Note(Value),
    Notes(Vec<Value>),
    NoNote,
}

impl FieldValue {
    /// Clear a link list by removing each shown link from the file's list.
    pub(crate) fn cleared(key: &str) -> Self {
        if is_link_list(key) {
            Self::Notes(Vec::new())
        } else {
            Self::NoNote
        }
    }

    pub(crate) fn into_value(self) -> Value {
        match self {
            Self::Note(value) => value,
            Self::Notes(values) => Value::Sequence(values),
            Self::NoNote => Value::Null,
        }
    }
}

/// An open `Add to Log` field.
pub struct LogFieldView {
    pub offer: Option<String>,
    pub more: bool,
    pub moved: bool,
    pub reminder: Option<String>,
    /// `[[Session 1]], Day 2:` in the session's name, or none.
    pub stamp: Option<String>,
    pub use_current: Option<String>,
    pub words: String,
    /// The field's accessible name: `Log line for <name>`.
    pub name: String,
    /// The words came from a done scene: the field selects them once.
    pub select: bool,
    /// The field just opened: it takes the keyboard once (`Add to Log`).
    pub focus: bool,
}

/// The join form of an NPC with no stat block, while a run is open.
pub struct JoinView {
    pub title: String,
    /// The stat block chosen, by its place and name with source.
    pub stat_block: Option<(usize, String)>,
    /// `Save this as their stat block`, when the form may save it.
    pub save: Option<bool>,
    pub sides: Vec<String>,
    pub side: String,
    pub initiative: String,
    pub initiative_error: Option<&'static str>,
}

fn initiative(words: &str) -> Result<Option<i64>, &'static str> {
    match words.trim() {
        "" => Ok(None),
        text => design::parse_signed(text)
            .map(Some)
            .ok_or("Initiative must be a whole number."),
    }
}

/// A press in the join form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JoinAct {
    Choose(usize),
    Save(bool),
    Side(String),
    Initiative(String),
    Add,
    Cancel,
}

/// What a footer press asks of the view beside the reader's own state: words to copy, a link to
/// open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Copy(String),
    Edit(std::path::PathBuf),
}

/// The name and warning icon of a missing link.
pub fn missing_text(name: &str) -> String {
    format!("{} {name}", design::icons::WARN)
}

impl Reader {
    /// The entry on show.
    pub fn showing(&self) -> Option<Uuid> {
        self.showing
    }

    /// The disk is read again only at a new load of the index: a change's result ends when its
    /// file no longer holds what the change wrote, and so does the kept form's notice.
    pub fn check_disk(&mut self, index: &ContentIndex, campaign: Option<&Campaign>) {
        if self.disk_checked == Some(index.generation()) {
            return;
        }
        self.disk_checked = Some(index.generation());
        // Undo or another reader can replace the value under an untouched field.
        // Leave pending words open for the usual conflict check on save.
        if let Some(id) = self.showing
            && let Some(at) = index.position(id)
            && let Some(fields) = self.held.fields.write().inline.drafts.get_mut(&id)
        {
            fields.retain(|draft| {
                let entry = &index.items[at].entry;
                draft.dirty()
                    || (draft.field.read(entry) == draft.start
                        && draft.field.unread(entry).is_some() == draft.was_unread)
            });
        }
        let unchanged = |path: std::path::PathBuf, expected: &str| {
            #[cfg(any(test, feature = "test-support"))]
            READER_FILE_READS.with(|reads| reads.set(reads.get() + 1));
            batch::FileState::read(&path, Some(expected.as_bytes()))
                .changed_file()
                .is_none()
        };
        // Only the owners of the campaign just read (`kept::Kept::disk_changed_in`): another
        // campaign's results stay while their files were not read. A change of a note's file
        // ends that note's change result (one read per note the DM changed this session, at a
        // new load only). A file rename's result ends when its file no longer holds its note
        // and the bytes the rename left (moved away, changed, or another note in its place);
        // a linking file that holds other bytes leaves its Undo for good. Every other result
        // stays as it was.
        if let Some(campaign) = campaign {
            self.held
                .results
                .disk_changed_in(campaign.id, |result| match result {
                    ReaderResult::Change(_, change) | ReaderResult::Identity(change) => {
                        unchanged(campaign.path.join(&change.path), change.after())
                    }
                    ReaderResult::Reloaded(_, id) => {
                        let mut inputs = self.held.fields.write();
                        let Some((path, expected)) = inputs
                            .forms
                            .get(id)
                            .and_then(|draft| draft.reload_file(campaign))
                        else {
                            return false;
                        };
                        if !crate::library::note_path_changed(&campaign.path, path)
                            && unchanged(campaign.path.join(path), expected)
                        {
                            true
                        } else {
                            inputs.forms.remove(id);
                            false
                        }
                    }
                    ReaderResult::FileRename(owner, rename) => {
                        let expected = rename.written(&campaign.path);
                        let holds = super::texts::file_id(&owner.path, expected) == Some(owner.id)
                            && unchanged(campaign.path.join(&owner.path), expected);
                        rename.links_read_again();
                        holds
                    }
                    _ => true,
                });
        }
        if self.kept.as_ref().is_some_and(|(path, text)| {
            campaign.is_none_or(|campaign| !unchanged(campaign.path.join(path), text))
        }) {
            self.kept = None;
        }
    }

    /// The passage a link or a check asked to show, once, for the entry `id`.
    pub fn take_passage_for(&mut self, id: Uuid) -> Option<super::Passage> {
        self.passage
            .take_if(|(document, _)| document.is_none_or(|to| to == id))
            .map(|(_, target)| target)
    }

    /// Title actions and roll table controls use the same permission, also during draft review.
    pub fn can_log(&self, item: &Item, index: &ContentIndex, campaign: &Campaign) -> bool {
        edit::editable(item, index) && !self.reviewing(item.entry.id, campaign)
    }

    /// The title line's words and actions.
    pub fn title_facts(
        &self,
        item: &Item,
        index: &ContentIndex,
        campaign: Option<&Campaign>,
    ) -> TitleFacts {
        let id = item.entry.id;
        let title = item.reading().map_or_else(
            || index.name_of(item).to_owned(),
            |reading| reading.title.clone(),
        );
        let editing = campaign.is_some_and(|campaign| self.editing(id, campaign));
        let add_log = campaign.is_some_and(|campaign| self.can_log(item, index, campaign));
        let duplicate = index.duplicate_world.contains_key(&item.entry.path);
        let kind = ReaderStatus::of(item, index, campaign.is_some()).kind_words(item, duplicate);
        let kind_line = if self.compact && campaign.is_some() && duplicate {
            format!("{kind} · {} · {}", item.owner, item.entry.path)
        } else {
            format!("{kind} · {}", item.owner)
        };
        // While a run is open, `Add to fight` takes the place of `Start fight`.
        let start = (self.sides.is_none() && !self.beside_editor && !editing)
            .then(|| start_fight(item, index))
            .flatten();
        let add = self
            .sides
            .is_some()
            .then(|| start_fight(item, index))
            .flatten()
            .filter(|fight| {
                let form_open = self.adding.contains_key(&(self.run_owner, id));
                let elsewhere = self.in_run.contains_key(&id) || editing || form_open;
                !fight.npc || !elsewhere
            });
        TitleFacts {
            title,
            kind_line,
            add_log,
            start,
            add,
        }
    }

    /// A press on the title line.
    pub fn press_title(
        &mut self,
        act: TitleAct,
        item: &Item,
        index: &ContentIndex,
        campaign: Option<&Campaign>,
    ) {
        let facts = self.title_facts(item, index, campaign);
        let id = item.entry.id;
        match act {
            TitleAct::StartFight => {
                if self.start_blocked.is_none() {
                    self.start_fight = facts.start;
                }
            }
            TitleAct::AddToFight(shown) => {
                if let Some(add) = facts.add
                    && add.addition(id) == shown
                {
                    match shown {
                        Some(add) => self.add_to_fight = Some(add),
                        None => {
                            self.adding.insert(
                                (self.run_owner, id),
                                Adding::new(item, index, self.sides.as_deref()),
                            );
                        }
                    }
                }
            }
            TitleAct::AddToLog => {
                if let Some(campaign) = campaign.filter(|_| facts.add_log) {
                    if let Some(open) = self.held.fields.write().logs.get_mut(&(campaign.id, id)) {
                        open.field.focus = true;
                        return;
                    }
                    self.open_log(campaign.id, id, &item.entry.name, "");
                }
            }
        }
    }

    /// A press on a roll table's control in this note's words (`roll_table::TableAct`): `Add
    /// to Log` opens the note's Log field with the result's words; `Add to roll tables` writes
    /// the table's marker into the note, with its Undo. Both only where the title line offers
    /// `Add to Log` (the note is the campaign's to change).
    pub fn press_table(
        &mut self,
        act: crate::roll_table::TableAct,
        item: &Item,
        index: &ContentIndex,
        campaign: Option<&Campaign>,
    ) -> Option<Nav> {
        let campaign = campaign.filter(|campaign| self.can_log(item, index, campaign))?;
        match act {
            crate::roll_table::TableAct::Log(roll) => {
                if self
                    .held
                    .fields
                    .read()
                    .logs
                    .get(&(campaign.id, item.entry.id))
                    .is_some_and(|open| {
                        !open.field.words.trim().is_empty()
                            || matches!(open.source, LogSource::Reminder(_))
                    })
                {
                    self.error =
                        Some("Finish or discard the open Log line before adding this roll.".into());
                    return None;
                }
                self.open_log(campaign.id, item.entry.id, &item.entry.name, roll.words());
                None
            }
            crate::roll_table::TableAct::Mark(table) => {
                let go = self.table_marked(campaign, item, index, table)?;
                self.settle(go)
            }
        }
    }

    /// What the read view draws between the title and the values. It reads the note's file
    /// only at a new load of the index (`refresh_group_fault`).
    /// The place loop's warning of the entry on show, made once for the entry and the index.
    fn loop_words(&mut self, item: &Item, index: &ContentIndex) -> Option<String> {
        let id = item.entry.id;
        match &self.loop_words {
            Some((kept, load, words)) if *kept == id && *load == index.generation() => {
                words.clone()
            }
            _ => {
                let words = index.place_loop_words(id);
                self.loop_words = Some((id, index.generation(), words.clone()));
                words
            }
        }
    }

    pub fn body_facts(
        &mut self,
        item: &Item,
        index: &ContentIndex,
        campaign: Option<&Campaign>,
    ) -> BodyFacts {
        let id = item.entry.id;
        let editing = campaign.is_some_and(|campaign| self.editing(id, campaign));
        if !editing && let Some(campaign) = campaign {
            self.refresh_group_fault(item, index.generation(), || {
                note_path(&campaign.path, &item.entry.path)
                    .ok()
                    .and_then(|path| fs::read_to_string(path).ok())
            });
        }
        let file_line = ((item.is_world_note() || item.entry.kind == "world")
            && item.is_private()
            && campaign.is_some())
        .then(|| FileLineFacts {
            path: item.entry.path.clone(),
            editor: !(self.group_error && self.group_error_unread_file),
            shared_name: index
                .position(item.entry.id)
                .is_some_and(|at| index.shares_name(at)),
        });
        let fault = self.group_fault.as_ref().filter(|fault| fault.id == id);
        let unread = fault
            .filter(|_| !editing)
            .and_then(|fault| fault.unread.as_ref())
            .filter(|_| campaign.is_some() && (self.error.is_none() || self.group_error))
            .map(|unread| (unread.reason.clone(), unread.whole.clone()));
        let notices = fault.map(|fault| fault.notices.clone()).unwrap_or_default();
        let rename = campaign.and_then(|campaign| {
            let stem = renamed_file(item, index)?;
            let file = renamed_path(&item.entry.path, &item.entry.name)
                .filter(|_| !self.editing(id, campaign));
            Some((stem, file))
        });
        let duplicates = match (campaign, index.duplicate_copies(item)) {
            (Some(_), Some(copies)) => {
                let mut copies = copies.to_vec();
                let first = crate::content_workspace::duplicate_repair_path(
                    copies.iter().map(|copy| copy.root().join(copy.path())),
                );
                copies.sort_by_key(|copy| Some(copy.root().join(copy.path())) != first);
                let paths: Vec<_> = copies.iter().map(|copy| copy.path().to_owned()).collect();
                copies
                    .into_iter()
                    .enumerate()
                    .map(|(at, copy)| {
                        let filename = Path::new(copy.path())
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned();
                        (
                            copy,
                            separate_choice(IdentityNoun::Note, &filename).label(),
                            links_consequence(&paths, at).map(|help| help.as_str().to_owned()),
                        )
                    })
                    .collect()
            }
            _ => Vec::new(),
        };
        let warnings = index
            .errors
            .iter()
            .filter(|error| error.starts_with(&format!("{}:", item.entry.path)))
            .cloned()
            .chain(self.loop_words(item, index))
            .chain(super::date_warning(&item.entry))
            .collect();
        let duplicate = index.duplicate_world.contains_key(&item.entry.path);
        let has_prose = self.has_prose(item, index);
        let rename_key = campaign.and_then(|campaign| NoteOwner::of(item, campaign));
        let renaming = rename_key
            .as_ref()
            .is_some_and(|key| self.held.renames.checking(key));
        BodyFacts {
            file_line,
            unread,
            notices,
            rename,
            renaming,
            rename_blocked: if renaming {
                Some(super::rename_file::CHECKING)
            } else {
                self.held.renames.busy().then_some(super::rename_file::BUSY)
            },
            rename_refused: rename_key
                .as_ref()
                .and_then(|key| self.held.renames.refused(key)),
            duplicates,
            warnings,
            values: item.entry.kind == "world" && !duplicate,
            duplicate_values: item.entry.kind == "world" && duplicate,
            has_prose,
            make_type: !editing
                && (item.is_world_note() || item.entry.kind == "world")
                && campaign.is_some()
                && edit::editable_text(item, index),
            plain_note: item.is_note(),
        }
    }

    /// The entry the reader reads for `item` when it is not the index's: the file's own parse
    /// when a value of it could not be read (its other values still show), shared, with its
    /// version. None: the reader reads the index's.
    pub fn fault_entry(
        &self,
        item: &Item,
    ) -> Option<std::sync::Arc<crate::design::memo::Revised<Entry>>> {
        self.group_fault
            .as_ref()
            .filter(|fault| fault.id == item.entry.id)
            .and_then(|fault| fault.entry.clone())
    }

    /// Whether the entry has prose, parsed once per entry and load of the index.
    pub fn has_prose(&mut self, item: &Item, index: &ContentIndex) -> bool {
        match self.prose {
            Some((id, load, prose)) if id == item.entry.id && load == index.generation() => prose,
            _ => {
                let prose = !crate::library::presentation::reading_sections(
                    &item.entry.body,
                    &item.entry.name,
                )
                .is_empty();
                self.prose = Some((item.entry.id, index.generation(), prose));
                prose
            }
        }
    }

    /// `Rename the note to <stem>`: the note takes its file's name, in one write with an Undo.
    pub fn rename_note(
        &mut self,
        campaign: &Campaign,
        item: &Item,
        index: &ContentIndex,
        stem: &str,
    ) -> Option<Nav> {
        let go = self.note_renamed(campaign, item, index, stem)?;
        self.settle(go)
    }

    /// `rename_note`.
    pub(super) fn note_renamed(
        &mut self,
        campaign: &Campaign,
        item: &Item,
        index: &ContentIndex,
        stem: &str,
    ) -> Option<Go> {
        // Links by the old name are not changed: the result says so when other notes name it.
        let named = !index.mentions_of(item.entry.id).is_empty();
        let result = (|| {
            let written =
                self.held
                    .texts
                    .write(campaign, &item.entry.path, item.entry.id, |before| {
                        let after = crate::content_workspace::patch_fields(
                            before,
                            &[("splat_name", Some(stem.to_owned().into()))],
                        )?;
                        Ok(crate::content_workspace::rename_first_heading(
                            after,
                            &item.entry.name,
                            stem,
                        ))
                    })?;
            written.change(
                campaign.id,
                &item.entry.path,
                if named {
                    format!("Name changed to {stem}. Links that use the old name were not changed.")
                } else {
                    format!("Name changed to {stem}.")
                },
                ChangeKind::Name,
            )
        })();
        match result {
            Ok(change) => {
                self.keep(NoteOwner::of(item, campaign), |owner| {
                    ReaderResult::Name(owner, change)
                });
                Some(Go::Reload(item.entry.id))
            }
            Err(error) => {
                self.error = Some(error);
                None
            }
        }
    }

    /// `Rename the file to <name>.md`: the file takes the note's name, once the files are
    /// checked away from the frame and the note is still the one the DM saw (`rename_file`).
    /// `index` is the index on screen; `waker` asks for the frame that takes the check's answer
    /// (`follow_rename`).
    pub fn rename_file(
        &mut self,
        campaign: &Campaign,
        item: &Item,
        index: Arc<ContentIndex>,
        to: &str,
        waker: crate::state_context::Waker,
    ) {
        self.held.renames.step(RenameMove::Press {
            reader: self.held.fields.number,
            campaign,
            item,
            index,
            to: to.to_owned(),
            texts: &self.held.texts,
            waker,
        });
    }

    /// A frame: this reader's file rename whose check is done is written, and its result kept
    /// with its Undo. How it ended, at the frame it ends: the content index must take in the
    /// files it wrote, or the outside change that refused it. `others_unsaved`: another page
    /// holds unsaved words in a campaign note.
    pub fn follow_rename(
        &mut self,
        campaign: Option<&Campaign>,
        others_unsaved: bool,
    ) -> Option<RenameEnd> {
        #[cfg(any(test, feature = "test-support"))]
        if self.hold_rename {
            return None;
        }
        match self.held.renames.step(RenameMove::Frame {
            reader: self.held.fields.number,
            campaign,
            texts: &self.held.texts,
            others_unsaved,
        })? {
            Ended::Written(rename, owner) => {
                self.keep(Some(owner), |owner| {
                    ReaderResult::FileRename(owner, *rename)
                });
                Some(RenameEnd::Written)
            }
            Ended::Refused => Some(RenameEnd::Refused),
        }
    }

    /// Whether the file rename of `item` in `campaign` is checking the files.
    pub fn renaming_file(&self, campaign: &Campaign, item: &Item) -> bool {
        NoteOwner::of(item, campaign).is_some_and(|owner| self.held.renames.checking(&owner))
    }

    /// Why the last file rename of `item` in `campaign` did not happen.
    pub fn rename_refused(&self, campaign: &Campaign, item: &Item) -> Option<String> {
        NoteOwner::of(item, campaign).and_then(|owner| self.held.renames.refused(&owner))
    }

    /// Block until the file rename's check has its answer, for the next frame (a test's wait).
    #[cfg(any(test, feature = "test-support"))]
    pub fn wait_for_rename(&mut self) -> bool {
        self.held.renames.wait_for_check()
    }

    /// Hold the next file rename check after its plan (`Renames::hold_next_check`): a test's
    /// hold, to change a file during the check.
    #[cfg(any(test, feature = "test-support"))]
    pub fn hold_next_rename_check(
        &self,
    ) -> (std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
        self.held.renames.hold_next_check()
    }

    /// Whether a file rename is checking the files and not held by a test (`hold_rename`), for
    /// a test's wait.
    #[cfg(any(test, feature = "test-support"))]
    pub fn rename_busy(&self) -> bool {
        !self.hold_rename && self.held.renames.busy_for(self.held.fields.number)
    }

    /// Give only the copy named by this choice a new identity.
    pub fn separate(&mut self, campaign: &Campaign, copy: &DuplicateCopy) -> Option<Nav> {
        match new_identity(&self.held.texts, campaign, copy) {
            Ok((undo, id)) => {
                self.held.results.record(ReaderResult::Identity(undo));
                self.settle(Go::Reload(id))
            }
            Err(error) => {
                self.error = Some(error);
                None
            }
        }
    }

    /// A press on a note link in the body of the file `from`: the note it names, a choice of
    /// several, or a note that does not exist.
    pub fn follow(
        &mut self,
        from: &crate::lookup::NoteFile,
        index: &ContentIndex,
        target: &str,
    ) -> Option<Nav> {
        let followed = match index.resolve_link(target, Some(from)) {
            // The file on screen, at the heading.
            Go::Own(heading) => Go::Item(index.at_file(from.id(), from.path())?, heading),
            go => go,
        };
        if let Go::Many(positions, heading) = followed {
            self.choose_link(index, positions, target, heading);
            return None;
        }
        self.settle(followed)
    }

    /// A press on a note link, by where it goes (`Destination`), as the reader that showed the
    /// link found it from its own note: the note, a choice of several, or a note that does not
    /// exist.
    pub fn follow_to(
        &mut self,
        index: &ContentIndex,
        to: &crate::lookup::card::Destination,
    ) -> Option<Nav> {
        use crate::lookup::card::Destination;
        let go = match to {
            Destination::Pending(link) => return self.follow_to(index, &link.resolve(index)),
            Destination::Object { id, path, heading } => {
                Go::Item(index.place(*id, path)?, heading.clone())
            }
            Destination::Several {
                files,
                words,
                heading,
            } => {
                self.offer_files(index, files, words, heading.clone());
                return None;
            }
            Destination::Nothing { words } => {
                // The note's name, as a missing note's link names it: no heading, no alias.
                let name = words.split('|').next().unwrap_or(words);
                Go::Missing(name.split('#').next().unwrap_or(name).trim().to_owned())
            }
            Destination::Timeline(id) => Go::Timeline(id.clone()),
        };
        self.settle(go)
    }

    /// A press on a link to the note at `at`.
    pub fn go_to(&mut self, at: usize) -> Option<Nav> {
        self.settle(Go::Item(at, None))
    }

    /// The notes a link to several files waits on, with the words above them.
    pub fn link_choices(&self) -> &[usize] {
        self.many.as_ref().map_or(&[], |choice| &choice.positions)
    }

    /// The DM chose one of a link's several notes.
    pub fn choose_many(&mut self, index: &ContentIndex, position: usize) -> Option<Nav> {
        self.refresh_choice(index);
        let choice = self.many.as_ref()?;
        if !choice.positions.contains(&position) {
            return None;
        }
        let target = self.many.take()?.heading.map(super::Passage::Heading);
        self.show_passage(Some(index.items[position].entry.id), target);
        Some(Nav::Item(position))
    }

    /// World and Lookup show the same fields in the same order.
    pub fn value_rows(&self, item: &Item, index: &ContentIndex) -> Vec<ValueRow> {
        Self::field_rows(Some(self), item, index)
    }

    /// A duplicate may share an ID with a different file. Read the values of this
    /// file alone, without the open editor or any targets cached by note ID.
    pub fn duplicate_rows(item: &Item, index: &ContentIndex) -> Vec<ValueRow> {
        Self::field_rows(None, item, index)
    }

    fn field_rows(reader: Option<&Self>, item: &Item, index: &ContentIndex) -> Vec<ValueRow> {
        let mut rows = Vec::new();
        let entry = &item.entry;
        let definition = world_type(entry).definition();
        let editable = reader.is_some() && edit::editable(item, index);
        let offered = |key| {
            editable
                && definition.map_or_else(
                    || super::WorldDefinition::common(key),
                    |kind| kind.suggests(key),
                )
        };
        for key in std::iter::once("creature").chain(CREATION_FIELDS.iter().copied()) {
            let blocked = if key == "part_of" {
                reader.and_then(|reader| reader.unread_groups(entry.id))
            } else {
                unread_field(entry, key).map(str::to_owned)
            };
            let label = field_label(key, item);
            let value = if blocked.is_some() {
                ValueShown::NotRead
            } else if reader_field(entry, key).is_none_or(is_empty_list) {
                let pending = editable && reader.is_some_and(|r| r.has_creation(entry.id, key));
                if (!offered(key) && !pending)
                    || (key == "creature"
                        && reader.is_some_and(|reader| {
                            reader.adding.contains_key(&(reader.run_owner, entry.id))
                        }))
                {
                    continue;
                }
                ValueShown::NotSet
            } else {
                ValueShown::linked(item, index, key, label, reader.is_some())
            };
            rows.push(ValueRow {
                key,
                label,
                value,
                blocked,
            });
        }
        for &field in InlineField::ALL {
            let open = reader.is_some_and(|reader| {
                reader
                    .held
                    .fields
                    .read()
                    .inline
                    .get(entry.id, field)
                    .is_some()
            });
            let key = field.key();
            let unread = field.unread(entry);
            let words = field.read(entry);
            if field == InlineField::Status {
                if !open && ReaderStatus::of(item, index, true) != ReaderStatus::Row {
                    continue;
                }
            } else if !open && unread.is_none() && words.trim().is_empty() && !offered(key) {
                continue;
            }
            rows.push(ValueRow {
                key,
                label: field.label(item),
                value: if unread.is_some() {
                    ValueShown::NotRead
                } else if field == InlineField::Status && stories::is_story(item) {
                    ValueShown::Words(stories::group(item).1)
                } else if words.trim().is_empty() {
                    ValueShown::NotSet
                } else {
                    ValueShown::Words(words)
                },
                blocked: if field != InlineField::Status && unread.is_some() {
                    Some(
                        match field {
                            InlineField::When | InlineField::Until => {
                                "Correct the date in Obsidian first."
                            }
                            _ => "Correct the field in Obsidian first.",
                        }
                        .into(),
                    )
                } else {
                    None
                },
            });
        }
        rows
    }

    /// `Change` on a value row: its picker opens, or a text field with its words.
    pub fn press_change(&mut self, key: &'static str, item: &Item) {
        let id = item.entry.id;
        if self
            .held
            .fields
            .read()
            .forms
            .get(&id)
            .is_some_and(|draft| draft.dirty())
        {
            return;
        }
        if let Some(field) = InlineField::of_key(key) {
            if field != InlineField::Status && field.unread(&item.entry).is_some() {
                return;
            }
            self.picker = None;
            self.held.fields.write().inline.open(item, field);
        } else if unread_field(&item.entry, key).is_none() || self.has_creation(id, key) {
            self.picker = Some(Picker {
                key,
                stage: PickerStage::Opening,
            });
        }
    }

    /// Whether the place link's chooser shows under `item`'s Place. It belongs to the note it
    /// opened on (opening another note closes it), and it shows only while that link still
    /// matches several notes: a duplicate that goes ends the choice, in World and in Lookup.
    pub fn place_chooser_open(&self, item: &Item, index: &ContentIndex) -> bool {
        let id = item.entry.id;
        self.place_choices_open == Some(id)
            && index.place_of(id).is_none()
            && !index.place_choices(id).is_empty()
    }

    /// The place link's warning on the note `id`: the chooser opens or closes.
    pub fn toggle_place_choices(&mut self, id: Uuid) {
        self.place_choices_open = (self.place_choices_open != Some(id)).then_some(id);
    }

    /// `Always use this one` in the place chooser.
    pub fn choose_place(
        &mut self,
        campaign: &Campaign,
        item: &Item,
        index: &ContentIndex,
        at: usize,
    ) -> Option<Nav> {
        let path = index.items[at].entry.path.trim_end_matches(".md");
        let go = self.change(campaign, item, index, "in", format!("[[{path}]]").into())?;
        self.settle(go)
    }

    /// The open picker.
    pub fn picker_view(&self) -> Option<PickerView> {
        let picker = self.picker.as_ref()?;
        Some(PickerView {
            key: picker.key,
            label: match picker.key {
                "in" | "connected_locations" | "territory" | "relevant_locations" => {
                    "Find a location"
                }
                "home" => "Find a home base",
                "part_of" => "Find a group",
                "creature" => "Find a stat block",
                _ => "Find a note",
            },
            focus: matches!(picker.stage, PickerStage::Opening),
        })
    }

    /// The picker's field took the keyboard.
    pub fn picker_focused(&mut self) {
        if let Some(picker) = &mut self.picker
            && matches!(picker.stage, PickerStage::Opening)
        {
            picker.stage = PickerStage::Searching;
        }
    }

    pub fn has_creation(&self, id: Uuid, key: &'static str) -> bool {
        self.creations.contains_key(&(id, key))
    }

    pub fn preview_field_creation(
        &mut self,
        campaign: Uuid,
        item: &Item,
        key: &'static str,
        name: &str,
        place: Option<Uuid>,
    ) {
        let id = item.entry.id;
        if self.picker.as_ref().is_some_and(|picker| picker.key == key)
            && self.showing == Some(id)
            && !self.has_creation(id, key)
            && let Some(creation) = FieldCreation::suggested(item, key, name, place)
        {
            self.end(recovery(Recovery::Link(key), campaign, id));
            self.creations.insert((id, key), creation);
        }
    }

    pub fn field_creation_mut(
        &mut self,
        id: Uuid,
        key: &'static str,
    ) -> Option<&mut FieldCreation> {
        self.picker
            .as_ref()
            .filter(|picker| self.showing == Some(id) && picker.key == key)?;
        self.creations.get_mut(&(id, key))
    }

    pub fn discard_creation(
        &mut self,
        campaign: Uuid,
        id: Uuid,
        key: &'static str,
        expected: &FieldCreation,
    ) {
        if self.field_creation_mut(id, key).as_deref() == Some(expected)
            && let Some(draft) = self.creations.remove(&(id, key))
        {
            self.picker = None;
            self.held
                .results
                .record(ReaderResult::LinkDiscarded((campaign, id), key, draft));
        }
    }

    fn picked_links<'a>(&self, item: &'a Item) -> &'a [Value] {
        self.picker
            .as_ref()
            .filter(|picker| is_link_list(picker.key))
            .map_or(&[], |picker| link_values(&item.entry, picker.key))
    }

    /// Leave out the note itself and the links already in this field.
    pub fn picker_leave_out(&self, item: &Item, index: &ContentIndex) -> Vec<Uuid> {
        std::iter::once(item.entry.id)
            .chain(
                self.picked_links(item)
                    .iter()
                    .filter_map(|value| index.world_value_target(value))
                    .map(|at| index.items[at].entry.id),
            )
            .collect()
    }

    /// One Remove action per link, in the order the picker shows them.
    pub fn picker_removes(&self, item: &Item, index: &ContentIndex) -> Vec<String> {
        self.picked_links(item)
            .iter()
            .map(|link| {
                let name = index
                    .world_value_target(link)
                    .filter(|&at| index.shares_name(at))
                    .map_or_else(
                        || link_name(link, "note").to_owned(),
                        |at| index.shown_name(at),
                    );
                format!("Remove {name}")
            })
            .collect()
    }

    /// What a picker press chooses, or none; the picker closes on a choice or Cancel. A create
    /// row makes nothing here: the act that sets the field makes the note (`Chosen::New`).
    pub(crate) fn pick_value(
        &mut self,
        act: PickAct,
        item: &Item,
        index: &ContentIndex,
    ) -> Option<Chosen> {
        let picker = self.picker.as_ref()?;
        let key = picker.key;
        // A stale search callback cannot act on an open proposal, or vice versa.
        let creation = self.creations.get(&(item.entry.id, key));
        if creation.is_some() != (act == PickAct::CreateChosen)
            || (creation.is_some() && self.showing != Some(item.entry.id))
        {
            return None;
        }
        let links = self.picked_links(item);
        let chosen = match act {
            PickAct::Match(at) => Some(Chosen::Value(if is_link_list(key) {
                let mut links = links.to_vec();
                links.push(picked_link(index, at, true));
                FieldValue::Notes(links)
            } else {
                FieldValue::Note(picked_link(index, at, false))
            })),
            PickAct::Remove(at) if at < links.len() => {
                let mut links = links.to_vec();
                links.remove(at);
                Some(Chosen::Value(FieldValue::Notes(links)))
            }
            PickAct::Remove(_) => None,
            PickAct::Clear => Some(Chosen::Value(FieldValue::cleared(key))),
            PickAct::Cancel => None,
            PickAct::Create(ref name, place) => {
                FieldCreation::suggested(item, key, name, place).map(Chosen::New)
            }
            PickAct::CreateChosen => creation.cloned().map(Chosen::New),
        };
        if chosen.is_some() || act == PickAct::Cancel {
            self.picker = None;
        }
        chosen
    }

    /// A picker press in the read view: the value it chooses is written at once, with its Log
    /// line and one Undo. Plan the link here. The checked write makes its note.
    pub fn pick_and_change(
        &mut self,
        act: PickAct,
        item: &Item,
        index: &ContentIndex,
        campaign: &Campaign,
    ) -> Option<Nav> {
        let picker = self.picker.clone()?;
        let key = picker.key;
        let go = match self.pick_value(act, item, index)? {
            Chosen::Value(value) => self.change(campaign, item, index, key, value.into_value()),
            Chosen::New(creation) => {
                let note = NewNote {
                    name: creation.name,
                    kind: creation.kind,
                };
                let (value, mut plan) = match note.plan(campaign, index) {
                    Ok(made) => made,
                    Err(error) => {
                        self.picker = Some(picker);
                        self.error = Some(error);
                        return None;
                    }
                };
                if let Some(parent) = creation.place {
                    if key == "in" {
                        let mut ancestor = Some(parent);
                        while let Some(id) = ancestor {
                            if id == item.entry.id || index.in_place_loop(id) {
                                self.picker = Some(picker);
                                self.error = Some(
                                    "This would create a place loop. Choose another place.".into(),
                                );
                                return None;
                            }
                            ancestor = index.place_of(id).map(|at| index.items[at].entry.id);
                        }
                    }
                    let Some(link) = SuggestedPlace::picked(index, parent)
                        .and_then(|place| place.checked_link(campaign, index))
                    else {
                        self.picker = Some(picker);
                        self.error = Some("The place changed. Choose a place again.".into());
                        return None;
                    };
                    plan.place = Some(link);
                }
                let value = if is_link_list(key) {
                    let mut groups = link_values(&item.entry, key).to_vec();
                    groups.push(value);
                    Value::Sequence(groups)
                } else {
                    value
                };
                let go = self.change_making(campaign, item, index, key, value, Some(plan));
                if self.error.is_some() {
                    self.picker = Some(picker);
                } else if go.is_some() {
                    self.creations.remove(&(item.entry.id, key));
                    self.end(recovery(Recovery::Link(key), campaign.id, item.entry.id));
                }
                go
            }
        }?;
        self.settle(go)
    }

    /// The open picker shows a creation refusal beside its unchanged search.
    pub fn take_picker_refusal(&mut self) -> Option<String> {
        self.picker.as_ref()?;
        self.error.take()
    }

    /// Add the guild to the person's own Part of list. Work from the actual
    /// member file after saving its draft, so a concurrent addition survives.
    pub fn add_member(
        &mut self,
        guild: Uuid,
        person: Uuid,
        index: &ContentIndex,
        campaign: &Campaign,
    ) -> Result<Nav, String> {
        let stale = "The note changed. Choose it again.";
        if self.showing != Some(guild) || index.campaign.as_ref() != Some(campaign) {
            return Err(stale.into());
        }
        if self.reviewing(person, campaign) {
            return Err(FINISH_FIELD_EDIT.as_str().to_owned());
        }
        let at = index.position(guild).ok_or(stale)?;
        let group = &index.items[at];
        let member = &index.items[index.position(person).ok_or(stale)?];
        if !accepts_members(group, index) {
            return Err(stale.into());
        }
        if !edit::editable(member, index) || world_type(&member.entry) != WorldType::NPC {
            return Err(format!(
                "Choose a campaign NPC. {} is unavailable.",
                member.entry.path
            ));
        }
        let group_path = &group.entry.path;
        let current = Entry::parse(
            group_path,
            &file_fault::read_note(&campaign.path, group_path)?,
        )?;
        if current.id != guild
            || current.name != group.entry.name
            || world_type(&current) != world_type(&group.entry)
        {
            return Err(format!("{group_path} changed. Choose the group again."));
        }
        let path = &member.entry.path;
        let stamp = self.log_as();
        let written = self.held.texts.write(campaign, path, person, |now| {
            let entry = Entry::parse(path, now)?;
            if world_type(&entry) != WorldType::NPC || entry.name != member.entry.name {
                return Err(format!("{path} changed. Choose the member again."));
            }
            if let Some(unread) = fields::unread_groups(&entry) {
                return Err(format!("{path} · {}", unread.reason));
            }
            let mut groups = link_values(&entry, "part_of").to_vec();
            if groups
                .iter()
                .any(|value| index.world_value_target(value) == Some(at))
            {
                return Err(format!("{} is already a member.", entry.name));
            }
            groups.push(picked_link(index, at, true));
            let value = Value::Sequence(groups);
            let set = set_value(
                index,
                now,
                "part_of",
                &value,
                value.clone(),
                stamp.as_deref(),
            )?;
            set.after
                .ok_or_else(|| "This group is already in Part of.".into())
        })?;
        let word = format!("Added “{}” to “{}”.", member.entry.name, group.entry.name);
        let change = written.change(campaign.id, path, word, ChangeKind::Member(guild))?;
        self.record_change(member, campaign, change);
        self.linked_member = NoteOwner::of(member, campaign);
        Ok(Nav::Return {
            changed: person,
            show: guild,
        })
    }

    /// A new note takes the keyboard once its own text editor appears.
    pub fn focus_new_text(&mut self, id: Uuid) {
        self.focus_text = Some(id);
    }

    pub fn take_text_focus(&mut self, id: Uuid) -> bool {
        self.focus_text.take_if(|waiting| *waiting == id).is_some()
    }

    /// Escape in the reader: an open picker closes first.
    pub fn escape(&mut self) -> bool {
        self.picker.take().is_some()
    }

    /// The run's place of this NPC, with its initiative, when it is in the fight.
    pub fn in_run_of(&self, id: Uuid) -> Option<(usize, Option<i64>)> {
        self.in_run.get(&id).copied()
    }

    /// The `In the run` link: the run opens at this arrival.
    pub fn press_in_run(&mut self, at: usize) {
        self.select_run = Some(at);
    }

    /// The open `Add to Log` field of this note, unless an edit form holds it back.
    pub fn log_view(
        &self,
        item: &Item,
        index: &ContentIndex,
        campaign: &Campaign,
    ) -> Option<LogFieldView> {
        let key = (campaign.id, item.entry.id);
        if !takes_log(item, index) || self.reviewing(item.entry.id, campaign) {
            return None;
        }
        let inputs = self.held.fields.read();
        let open = inputs.logs.get(&key)?;
        let current = self.current_stamp();
        Some(LogFieldView {
            offer: open.offer.as_ref().map(|next| {
                let what = match &next.source {
                    LogSource::Reminder(reminder) => reminder.describe(),
                    _ => next.field.words.clone(),
                };
                next.stamp
                    .clone()
                    .unwrap_or_else(|| self.initial_stamp(&next.source))
                    .words()
                    .map_or_else(
                        || what.clone(),
                        |stamp| {
                            format!(
                                "{} · {what}",
                                plain_named_links(&stamp, index.session_names())
                            )
                        },
                    )
            }),
            more: inputs
                .logs
                .parked
                .get(&key)
                .is_some_and(|lines| !lines.is_empty()),
            moved: open.moved.is_some(),
            reminder: match &open.source {
                LogSource::Reminder(cue) => Some(cue.describe()),
                _ => None,
            },
            use_current: open
                .stamp
                .as_ref()
                .filter(|stamp| !matches!(open.source, LogSource::Scene(_)) && **stamp != current)
                .map(|_| match current.words() {
                    Some(stamp) => {
                        format!("Use {}", plain_named_links(&stamp, index.session_names()))
                    }
                    None => "Remove session and day".to_owned(),
                }),
            stamp: self
                .line_stamp_of(key)
                .map(|stamp| format!("{}:", plain_named_links(&stamp, index.session_names()))),
            words: open.field.words.clone(),
            name: format!("Log line for {}", item.entry.name),
            select: open.select,
            focus: open.field.focus,
        })
    }

    /// The Log field took the keyboard and selected its words, as it was asked.
    pub fn log_selected(&mut self, campaign: Uuid, id: Uuid) {
        if let Some(open) = self.held.fields.write().logs.get_mut(&(campaign, id)) {
            open.select = false;
            open.field.focus = false;
        }
    }

    pub fn set_log_words(&mut self, campaign: Uuid, id: Uuid, words: &str) {
        let key = (campaign, id);
        let mut inputs = self.held.fields.write();
        let Some(open) = inputs
            .logs
            .get_mut(&key)
            .filter(|open| open.offer.is_none())
        else {
            return;
        };
        let stamp = (!words.is_empty()).then(|| {
            open.stamp
                .clone()
                .unwrap_or_else(|| self.initial_stamp(&open.source))
        });
        words.clone_into(&mut open.field.words);
        open.stamp = stamp;
    }

    pub fn use_current_stamp(&mut self, campaign: Uuid, id: Uuid) {
        let now = self.current_stamp();
        if let Some(open) = self.held.fields.write().logs.get_mut(&(campaign, id))
            && !matches!(open.source, LogSource::Scene(_))
            && open.stamp.is_some()
        {
            open.stamp = Some(now);
        }
    }

    pub fn reconnect_reminder(&mut self, item: &Item, campaign: &Campaign) -> Option<Nav> {
        {
            let mut inputs = self.held.fields.write();
            let open = inputs.logs.get_mut(&(campaign.id, item.entry.id))?;
            open.source = LogSource::Reminder(open.moved.take()?);
        }
        self.log_enter(item, campaign)
    }

    /// Enter (or `Add`) in the Log field keeps an empty line open for typing.
    pub fn log_enter(&mut self, item: &Item, campaign: &Campaign) -> Option<Nav> {
        let key = (campaign.id, item.entry.id);
        if self.held.fields.pending.reviewing(key) {
            return None;
        }
        let words = self
            .held
            .fields
            .read()
            .logs
            .get(&key)
            .filter(|open| open.offer.is_none())?
            .field
            .words
            .trim()
            .to_owned();
        if words.is_empty() {
            self.held.fields.write().logs.get_mut(&key)?.field.focus = true;
            return None;
        }
        let origin = self.held.fields.read().logs.get(&key)?.from;
        let go = self.add_log_line(campaign, item, &words)?;
        if let Some(show) = origin {
            return Some(Nav::Return {
                changed: item.entry.id,
                show,
            });
        }
        self.settle(go)
    }

    /// Escape and Cancel close only empty lines. Discard keeps the whole composer for Undo.
    pub fn discard_log(&mut self, campaign: Uuid, id: Uuid, expected: &str) {
        let key = (campaign, id);
        let logs = &mut self.held.fields.write().logs;
        if logs
            .get(&key)
            .is_some_and(|open| open.field.words == expected)
            && let Some(line) = logs.remove(&key)
            && !expected.is_empty()
        {
            self.held
                .results
                .record(ReaderResult::LogDiscarded(key, Box::new(line)));
        }
    }

    /// `Another type`'s words under `Give this note a type`.
    pub fn other_type(&self) -> &str {
        self.showing
            .and_then(|id| self.other_types.get(&id))
            .map_or("", String::as_str)
    }

    pub fn set_other_type(&mut self, words: &str) {
        if let Some(id) = self.showing {
            if words.is_empty() {
                self.other_types.remove(&id);
            } else {
                words.clone_into(self.other_types.entry(id).or_default());
            }
        }
    }

    /// Record the result on the note the reader will show after the change.
    pub fn make_type(
        &mut self,
        campaign: &Campaign,
        item: &Item,
        kind: &crate::world::WorldType,
    ) -> Option<Nav> {
        match make_entry(&self.held.texts, campaign, item, kind) {
            Ok((id, change)) => {
                self.error = None;
                self.keep(NoteOwner::of(item, campaign), |mut owner| {
                    owner.id = id;
                    ReaderResult::Change(owner, change)
                });
                self.other_types.remove(&item.entry.id);
                self.settle(Go::Reload(id))
            }
            Err(error) => {
                self.error = Some(error);
                None
            }
        }
    }

    /// The join form, while it is open for an NPC and a run is open.
    pub fn join_view(
        &self,
        item: &Item,
        index: &ContentIndex,
        campaign: Option<&Campaign>,
    ) -> Option<JoinView> {
        let sides = self.sides.as_ref()?;
        let adding = self.adding.get(&(self.run_owner, item.entry.id))?;
        let stat_block = adding.stat_block.and_then(|id| index.position(id));
        let can_save = campaign.is_some() && item.is_private();
        Some(JoinView {
            title: format!("Add {} to the fight", item.entry.name),
            stat_block: stat_block.map(|at| {
                let chosen = &index.items[at];
                (at, format!("{} · {}", chosen.entry.name, chosen.owner))
            }),
            save: (can_save && creature(&item.entry).is_none()).then_some(adding.save),
            sides: sides.clone(),
            side: adding.side.clone(),
            initiative: adding.initiative.clone(),
            initiative_error: initiative(&adding.initiative).err(),
        })
    }

    /// A press in the join form.
    pub fn join_act(
        &mut self,
        act: JoinAct,
        item: &Item,
        index: &ContentIndex,
        campaign: Option<&Campaign>,
    ) -> Option<Nav> {
        let campaign = campaign.filter(|_| item.is_private());
        let owner = (self.run_owner, item.entry.id);
        let adding = self.adding.get_mut(&owner)?;
        match act {
            JoinAct::Choose(at) => adding.stat_block = Some(index.items[at].entry.id),
            JoinAct::Save(save) => adding.save = save,
            JoinAct::Side(side) => adding.side = side,
            JoinAct::Initiative(words) => adding.initiative = words,
            JoinAct::Cancel => {
                self.adding.remove(&owner);
            }
            JoinAct::Add => {
                if campaign.is_none() {
                    adding.save = false;
                }
                let stat_block = &index.items[index.position(adding.stat_block?)?].entry;
                let total = initiative(&adding.initiative).ok()?;
                let saved = adding.save && index.world_target(&item.entry, "creature").is_none();
                let side = adding.side.clone();
                if saved && let Some(campaign) = campaign {
                    match set_world_field(
                        &self.held.texts,
                        campaign,
                        &item.entry,
                        "creature",
                        stored_link(stat_block),
                    ) {
                        Ok(mut change) => {
                            adding.save = false;
                            change.word = change_words("Stat block", None, Some(&stat_block.name));
                            self.keep(NoteOwner::of(item, campaign), |owner| {
                                ReaderResult::Change(owner, change)
                            });
                            self.kept = None;
                        }
                        Err(error) => {
                            self.error = Some(format!(
                                "{error} To add without saving, clear “Save this as their stat block” and try again."
                            ));
                            return None;
                        }
                    }
                }
                self.error = None;
                let group = npc_group(&item.entry, stat_block, &side);
                return self.settle(Go::Join(Join {
                    owner,
                    group,
                    total,
                    saved,
                }));
            }
        }
        None
    }

    /// A card has room for the Place action on its own note. Unrelated recovery
    /// and file actions stay in the full reader.
    pub fn place_feedback(
        &self,
        item: &Item,
        campaign: &Campaign,
        editing: bool,
    ) -> Vec<plain::PlainLine<FooterAct>> {
        let frame = PaneFrame::new();
        let mut messages = Messages::new();
        if let Some(error) = &self.error {
            messages.outcome(FaultMessage::new(&ReaderFault::Action(error.clone())));
        }
        if let Some(owner) = NoteOwner::of(item, campaign)
            && let Some(shown) = self.held.results.get(&Slot::Note(owner))
            && let ReaderResult::Change(_, change) = shown.value()
            && change.kind == ChangeKind::Place
        {
            messages.kept(shown.outcome(&frame, |_| {
                let undo = change
                    .undo_step(&item.entry.name)
                    .pressed_as(FooterAct::Undo);
                Said::new(said(change.message()))
                    .undo(undo.locked_when(editing, FINISH_FIELD_EDIT))
                    .into()
            }));
        }
        messages.into_plain()
    }

    /// This reader's footer for the open note (`footer`), as plain lines, with the lines a
    /// caller adds after the reader's (`more`).
    pub fn footer_plain(
        &mut self,
        item: &Item,
        index: &ContentIndex,
        campaign: Option<&Campaign>,
        more: impl for<'f> FnOnce(&'f design::outcome::PaneFrame, &mut Messages<'f, FooterAct>),
    ) -> Vec<plain::PlainLine<FooterAct>> {
        let frame = design::outcome::PaneFrame::new();
        let mut messages = Messages::new();
        self.footer(&frame, &mut messages, item, index, campaign, (None, false));
        more(&frame, &mut messages);
        messages.into_plain()
    }

    /// A footer press of the reader's own (every `FooterAct` but `Page`, `Trackers` and
    /// `Untick`): what the page does next, and what the view does beside it.
    pub fn footer_press(
        &mut self,
        press: design::outcome::Press<FooterAct>,
        open: Option<Uuid>,
        campaign: &Campaign,
        other: Option<&Reader>,
    ) -> (Option<Nav>, Option<Effect>) {
        let effect = match &press.id {
            FooterAct::CopyLinkingFiles(links) => Some(Effect::Copy(links.to_string())),
            FooterAct::CopyKeptLinks => press
                .ticket
                .as_ref()
                .and_then(|ticket| self.held.results.get_by(ticket))
                .and_then(|shown| match shown.value() {
                    ReaderResult::FileRename(owner, rename) if owner.campaign == campaign.id => {
                        Some(Effect::Copy(rename.links.report.words()))
                    }
                    _ => None,
                }),
            FooterAct::GoneCopy(id) => self
                .held
                .gone_log_lines
                .iter()
                .find(|gone| gone.id == *id && gone.campaign == campaign.id)
                .map(|gone| Effect::Copy(gone.words.clone())),
            FooterAct::LostCopy(id) => self
                .held
                .fields
                .read()
                .forms
                .get(id)
                .map(|draft| Effect::Copy(draft.typed().to_owned())),
            FooterAct::TextCopy(id) => self.held.texts.words_of(campaign.id, *id).map(Effect::Copy),
            FooterAct::OpenEditor(path) => Some(Effect::Edit(path.clone())),
            _ => None,
        };
        // Copy leaves the words in view. Only Dismiss removes a lost draft.
        let nav = if effect.is_some() {
            None
        } else {
            self.footer_act_plain(press, open, campaign, other)
        };
        (nav, effect)
    }

    /// `footer_act` without the state context: every press but a copy and an open, which the
    /// view does (`footer_press`).
    fn footer_act_plain(
        &mut self,
        press: design::outcome::Press<FooterAct>,
        open: Option<Uuid>,
        campaign: &Campaign,
        other: Option<&Reader>,
    ) -> Option<Nav> {
        let go = match press.id {
            FooterAct::Undo => {
                let ticket = press.ticket?;
                let shown = self.held.results.get_by(&ticket)?;
                match shown.value() {
                    ReaderResult::InlineDiscarded((_, id), draft)
                        if self
                            .held
                            .fields
                            .read()
                            .inline
                            .get(*id, draft.field)
                            .is_some()
                            || self.showing != Some(*id) =>
                    {
                        return None;
                    }
                    _ => {}
                }
                if let ReaderResult::Change(owner, change) = shown.value()
                    && !change.created.is_empty()
                    && change.campaign == campaign.id
                {
                    let checked = ContentIndex::load(&[], Some(campaign)).and_then(|index| {
                        change.check_links(campaign, &index)?.drafts(
                            campaign.id,
                            [self, other.unwrap_or(self)],
                            Some(&index),
                            |_| false,
                        )
                    });
                    let go = self.undo_links(ticket, campaign, owner.id, checked)?;
                    return self.settle(go);
                }
                if let ReaderResult::FileRename(owner, _) = shown.value() {
                    let Go::Reload(id) = self.undo_result(ticket, Some(owner.id), campaign)? else {
                        return None;
                    };
                    return Some(Nav::Renamed(id));
                }
                if let Some(show) = open
                    && let ReaderResult::Change(owner, change) = shown.value()
                    && change.kind.also_shown_on(show)
                {
                    let changed = owner.id;
                    self.undo_result(ticket, Some(changed), campaign)?;
                    return Some(Nav::Return { changed, show });
                }
                self.undo_result(ticket, open, campaign)
            }
            FooterAct::GoneDismiss(id) => {
                self.dismiss_gone_log(id);
                None
            }
            FooterAct::UndoDismiss => {
                self.undo_dismiss(campaign.id, press.ticket?);
                None
            }
            FooterAct::LostDiscard(id) => {
                self.discard_lost(id);
                None
            }
            FooterAct::TextDiscard(id) => {
                if let Some(discarded) = self.held.texts.discard(campaign.id, id) {
                    self.held
                        .results
                        .record(ReaderResult::TextDiscarded(discarded));
                }
                None
            }
            _ => None,
        };
        go.and_then(|go| self.settle(go))
    }

    /// Why the last act did not write, for a check.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

/// Existing campaign factions keep working alongside built-in organizations.
pub fn accepts_members(item: &Item, index: &ContentIndex) -> bool {
    edit::editable(item, index)
        && matches!(world_type(&item.entry).as_str(), "organization" | "faction")
}

/// The line a generated NPC's card copies (`Copy the marker`).
pub const NAMES_MARKER: &str = crate::lookup::NAMES_MARKER;

/// The words of a duplicate note's fault (`DuplicateIdentity`).
pub fn duplicate_words() -> String {
    use design::outcome::Fault as _;
    DuplicateIdentity(IdentityNoun::Note)
        .cause()
        .as_str()
        .to_owned()
}

/// What a missing value adds after its name.
pub const NOT_FOUND_WORDS: &str = NOT_FOUND;

/// Cancel's reason while a clean edit form holds a Log field back.
pub const LOG_WAITS_FOR_CANCEL_WORDS: &str = LOG_WAITS_FOR_CANCEL;

/// The notes a place link of the note `id` matches, when it matches several.
pub fn place_choices(index: &ContentIndex, id: Uuid) -> Vec<usize> {
    index.place_choices(id)
}

/// The session notes' names, as the Sessions page gives them.
pub fn session_names(index: &ContentIndex) -> &HashMap<String, String> {
    index.session_names()
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "temporary campaign files and simulated outside edits"
    )]
    use super::*;

    #[test]
    fn an_unread_status_waits_for_review_and_checks_the_reviewed_file() {
        use crate::design::DiskConflictChoice::Overwrite;
        let dir = tempfile::tempdir().unwrap();
        let campaign = Campaign::local(Uuid::new_v4(), "Sample", dir.path());
        let id = Uuid::new_v4();
        let path = dir.path().join("Reed.md");
        let before = format!(
            "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: world\nsplat_name: Reed\nsplat_type: npc\nsplat_occupation: Guard\n---\n# Reed\n"
        );
        fs::write(&path, &before).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &index.items[index.position(id).unwrap()];
        let mut reader = Reader::default();
        reader.open_item(item);
        reader.press_change("status", item);
        assert_eq!(reader.field_words(InlineField::Status).as_deref(), Some(""));
        reader.set_field_text(campaign.id, InlineField::Status, "safe");
        let captured = before.replace(
            "splat_type: npc",
            "splat_type: npc\nsplat_status: [captured]",
        );
        fs::write(&path, &captured).unwrap();
        reader.save_fields_due(reader.next_field_save().unwrap(), &index, &campaign);
        assert_eq!(fs::read_to_string(&path).unwrap(), captured);
        let review = reader
            .draft_view(item, &index, &campaign)
            .unwrap()
            .conflict
            .unwrap();
        assert!(review.effects.iter().any(|(label, words)| label == "Status"
            && words.contains("captured")
            && words.contains("safe")));

        // A different value needs another decision. Even an edit that
        // leaves the warning unchanged invalidates the previous review.
        for value in ["[escaped]", "[escaped] # Added in Obsidian"] {
            let next = captured.replace("[captured]", value);
            fs::write(&path, &next).unwrap();
            reader.resolve_conflict(item, &index, &campaign, Overwrite);
            assert_eq!(fs::read_to_string(&path).unwrap(), next);
            assert!(
                reader
                    .draft_view(item, &index, &campaign)
                    .unwrap()
                    .conflict
                    .is_some()
            );
        }
        reader.resolve_conflict(item, &index, &campaign, Overwrite);
        let saved = fs::read_to_string(&path).unwrap();
        let entry = Entry::parse("Reed.md", &saved).unwrap();
        assert_eq!(InlineField::Status.read(&entry), "safe");

        // A malformed property that cannot be repaired here must not look
        // like a successful clear just because the parser omitted its value.
        reader.press_change("occupation", item);
        reader.set_field_text(campaign.id, InlineField::Occupation, "");
        let wrong = saved.replace("splat_occupation: Guard", "splat_occupation: [captured]");
        fs::write(&path, &wrong).unwrap();
        reader.save_fields_due(reader.next_field_save().unwrap(), &index, &campaign);
        assert_eq!(fs::read_to_string(&path).unwrap(), wrong);
        assert!(reader.field_unsaved(InlineField::Occupation));
        assert!(reader.field_failure(InlineField::Occupation).is_some());
    }

    #[test]
    fn built_in_details_save_through_the_reader_and_undo_exactly() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Campaign::local(Uuid::new_v4(), "Sample", dir.path());
        let notes = BUILTINS
            .iter()
            .map(|definition| {
                let id = create_entry(&campaign, definition.label, &definition.kind()).unwrap();
                (definition, id)
            })
            .collect::<Vec<_>>();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        for (definition, id) in notes {
            let item = &index.items[index.position(id).unwrap()];
            let path = dir.path().join(&item.entry.path);
            let before = fs::read_to_string(&path).unwrap();
            let mut reader = Reader::default();
            reader.open_item(item);
            let rows = reader.value_rows(item, &index);
            for key in definition.extra_fields.iter().copied().chain([
                "aliases",
                "tags",
                "image",
                "visibility",
                "relationships",
            ]) {
                assert!(
                    rows.iter().any(|row| row.key == key),
                    "{} {key}",
                    definition.label
                );
                let Some(field) = InlineField::of_key(key) else {
                    continue;
                };
                let words = match field {
                    InlineField::Tags => "coast; guild",
                    InlineField::Aliases => r"The Fox; Red\; Blue",
                    InlineField::Relationships => "Owes [[Gate]]; Fears [[The King|Rex]]",
                    InlineField::Visibility => "Partially revealed",
                    InlineField::Image => "![[Art/Gate.png]]",
                    InlineField::Population => "500",
                    _ => "Some words",
                };
                reader.press_change(key, item);
                reader.set_field_text(campaign.id, field, words);
                assert!(
                    matches!(reader.save_field(field, item, &index, &campaign), Some(Nav::Reload(at)) if at == id),
                    "{key} {:?}",
                    reader.error()
                );
                let saved =
                    Entry::parse(&item.entry.path, &fs::read_to_string(&path).unwrap()).unwrap();
                assert_eq!(field.read(&saved), words, "{key}");
                match field {
                    InlineField::Tags => {
                        assert_eq!(properties::tags(&saved.fields), ["coast", "guild"])
                    }
                    InlineField::Aliases => assert_eq!(aliases(&saved), ["The Fox", "Red; Blue"]),
                    InlineField::Relationships => assert_eq!(link_values(&saved, key).len(), 2),
                    InlineField::Image => assert_eq!(image_target(&saved), Some("Art/Gate.png")),
                    _ => {}
                }
                reader
                    .last_change()
                    .unwrap()
                    .undo(&texts::Texts::new(), &campaign)
                    .unwrap();
                assert_eq!(fs::read_to_string(&path).unwrap(), before);
            }
            if definition.kind() == WorldType::NPC {
                use std::time::Duration;
                // One pass through the NPC fields. Leave an explicit relationship
                // unfinished and let the text save while a second note is open.
                reader.edit_text_fields(item, &index);
                let fields = [
                    (InlineField::Occupation, "Boatman"),
                    (InlineField::Species, "Elf"),
                    (InlineField::Pronouns, "he/him"),
                    (InlineField::Disposition, "Friendly"),
                    (InlineField::Role, "Treasurer"),
                    (InlineField::Tags, "harbor; ferry"),
                ];
                for (key, words) in fields {
                    assert_eq!(reader.field_words(key).as_deref(), Some(""));
                    reader.set_field_text(campaign.id, key, words);
                }
                reader.press_change("relationships", item);
                reader.set_field_text(campaign.id, InlineField::Relationships, "Owes [[Gate]]");
                let due = reader.next_field_save().unwrap();
                assert_eq!(
                    reader.save_fields_due(due - Duration::from_millis(1), &index, &campaign),
                    crate::lookup::Changed::Nothing
                );
                assert_eq!(fs::read_to_string(&path).unwrap(), before);
                let other = index
                    .items
                    .iter()
                    .find(|candidate| candidate.entry.id != id && edit::editable(candidate, &index))
                    .unwrap();
                reader.open_item(other);
                reader.press_change("in", other);
                let changes =
                    reader.save_fields_due(due + Duration::from_secs(10), &index, &campaign);
                assert_eq!(changes, index.changed_note(id));
                assert_eq!(reader.showing(), Some(other.entry.id));
                assert_eq!(reader.picker_view().unwrap().key, "in");
                assert_eq!(reader.next_field_save(), None);
                let saved =
                    Entry::parse(&item.entry.path, &fs::read_to_string(&path).unwrap()).unwrap();
                for (key, words) in fields {
                    assert_eq!(key.read(&saved), words);
                }
                assert!(InlineField::Relationships.read(&saved).is_empty());
                reader.open_item(item);
                assert_eq!(
                    reader.field_words(InlineField::Relationships).as_deref(),
                    Some("Owes [[Gate]]")
                );
                reader
                    .last_change()
                    .unwrap()
                    .undo(&texts::Texts::new(), &campaign)
                    .unwrap();
                let undone =
                    Entry::parse(&item.entry.path, &fs::read_to_string(&path).unwrap()).unwrap();
                assert!(InlineField::Tags.read(&undone).is_empty());
                assert_eq!(InlineField::Occupation.read(&undone), "Boatman");

                // An idle save between two tags must leave the separator in
                // the active box so the DM can carry on typing the next tag.
                reader.press_change("tags", item);
                reader.set_field_text(campaign.id, InlineField::Tags, "harbor;");
                let due = reader.next_field_save().unwrap();
                reader.save_fields_due(due, &index, &campaign);
                assert_eq!(
                    reader.field_words(InlineField::Tags).as_deref(),
                    Some("harbor;")
                );
                assert!(!reader.field_unsaved(InlineField::Tags));
                let saved =
                    Entry::parse(&item.entry.path, &fs::read_to_string(&path).unwrap()).unwrap();
                assert_eq!(InlineField::Tags.read(&saved), "harbor");
            }
        }
    }

    #[test]
    fn relationship_picker_edits_only_its_list_and_keeps_later_links() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Campaign::local(Uuid::new_v4(), "Sample", dir.path());
        let guild = Uuid::new_v4();
        let ford = create_entry(&campaign, "Ford", &WorldType::ORGANIZATION).unwrap();
        let port = create_entry(&campaign, "Port", &WorldType::ORGANIZATION).unwrap();
        let member = create_entry(&campaign, "Mara", &WorldType::NPC).unwrap();
        let cove = create_entry(&campaign, "Cove", &WorldType::LOCATION).unwrap();
        let before = format!(
            "---\nsplat_schema: 2\nsplat_id: {guild}\nsplat_kind: world\nsplat_name: Guild\nsplat_type: organization\nsplat_allies:\n- '[[Ford]]'\nsplat_rivals: ['[[Port]]']\n---\n# Guild\n"
        );
        let path = dir.path().join("Guild.md");
        fs::write(&path, &before).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &index.items[index.position(guild).unwrap()];
        let notes = texts::WorldNotes::default();
        let mut reader = notes.reader();
        let mut lookup = notes.reader();
        lookup.compact = true;
        reader.open_item(item);
        reader.press_change("relationships", item);
        reader.set_field_text(campaign.id, InlineField::Relationships, "Owes");
        assert!(reader.field_error(InlineField::Relationships).is_some());
        assert!(
            reader
                .save_field(InlineField::Relationships, item, &index, &campaign)
                .is_none()
        );
        assert_eq!(
            reader.field_words(InlineField::Relationships).as_deref(),
            Some("Owes")
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        reader.discard_inline(campaign.id, guild, InlineField::Relationships, "Owes");
        assert!(reader.field_error(InlineField::Relationships).is_none());

        for &key in EXTRA_LINKS {
            assert!(field_creation(key).is_some(), "{key} has a Create action");
        }
        assert!(field_creation("creature").is_none());
        reader.press_change("leader", item);
        assert!(matches!(
            reader.pick_and_change(PickAct::Create("Nerava".into(), Some(cove)), item, &index, &campaign),
            Some(Nav::Reload(id)) if id == guild
        ));
        let created = dir.path().join("NPCs/Nerava.md");
        let npc = fs::read_to_string(&created).unwrap();
        assert!(npc.contains("splat_type: npc"));
        let made = Entry::parse("NPCs/Nerava.md", &npc).unwrap();
        assert_eq!(
            index.world_value_target(world_field(&made, "in").unwrap()),
            index.position(cove)
        );
        let linked = fs::read_to_string(&path).unwrap();
        assert!(linked.contains("[[Nerava]]"));
        let refreshed = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let target = &refreshed.items[refreshed.position(made.id).unwrap()];
        lookup.open_item(target);
        let texts = notes.texts();
        texts.view(&campaign, target, texts::Place::Lookup).unwrap();
        texts.edited(
            campaign.id,
            made.id,
            texts::Place::Lookup,
            "The watch owes her a favour.",
        );
        let unchanged = || {
            assert_eq!(fs::read_to_string(&path).unwrap(), linked);
            assert_eq!(fs::read_to_string(&created).unwrap(), npc);
        };
        // The file still holds the original bytes. The shared body guard
        // must also protect a direct Undo before the next automatic save.
        let refusal = reader
            .last_change()
            .unwrap()
            .undo(texts, &campaign)
            .unwrap_err();
        assert!(refusal.contains("NPCs/Nerava.md"), "{refusal}");
        unchanged();
        let press = |reader: &mut Reader, other: &Reader| {
            let owner = NoteOwner::of(item, &campaign).unwrap();
            let ticket = reader
                .held
                .results
                .get(&Slot::Note(owner))
                .unwrap()
                .ticket_for_caller_test();
            reader
                .footer_press(
                    design::outcome::Press {
                        id: FooterAct::Undo,
                        ticket: Some(ticket),
                    },
                    Some(guild),
                    &campaign,
                    Some(other),
                )
                .0
        };
        assert!(press(&mut reader, &lookup).is_none());
        assert_eq!(
            texts.words_of(campaign.id, made.id).as_deref(),
            Some("The watch owes her a favour.")
        );
        unchanged();
        assert!(texts.discard(campaign.id, made.id).is_some());

        // The readers keep separate property drafts. Leaving Lookup's target
        // parks this draft, and a draft on another NPC must survive a retry.
        lookup.press_change("occupation", target);
        lookup.set_field_text(campaign.id, InlineField::Occupation, "Captain");
        lookup.open_item(&refreshed.items[refreshed.position(member).unwrap()]);
        assert!(press(&mut reader, &lookup).is_none());
        assert!(
            reader
                .footer_plain(item, &refreshed, Some(&campaign), |_, _| {})
                .iter()
                .any(|row| row.words.contains("NPCs/Nerava.md") && row.undo.is_some()),
            "the refused action names NPCs/Nerava.md"
        );
        unchanged();
        lookup.open_item(target);
        assert_eq!(
            lookup.field_words(InlineField::Occupation).as_deref(),
            Some("Captain")
        );
        lookup.discard_inline(campaign.id, made.id, InlineField::Occupation, "Captain");
        let unrelated = &refreshed.items[refreshed.position(member).unwrap()];
        lookup.open_item(unrelated);
        lookup.open_log(campaign.id, member, "Mara", "Ask [[Nerava]]");
        assert!(
            press(&mut reader, &lookup).is_none(),
            "a pending Log link needs Nerava"
        );
        // A deferred refusal belongs to the pressed action even after navigation.
        let mut checks = super::super::creation::Creations::default();
        let owner = NoteOwner::of(item, &campaign).unwrap();
        let ticket = reader
            .held
            .results
            .get(&Slot::Note(owner))
            .unwrap()
            .ticket_for_caller_test();
        let fresh = std::sync::Arc::new(ContentIndex::load(&[], Some(&campaign)).unwrap());
        checks.press_links(
            &reader,
            ticket,
            fresh.clone(),
            &crate::state_context::StateContext::new(),
        );
        let frame = PaneFrame::new();
        let mut messages = Messages::new();
        reader.footer(
            &frame,
            &mut messages,
            item,
            &fresh,
            Some(&campaign),
            (None, checks.checking()),
        );
        assert!(
            messages.into_plain().iter().any(|row| row
                .undo
                .as_ref()
                .is_some_and(|step| matches!(step.lock, design::outcome::Lock::Blocked(_)))),
            "relationship Undo explains the pending check"
        );
        reader.open_item(unrelated);
        checks.wait();
        let _ = checks.poll(
            Some(&campaign),
            [&mut reader, &mut lookup],
            Some(&fresh),
            |_| false,
            |_| Ok(()),
        );
        let refused = |reader: &mut Reader, note: &Item| {
            reader
                .footer_plain(note, &fresh, Some(&campaign), |_, _| {})
                .iter()
                .any(|row| row.words.contains("Nerava") && row.undo.is_some())
        };
        assert!(
            !refused(&mut reader, unrelated),
            "Mara cannot inherit the other note’s refusal"
        );
        assert!(
            refused(&mut reader, item),
            "the Guild keeps the reason and the retry"
        );
        lookup.discard_log(campaign.id, member, "Ask [[Nerava]]");
        lookup.press_change("occupation", unrelated);
        lookup.set_field_text(campaign.id, InlineField::Occupation, "Scout");
        assert!(matches!(press(&mut reader, &lookup), Some(Nav::Reload(id)) if id == guild));
        assert_eq!(
            lookup.field_words(InlineField::Occupation).as_deref(),
            Some("Scout")
        );
        assert!(!created.exists());
        assert_eq!(fs::read_to_string(&path).unwrap(), before);

        // A link already present in the bytes Undo would restore still needs
        // the new file, even if the Leader field is the only new link.
        fs::write(&path, format!("{before}Ask [[Nerava]].\n")).unwrap();
        reader.press_change("leader", item);
        reader
            .pick_and_change(
                PickAct::Create("Nerava".into(), None),
                item,
                &index,
                &campaign,
            )
            .unwrap();
        assert!(
            press(&mut reader, &lookup).is_none(),
            "the Guild’s older link needs Nerava"
        );
        fs::write(&path, &before).unwrap();

        reader.press_change("in", item);
        reader.preview_field_creation(campaign.id, item, "in", "Beacon Hall", Some(guild));
        assert!(
            reader
                .pick_and_change(PickAct::CreateChosen, item, &index, &campaign)
                .is_none()
        );
        assert!(reader.take_picker_refusal().unwrap().contains("place loop"));
        assert!(!dir.path().join("Locations/Beacon Hall.md").exists());
        assert!(reader.escape());

        // The member owns Part of, including a list changed outside Splat after
        // the picker opened. An unrelated edit to the guild survives its Undo.
        let member_path = dir.path().join("NPCs/Mara.md");
        let original = fs::read_to_string(&member_path).unwrap();
        let member_before = fields::patch(
            &original,
            "part_of",
            Value::Sequence(vec!["[[Port]]".into()]),
        )
        .unwrap();
        let malformed = original.replace(
            "splat_type: npc",
            "splat_type: npc\nsplat_part_of:\n- {link: '[[Lost Guild]]'}",
        );
        fs::write(&member_path, &malformed).unwrap();
        let Err(why) = reader.add_member(guild, member, &index, &campaign) else {
            panic!("adding a member overwrote an unread group");
        };
        assert!(
            why.contains("NPCs/Mara.md") && why.contains("Part of"),
            "{why}"
        );
        assert_eq!(fs::read_to_string(&member_path).unwrap(), malformed);
        fs::write(&member_path, &member_before).unwrap();
        lookup.begin_edit(&campaign, &index.items[index.position(member).unwrap()]);
        assert!(
            matches!(
                reader.add_member(guild, member, &index, &campaign),
                Err(why) if why == FINISH_FIELD_EDIT.as_str()
            ),
            "the member review blocks the picker"
        );
        lookup.discard_draft(member);
        assert!(matches!(
            reader.add_member(guild, member, &index, &campaign),
            Ok(Nav::Return { changed, show }) if changed == member && show == guild
        ));
        let joined = fs::read_to_string(&member_path).unwrap();
        assert!(
            joined.contains("[[Port]]") && joined.contains("[[Guild]]"),
            "{joined}"
        );
        assert!(reader.add_member(guild, member, &index, &campaign).is_err());
        let membership = reader.last_change().unwrap();
        reader.press_change("leader", item);
        reader
            .pick_and_change(
                PickAct::Match(index.position(member).unwrap()),
                item,
                &index,
                &campaign,
            )
            .unwrap();
        let led = fs::read_to_string(&path).unwrap();
        assert_ne!(led, before);
        membership.undo(&reader.held.texts, &campaign).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), led);
        assert_eq!(fs::read_to_string(&member_path).unwrap(), member_before);
        reader
            .last_change()
            .unwrap()
            .undo(&reader.held.texts, &campaign)
            .unwrap();

        let rows = reader.value_rows(item, &index);
        for (key, name, target) in [("allies", "Ford", ford), ("rivals", "Port", port)] {
            let row = rows.iter().find(|row| row.key == key).unwrap();
            assert_eq!(
                row.value,
                ValueShown::Groups(vec![(name.into(), index.position(target))])
            );
            reader.press_change(key, item);
            assert_eq!(reader.picker_leave_out(item, &index), [guild, target]);
            assert_eq!(
                reader.picker_removes(item, &index),
                [format!("Remove {name}")]
            );
        }
        reader.press_change("allies", item);
        let later = before.replace(
            "splat_rivals",
            "- '[[Port|Harbour]]' # Agreed today\nsplat_rivals",
        );
        fs::write(&path, &later).unwrap();
        assert!(matches!(
            reader.pick_and_change(PickAct::Remove(0), item, &index, &campaign),
            Some(Nav::Reload(id)) if id == guild
        ));
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            later.replace("- '[[Ford]]'\n", "")
        );
        reader
            .last_change()
            .unwrap()
            .undo(&texts::Texts::new(), &campaign)
            .unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), later);

        // The root note and a note in a subfolder can have the same file name.
        let root = Uuid::new_v4();
        fs::write(dir.path().join("Ford.md"), format!(
            "---\nsplat_schema: 2\nsplat_id: {root}\nsplat_kind: world\nsplat_name: Ford\nsplat_type: organization\n---\n# Ford\n"
        )).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &index.items[index.position(guild).unwrap()];
        for key in ["leader", "territory"] {
            let mut reader = Reader::default();
            reader.open_item(item);
            reader.press_change(key, item);
            let at = index.position(root).unwrap();
            assert!(
                reader
                    .pick_and_change(PickAct::Match(at), item, &index, &campaign)
                    .is_some()
            );
            let saved = Entry::parse("Guild.md", &fs::read_to_string(&path).unwrap()).unwrap();
            let value = world_field(&saved, key).unwrap();
            assert_eq!(
                index.world_value_target(value.as_sequence().map_or(value, |links| &links[0])),
                Some(at),
                "{key} {value:?}"
            );
        }
        // Both links carry identical labels. A removal must name its file.
        fs::create_dir(dir.path().join("North")).unwrap();
        fs::rename(dir.path().join("Ford.md"), dir.path().join("North/Ford.md")).unwrap();
        fs::write(
            &path,
            before.replace(
                "- '[[Ford]]'",
                "- '[[North/Ford|Ford]]'\n- '[[Organizations/Ford|Ford]]'",
            ),
        )
        .unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &index.items[index.position(guild).unwrap()];
        for reader in [&mut reader, &mut lookup] {
            reader.open_item(item);
            reader.press_change("allies", item);
            let names = reader.picker_removes(item, &index);
            assert_eq!(
                names,
                [root, ford]
                    .map(|id| format!("Remove {}", index.shown_name(index.position(id).unwrap()))),
                "name the particular Ford on each Remove"
            );
        }
        let custom = create_entry(&campaign, "Pilots", &WorldType::from_words("faction")).unwrap();
        for (reader, field, words) in [
            (&mut reader, InlineField::Aliases, "River watch"),
            (&mut lookup, InlineField::Relationships, "Owes [[Mara]]"),
        ] {
            let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
            let note = &index.items[index.position(custom).unwrap()];
            reader.open_item(note);
            let rows = reader.value_rows(note, &index);
            assert!(
                rows.iter().any(|row| row.key == field.key()),
                "offer {} on a faction",
                field.key()
            );
            reader.press_change(field.key(), note);
            reader.set_field_text(campaign.id, field, words);
            reader.save_field(field, note, &index, &campaign).unwrap();
        }
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        assert!(
            index.names_exactly("river watch"),
            "the faction alias is searchable"
        );
        let target = &index.items[index.position(member).unwrap()];
        let facts = super::super::related::related_facts(target, &index);
        assert!(
            facts.relationships.iter().any(|page| page.name == "Pilots"),
            "the faction appears on Mara"
        );
    }
}
