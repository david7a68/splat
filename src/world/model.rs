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
    /// A plain World note: `Give this note a type`.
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
    /// A status's words.
    Words(String),
    /// Part of: each group, as a link or a missing name.
    Groups(Vec<(String, Option<usize>)>),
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
    /// `Remove <group>` of Part of, by its place in the list.
    Remove(usize),
    /// `Clear value`.
    Clear,
    Cancel,
    /// `Create location “words”` (Place): a new location note, which becomes the place.
    CreateLocation(String),
    /// `Create faction “words”` (Part of): a new note of type `faction`, which joins the groups.
    CreateFaction(String),
}

/// What a picker press hands the writer: a value, or a note to make that then becomes the value
/// (Place) or joins the list (Part of).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Chosen {
    Value(FieldValue),
    New(NewNote),
}

/// A value field's new value, in the field's shape: one note (Stat block, Place), the list of
/// notes (Part of), or no note. Clear makes the shape of its field (`cleared`), so Part of's is
/// an empty list, which the merge with the file's list reads as every shown group removed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum FieldValue {
    Note(Value),
    Notes(Vec<Value>),
    NoNote,
}

impl FieldValue {
    /// No value, in the shape of field `key`: Part of's is an empty list.
    pub(crate) fn cleared(key: &str) -> Self {
        if key == "part_of" {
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
    pub reminder: Option<String>,
    /// `[[Session 1]], Day 2:` in the session's name, or none.
    pub stamp: Option<String>,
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
                    ReaderResult::Change(owner, change) => {
                        unchanged(campaign.path.join(&owner.path), change.after())
                    }
                    ReaderResult::Reloaded(_, id) => {
                        let Some((path, expected)) = self
                            .edits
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
                            self.edits.remove(id);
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

    /// The heading a link or a check asked to show, once, for the entry `id`.
    pub fn take_heading_for(&mut self, id: Uuid) -> Option<String> {
        if self.heading_document.is_none_or(|document| document == id) {
            self.heading_document = None;
            self.heading.take()
        } else {
            None
        }
    }

    /// Title actions and roll table controls use the same permission, also during draft review.
    pub fn can_log(&self, item: &Item, index: &ContentIndex, campaign: &Campaign) -> bool {
        edit::editable(item, index) && !self.editing(item.entry.id, campaign)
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
                    if let Some(open) = self.held.log_fields.get_mut(&(campaign.id, id)) {
                        open.field.focus = true;
                    } else {
                        self.open_log(campaign.id, id, &item.entry.name, "");
                    }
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
                    .log_fields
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
            make_type: !self.compact
                && item.is_world_note()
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
            reader: self.held.number,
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
            reader: self.held.number,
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
        !self.hold_rename && self.held.renames.busy_for(self.held.number)
    }

    /// Give only the copy named by this choice a new identity.
    pub fn separate(&mut self, campaign: &Campaign, copy: &DuplicateCopy) -> Option<Nav> {
        match new_identity(&self.held.texts, campaign, copy) {
            Ok((undo, id)) => {
                self.held
                    .results
                    .record(ReaderResult::Identity(campaign.id, undo));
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
        if let Go::Many(positions) = &followed {
            self.choose_link(positions.clone(), target);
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
            Destination::Several { ids, words } => {
                let positions: Vec<usize> =
                    ids.iter().filter_map(|&id| index.position(id)).collect();
                self.choose_link(positions.clone(), words);
                Go::Many(positions)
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
        &self.many
    }

    /// The DM chose one of a link's several notes.
    pub fn choose_many(&mut self, index: &ContentIndex, position: usize) -> Option<Nav> {
        let heading = self.many_heading.take();
        self.heading_document = Some(index.items[position].entry.id);
        self.settle(Go::Item(position, heading))
    }

    /// The value rows of a campaign entry (Stat block, Place, Part of), in the read order.
    /// World's reader and Lookup's show the same rows.
    pub fn value_rows(&self, item: &Item, index: &ContentIndex) -> Vec<ValueRow> {
        let mut rows = Vec::new();
        for (key, label) in [
            ("creature", "Stat block"),
            ("in", "Place"),
            ("home", "Home base"),
        ] {
            // Keep hand-written values of every kind. Only people need an empty Home base.
            if key == "home"
                && world_type(&item.entry) != WorldType::NPC
                && reader_field(&item.entry, key).is_none()
            {
                continue;
            }
            if key == "creature" && !fights(&item.entry) {
                continue;
            }
            if key == "creature"
                && reader_field(&item.entry, key).is_none()
                && self.adding.contains_key(&(self.run_owner, item.entry.id))
            {
                continue;
            }
            let target = if key == "in" {
                index.place_of(item.entry.id)
            } else {
                index.world_target(&item.entry, key)
            };
            if !edit::editable(item, index) && reader_field(&item.entry, key).is_none() {
                continue;
            }
            let value = if let Some(at) = target {
                ValueShown::Link(at, index.items[at].entry.name.clone())
            } else if key == "in" && !index.place_choices(item.entry.id).is_empty() {
                let name = reader_field(&item.entry, key)
                    .map(|value| link_name(value, label))
                    .unwrap_or_default();
                ValueShown::PlaceChoices(place_choices_words(
                    &name,
                    index.place_choices(item.entry.id).len(),
                ))
            } else if let Some(value) = reader_field(&item.entry, key) {
                ValueShown::Missing(link_name(value, label))
            } else {
                ValueShown::NotSet
            };
            rows.push(ValueRow {
                key,
                label,
                value,
                blocked: None,
            });
        }
        let groups = index.groups_of(&item.entry);
        let unread = self.unread_groups(item.entry.id);
        if !groups.is_empty() || unread.is_some() || edit::editable(item, index) {
            let value = if unread.is_some() {
                ValueShown::NotRead
            } else if groups.is_empty() {
                ValueShown::NotSet
            } else {
                ValueShown::Groups(
                    groups
                        .iter()
                        .map(|(name, target)| match target {
                            Some(at) => (index.items[*at].entry.name.clone(), Some(*at)),
                            None => (name.clone(), None),
                        })
                        .collect(),
                )
            };
            rows.push(ValueRow {
                key: "part_of",
                label: "Part of",
                value,
                blocked: unread,
            });
        }
        if !self.status_editing && ReaderStatus::of(item, index, true) == ReaderStatus::Row {
            let value = status(&item.entry);
            rows.push(ValueRow {
                key: "status",
                label: status_label(item),
                value: if status_unread(&item.entry) {
                    ValueShown::NotRead
                } else if stories::is_story(item) {
                    ValueShown::Words(stories::group(item).1)
                } else if value.is_empty() {
                    ValueShown::NotSet
                } else {
                    ValueShown::Words(value.to_owned())
                },
                blocked: None,
            });
        }
        rows
    }

    /// A duplicate note's values, read only: label, name and the note it opens.
    pub fn duplicate_rows(
        item: &Item,
        index: &ContentIndex,
    ) -> Vec<(&'static str, String, Option<usize>)> {
        [
            ("creature", "Stat block"),
            ("in", "Place"),
            ("home", "Home base"),
            ("status", "Status"),
        ]
        .into_iter()
        .filter_map(|(key, label)| {
            let value = world_field(&item.entry, key).filter(|value| !empty_optional(value))?;
            if key == "status" {
                return Some((label, value.as_str()?.trim().to_owned(), None));
            }
            let target = edit::value_target(index, value);
            let name = target.map_or_else(
                || link_name(value, label),
                |at| index.items[at].entry.name.clone(),
            );
            Some((label, name, target))
        })
        .collect()
    }

    /// `Change` on a value row: its picker opens, or the Status field with its words.
    pub fn press_change(&mut self, key: &'static str, item: &Item) {
        let id = item.entry.id;
        if self.edits.get(&id).is_some_and(|draft| draft.dirty()) {
            return;
        }
        if key == "status" {
            self.picker = None;
            status(&item.entry).clone_into(&mut self.status);
            status(&item.entry).clone_into(&mut self.status_start);
            self.status_editing = true;
            self.status_select = true;
        } else {
            self.picker = Some(Picker { key, focus: true });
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
                "in" => "Find a location",
                "home" => "Find a home base",
                "part_of" => "Find a group",
                _ => "Find a stat block",
            },
            focus: picker.focus,
        })
    }

    /// The picker's field took the keyboard.
    pub fn picker_focused(&mut self) {
        if let Some(picker) = &mut self.picker {
            picker.focus = false;
        }
    }

    fn picker_groups(item: &Item) -> Vec<Value> {
        part_of(&item.entry).into_iter().cloned().collect()
    }

    /// The notes the open picker leaves out: the note itself, and for Part of the groups it is
    /// already part of (a few).
    pub fn picker_leave_out(&self, item: &Item, index: &ContentIndex) -> Vec<Uuid> {
        let mut out = vec![item.entry.id];
        if self
            .picker
            .as_ref()
            .is_some_and(|picker| picker.key == "part_of")
        {
            out.extend(
                Self::picker_groups(item)
                    .iter()
                    .filter_map(|value| index.world_value_target(value))
                    .map(|at| index.items[at].entry.id),
            );
        }
        out
    }

    /// Part of's `Remove <group>` names, one for each group, while its picker is open.
    pub fn picker_removes(&self, item: &Item) -> Vec<String> {
        if self
            .picker
            .as_ref()
            .is_none_or(|picker| picker.key != "part_of")
        {
            return Vec::new();
        }
        Self::picker_groups(item)
            .iter()
            .map(|group| format!("Remove {}", link_name(group, "group")))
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
        let groups = Self::picker_groups(item);
        let new = |name: &str, kind: WorldType| {
            let name = name.trim();
            (!name.is_empty()).then(|| {
                Chosen::New(NewNote {
                    name: name.to_owned(),
                    kind,
                })
            })
        };
        let chosen = match act {
            PickAct::Match(at) => Some(Chosen::Value(if key == "part_of" {
                let mut groups = groups;
                groups.push(index.link_to(at).into());
                FieldValue::Notes(groups)
            } else {
                FieldValue::Note(stored_link(&index.items[at].entry))
            })),
            PickAct::Remove(at) if at < groups.len() => {
                let mut groups = groups;
                groups.remove(at);
                Some(Chosen::Value(FieldValue::Notes(groups)))
            }
            PickAct::Remove(_) => None,
            PickAct::Clear => Some(Chosen::Value(FieldValue::cleared(key))),
            PickAct::Cancel => None,
            PickAct::CreateLocation(ref name) if matches!(key, "in" | "home") => {
                new(name, WorldType::LOCATION)
            }
            PickAct::CreateFaction(ref name) if key == "part_of" => {
                new(name, WorldType::from_words("faction"))
            }
            PickAct::CreateLocation(_) | PickAct::CreateFaction(_) => None,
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
        let key = self.picker.as_ref()?.key;
        let go = match self.pick_value(act, item, index)? {
            Chosen::Value(value) => self.change(campaign, item, index, key, value.into_value()),
            Chosen::New(note) => {
                let (value, plan) = match note.plan(campaign, index) {
                    Ok(made) => made,
                    Err(error) => {
                        self.picker = Some(Picker { key, focus: false });
                        self.error = Some(error);
                        return None;
                    }
                };
                let value = if key == "part_of" {
                    let mut groups = Self::picker_groups(item);
                    groups.push(value);
                    Value::Sequence(groups)
                } else {
                    value
                };
                let go = self.change_making(campaign, item, index, key, value, Some(plan));
                if go.is_none() && self.error.is_some() {
                    self.picker = Some(Picker { key, focus: false });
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

    /// The open Status field's words, while it is open.
    pub fn status_field(&self) -> Option<&str> {
        self.status_editing.then_some(self.status.as_str())
    }

    /// The Status field asks for the keyboard with its words selected, once.
    pub fn take_status_select(&mut self) -> bool {
        std::mem::take(&mut self.status_select)
    }

    pub fn set_status_text(&mut self, words: &str) {
        words.clone_into(&mut self.status);
        if let Some(id) = self.showing
            && self.status_unsaved_now()
        {
            self.end_field_reload(id);
        }
    }

    /// Compare against the words the DM first saw, even after an index reload.
    pub fn status_unsaved(&self) -> bool {
        self.status_unsaved_now()
    }

    pub fn discard_status(&mut self, campaign: Uuid, id: Uuid, expected: &str) {
        if self.showing == Some(id)
            && self.status_field() == Some(expected)
            && self.status_unsaved()
        {
            let draft = StatusDraft {
                start: self.status_start.clone(),
                words: self.status.clone(),
                name: self.showing_name.clone(),
            };
            self.held
                .results
                .record(ReaderResult::StatusDiscarded((campaign, id), draft));
            self.close_status(id);
        }
    }

    /// Close a clean field, or discard its words after the DM chose Discard.
    pub fn close_status(&mut self, id: Uuid) {
        if self.showing == Some(id) {
            self.status_editing = false;
            self.status_select = false;
        }
    }

    /// `Save status`, or Enter in its field.
    pub fn save_status(
        &mut self,
        item: &Item,
        index: &ContentIndex,
        campaign: &Campaign,
    ) -> Option<Nav> {
        if self.showing != Some(item.entry.id)
            || !edit::editable(item, index)
            || !self.status_unsaved()
            || self.edits.contains_key(&item.entry.id)
        {
            return None;
        }
        let wanted = self.status.trim().to_owned();
        let go = self.change(campaign, item, index, "status", wanted.into())?;
        self.end(recovery(Recovery::Status, campaign.id, item.entry.id));
        self.status_editing = false;
        self.status_drafts.remove(&item.entry.id);
        self.settle(go)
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
        if !takes_log(item, index)
            || self.editing(item.entry.id, campaign)
            || self.edited_elsewhere.contains(&item.entry.id)
        {
            return None;
        }
        let open = self.held.log_fields.get(&key)?;
        Some(LogFieldView {
            reminder: match &open.source {
                LogSource::Reminder(cue) => Some(cue.describe()),
                _ => None,
            },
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
        if let Some(open) = self.held.log_fields.get_mut(&(campaign, id)) {
            open.select = false;
            open.field.focus = false;
        }
    }

    pub fn set_log_words(&mut self, campaign: Uuid, id: Uuid, words: &str) {
        if let Some(open) = self.held.log_fields.get_mut(&(campaign, id)) {
            words.clone_into(&mut open.field.words);
        }
    }

    /// Enter (or `Add`) in the Log field keeps an empty line open for typing.
    pub fn log_enter(&mut self, item: &Item, campaign: &Campaign) -> Option<Nav> {
        let key = (campaign.id, item.entry.id);
        let words = self
            .held
            .log_fields
            .get(&key)?
            .field
            .words
            .trim()
            .to_owned();
        if words.is_empty() {
            self.held.log_fields.get_mut(&key)?.field.focus = true;
            return None;
        }
        let origin = self.held.log_fields.get(&key)?.from;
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
        let logs = &mut self.held.log_fields;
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

    /// `Make NPC`, `Make location` or `Make <type>`: the plain note becomes an entry.
    pub fn make_type(
        &mut self,
        campaign: &Campaign,
        item: &Item,
        kind: &crate::world::WorldType,
    ) -> Option<Nav> {
        match make_entry(&self.held.texts, campaign, item, kind) {
            Ok(id) => {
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
        self.footer(&frame, &mut messages, item, index, campaign, None);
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
                .edits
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
            self.footer_act_plain(press, open, campaign)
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
    ) -> Option<Nav> {
        let go = match press.id {
            FooterAct::Undo => {
                let ticket = press.ticket?;
                let shown = self.held.results.get_by(&ticket)?;
                match shown.value() {
                    ReaderResult::LogDiscarded(key, _)
                        if self.held.log_fields.contains_key(key) =>
                    {
                        return None;
                    }
                    ReaderResult::StatusDiscarded((_, id), _)
                        if self.status_editing || self.showing != Some(*id) =>
                    {
                        return None;
                    }
                    _ => {}
                }
                if let ReaderResult::FileRename(owner, _) = shown.value() {
                    let Go::Reload(id) = self.undo_result(ticket, Some(owner.id), campaign)? else {
                        return None;
                    };
                    return Some(Nav::Renamed(id));
                }
                if let Some(show) = open
                    && let ReaderResult::Change(owner, change) = shown.value()
                    && change.kind == ChangeKind::LogAndClear(Some(show))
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
                self.undo_dismiss(press.ticket?);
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
