//! The shared catalogue of built-in, package, and campaign entries.
use crate::state_context::StateContext;
#[path = "class.rs"]
pub mod class;
#[path = "creature.rs"]
pub mod creature;
#[path = "index.rs"]
pub mod index;
#[path = "presentation.rs"]
pub mod presentation;
#[path = "reader.rs"]
pub mod reader;
#[path = "spells.rs"]
pub mod spells;
#[path = "view.rs"]
pub mod view;
use crate::{
    campaigns::Campaigns,
    content_workspace::{CampaignDocument, Catalogue, DuplicateCopy},
    design::{
        self, Tone, icons,
        outcome::{Choice, FaultMessage, MessageChoice, Messages, Notice, Sentence, UndoStep},
    },
    matching::{Rank, Typed, with_other},
    persistence::{Campaign, Module},
    world::file_fault::FileFault,
};
use presentation::Section;
use splat::content::{
    self, Entry, SharedText,
    creature_filter::{Facets, Query},
};
use std::{
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub const BUILTIN_NAME: &str = "D&D 2024 · SRD 5.2.1";
/// The built-in entries' source on a list row beside an entry of the same name.
pub const BUILTIN_SHORT: &str = "SRD";

/// The Library and Lookup name the SRD on a row only when another source has that name.
#[derive(Clone, Copy, Debug)]
pub(crate) enum BuiltinName {
    Alone,
    Shared,
}

impl BuiltinName {
    pub(crate) fn of(shared: bool) -> Self {
        if shared { Self::Shared } else { Self::Alone }
    }

    pub(crate) fn source(self) -> Option<&'static str> {
        match self {
            Self::Alone => None,
            Self::Shared => Some(BUILTIN_SHORT),
        }
    }
}

/// The choice after a package copy's registration names what it changes, in its result's words.
pub const USE_COPY: &str = "Use the copy in encounters";
pub const USE_COPY_RESULT: Sentence = crate::sentence!("Encounters now use the copy.");

/// Why source editing is blocked for a file that the system will not read.
pub const UNREAD_EDIT: design::outcome::Sentence =
    splat::sentence!("Splat cannot read this file. Fix it outside Splat, then choose Try again.");

/// A file that cannot be read: what happened, how to recover, and Try again, which starts at the
/// message words. The system's words go to Technical details. Nothing here changes the file.
/// Returns whether Try again was chosen.
/// A read fault's first sentence in the reader, below the file line that names the file: it
/// says `this file`, so the path shows once. Messages away from the reader keep the path.
fn fault_here(fault: &FileFault) -> String {
    // The words are the owner's (`file_fault`), naming `this file`.
    match fault.act {
        crate::world::file_fault::Act::Read => fault.headline_naming("this file"),
        _ => fault.headline(),
    }
}

/// What is wrong with a repair draft now, and the line to mark. Any reason Save would refuse the
/// draft (`refusal`, from `Loaded::draft_refusal`) is the notice, a YAML fault in its own words. A
/// saved file whose own text does not parse has a parse fault: a draft Save would write has no
/// notice. Another fault (a read fault, a deleted manifest, a manifest with another identity) is
/// not in the draft's text, so its stored words stay until the file changes.
pub fn draft_repair_problem(
    note: &Note,
    draft: &str,
    refusal: Option<String>,
    recovery: Option<&(Module, String, bool)>,
) -> (Option<String>, Option<usize>) {
    let (problem, line) = crate::content_workspace::repair_problem(&note.path, draft);
    // A file the system will not read has no text to repair: its reader names the read fault.
    if note.fault.is_some() {
        return (None, line);
    }
    let Some(error) = note.error.as_ref() else {
        // A readable entry's draft: Save's own refusal, with a YAML fault in its own words.
        return (refusal.map(|refusal| problem.unwrap_or(refusal)), line);
    };
    if recovery.is_some_and(|(_, _, exists)| !exists) {
        return (Some(error.clone()), line);
    }
    let parse_fault = || {
        crate::content_workspace::repair_problem(&note.path, &note.text)
            .0
            .is_some()
    };
    match problem.or(refusal) {
        Some(problem) => (Some(problem), line),
        None if parse_fault() => (None, line),
        None => (Some(error.clone()), line),
    }
}

/// Whose file a note is: its owner's kind and id. Settings check package and campaign UUIDs
/// apart (`persistence.rs`), so a campaign and a package may share one: the kind is part of a
/// file's identity (M-L0.4a). Every file key in the Library is a [`FileId`].
#[derive(
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    Hash,
    Debug,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
)]
pub enum OwnerKey {
    #[default]
    Builtin,
    Package(Uuid),
    Campaign(Uuid),
}

/// One file in the Library: its owner (kind and id) and its path in the owner's folder. Two
/// packages can each have `Rules/Watch.md`, and so can a campaign and a package with one UUID:
/// they are different files.
pub type FileId = (OwnerKey, String);

/// Who owns an entry, and so whether and where it can be saved.
#[derive(Clone, Default, PartialEq, Debug)]
pub enum Owner {
    #[default]
    Builtin,
    Package(Module),
    Campaign(Campaign),
}

impl Owner {
    pub fn folder(&self) -> String {
        self.root()
            .and_then(Path::file_name)
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }
    /// The package's id, and `None` for a campaign or the built-in package. An owner has no
    /// UUID accessor that ignores its kind: a campaign may share a package's UUID (issue #505),
    /// so a check by UUID alone is not written. Compare [`Owner::key`] or use
    /// [`Owner::is_package`].
    ///
    /// ```compile_fail
    /// # use splat_content_ui::library::Owner;
    /// # let (owner, uuid) = (Owner::Builtin, uuid::Uuid::nil());
    /// let _ = owner.id() == Some(uuid);
    /// ```
    pub fn package_id(&self) -> Option<Uuid> {
        match self {
            Self::Package(module) => Some(module.id),
            Self::Builtin | Self::Campaign(_) => None,
        }
    }
    /// Whether this is the package `id`. A campaign may have the same UUID as a package
    /// (settings check package and campaign UUIDs apart), so the kind is part of the check: a
    /// UUID alone never stands for a package (issue #505, M-L0.5).
    pub fn is_package(&self, id: Uuid) -> bool {
        matches!(self, Self::Package(module) if module.id == id)
    }
    /// The owner's kind and id: the owner part of a [`FileId`].
    pub fn key(&self) -> OwnerKey {
        match self {
            Self::Builtin => OwnerKey::Builtin,
            Self::Package(module) => OwnerKey::Package(module.id),
            Self::Campaign(campaign) => OwnerKey::Campaign(campaign.id),
        }
    }
    pub fn root(&self) -> Option<&Path> {
        match self {
            Self::Builtin => None,
            Self::Package(module) => Some(&module.path),
            Self::Campaign(campaign) => Some(&campaign.path),
        }
    }
    pub fn editable(&self) -> bool {
        !matches!(self, Self::Builtin)
    }
    pub fn label(&self) -> String {
        match self {
            Self::Builtin => "Built-in package · Read only".into(),
            Self::Package(module) => format!("Package · {}", module.name),
            Self::Campaign(_) => "Campaign".into(),
        }
    }
    /// Where an entry came from.
    pub fn source(&self) -> &str {
        match self {
            Self::Builtin => BUILTIN_NAME,
            Self::Package(module) => &module.name,
            Self::Campaign(_) => "Campaign",
        }
    }
}

pub fn name_list(names: &[String]) -> String {
    let shown = &names[..names.len().min(3)];
    if names.len() > 3 {
        return format!("{} and {} more", shown.join(", "), names.len() - 3);
    }
    splat_campaign::and_list(shown)
}

/// Whether `entry`'s requirements meet `needs`: true also when they cannot be read, since such
/// a note may require anything (`content::Requirements::Unknown`).
fn required_or_unknown(entry: &Entry, needs: impl Fn(&[content::Reference]) -> bool) -> bool {
    match content::required_references(entry) {
        content::Requirements::Known(references) => needs(&references),
        content::Requirements::Unknown(_) => true,
    }
}

/// NPC roster rows keep their stat block and display name, rather than the NPC identity.
fn npc_slot(entry: &Entry) -> Option<(&str, &str)> {
    let world = entry
        .fields
        .get("splat_world")
        .filter(|_| entry.kind == "world" && crate::world::fights(entry))?;
    let creature = world.get("creature")?.get("id")?.as_str()?;
    Some((creature, &entry.name))
}

pub fn encounter_uses_entry(encounter: &Entry, entry: &Entry) -> bool {
    let npc = npc_slot(entry);
    encounter_uses(encounter, |id| id == entry.id, |slot| Some(slot) == npc)
}

fn encounter_uses(
    encounter: &Entry,
    by_id: impl Fn(Uuid) -> bool,
    by_slot: impl Fn((&str, &str)) -> bool,
) -> bool {
    if let content::Requirements::Known(refs) = content::required_references(encounter)
        && refs
            .iter()
            .any(|r| matches!(r, content::Reference::Id(id) if by_id(*id)))
    {
        return true;
    }
    encounter
        .fields
        .get("splat_encounter")
        .and_then(|setup| setup.get("roster"))
        .and_then(serde_yaml_ng::Value::as_sequence)
        .is_some_and(|roster| {
            roster
                .iter()
                .filter_map(|slot| {
                    let creature = slot.get("creature")?.get("id")?.as_str()?;
                    let name = slot.get("overrides")?.get("name")?.as_str()?;
                    Some((creature, name))
                })
                .any(by_slot)
        })
}

/// A Library choice also keeps the displayed revision. A row can move or change
/// in place without a new layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DuplicateEntry {
    row: NoteAt,
    revision: design::memo::Revision,
    copy: DuplicateCopy,
    // A key alone can make a duplicate. Sync can fix it without changing the ID.
    pub(crate) original: SharedText,
}

impl DuplicateEntry {
    pub fn target(&self) -> &DuplicateCopy {
        &self.copy
    }

    pub fn checked(&self, loaded: Option<&Loaded>, campaigns: &Campaigns) -> Result<usize, String> {
        self.copy.check_owner(campaigns)?;
        loaded
            .and_then(|loaded| {
                let at = loaded.at(self.row)?;
                (loaded.duplicate_entry(at).ok().as_ref() == Some(self)).then_some(at)
            })
            .ok_or_else(|| self.copy.changed())
    }
}

/// What a press in a Library typed footer asks for (M-L0.4b). A kept result's press comes back
/// with its ticket, which names the entry its line showed: the act runs only while that entry
/// stands, so a press never reaches a newer result of the same kind or owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LibraryPress {
    /// The Undo of a result in the Library's own store (`LibraryKept`): the ticket gives its kind.
    Undo,
    /// This reader's Add to fight. The run checks the ticket for its latest step.
    UndoFight,
    /// The link offer's `Update <n> links`: a kept offer line (`KeptOutcome::Offer`), so its
    /// press comes back with the offer's ticket.
    UpdateLinks,
    /// The link update's Undo.
    UndoLinks,
    /// The registration's Undo.
    UndoRegistration,
    /// `Use the copy in encounters`, on the registration's line: the registration's ticket.
    UseCopy,
    /// The source change's Undo.
    UndoRosters,
    /// The first heading's fix, `Use <name>`.
    FixHeading,
    /// A stat line's fix, `Use <value>`: its stat's key and label, and the value it writes.
    UseVital(&'static str, &'static str, i64),
    /// A broken manifest's recovery (`Write the manifest again`, `Replace with a basic …`).
    Repair,
    /// Move to a broken link in the file that showed this warning.
    EditLine(NoteAt, usize),
    /// The exact choice shown, including every member of a folder repair.
    SeparateEntry(DuplicateEntry),
    SeparateEntries(std::sync::Arc<[DuplicateEntry]>),
    /// `Copy <entry> to <package>`: the campaign entry the open package entry links to.
    CopyDependency(Uuid),
}

/// The heading fix's result: its Undo.
pub const HEADING_CHANGE_UNDO: UndoStep = UndoStep::words("Undo heading change");
/// The stat fix's result: its Undo.
pub const STAT_CHANGE_UNDO: UndoStep = UndoStep::words("Undo stat change");

/// A broken manifest's recovery choice, locked while the draft holds it. Replacing a manifest
/// that is there says what it keeps and replaces, in its help line (M8).
pub fn recovery_choice(path: &str, exists: bool, lock: Option<Sentence>) -> Choice<LibraryPress> {
    let choice = if exists {
        Choice::named(
            crate::choice!("Replace with a basic {}", path),
            LibraryPress::Repair,
        )
        .help(manifest_replace_help(path))
    } else {
        Choice::new(
            MessageChoice::Choice("Write the manifest again"),
            LibraryPress::Repair,
        )
    };
    match lock {
        Some(reason) => choice.blocked(reason),
        None => choice,
    }
}

/// What replacing a manifest keeps and replaces (`content_workspace`'s words, checked).
pub fn manifest_replace_help(path: &str) -> Sentence {
    crate::sentence!(
        "This keeps the package name and its links. It replaces the other contents of {}, including its description. The entries stay unchanged.",
        path
    )
}

/// What a duplicate repair choice leaves each encounter that uses the entry with, as its help
/// line (M8): the shared form (`world::duplicate_consequence`, M0178).
fn duplicate_consequence(users: &[String], remaining: &str, keeps: bool) -> Sentence {
    crate::world::duplicate_consequence(crate::world::KeptBy::Encounters(users), remaining, keeps)
}

/// The open note's repair choices. The draft lock can change without a change
/// to the catalogue, so it is applied only when the choices are shown.
struct RepairChoice {
    words: design::outcome::ChoiceWords,
    press: LibraryPress,
    help: Option<Sentence>,
}

impl Loaded {
    pub fn duplicate_notice(
        &self,
        at: usize,
        lock: Option<Sentence>,
    ) -> Option<Notice<LibraryPress>> {
        let mut cached = self
            .repairs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let choices = match &*cached {
            Some((open, choices)) if *open == at => choices,
            _ => &cached.insert((at, self.repair_choices(at)?)).1,
        };
        let mut notice = Notice::warning(design::outcome::Fault::cause(
            &crate::world::DuplicateIdentity(crate::world::IdentityNoun::Entry),
        ));
        for repair in choices {
            let mut choice = Choice::named(repair.words.clone(), repair.press.clone());
            if let Some(reason) = &lock {
                choice = choice.blocked(reason.clone());
            }
            if let Some(help) = &repair.help {
                choice = choice.help(help.clone());
            }
            notice = notice.choice(choice);
        }
        Some(notice)
    }

    fn repair_choices(&self, at: usize) -> Option<Vec<RepairChoice>> {
        let mut files = self.duplicates(at);
        if files.is_empty() {
            return None;
        }
        files.push(at);
        let path = |at: &usize| {
            let note = &self.notes[*at];
            Some(note.owner.root()?.join(&note.path))
        };
        let first = crate::content_workspace::duplicate_repair_path(files.iter().filter_map(path));
        files.sort_by_key(|at| path(at) != first);

        let entry = self.notes[at].entry.as_ref()?;
        let users: Vec<_> = self
            .notes
            .iter()
            .filter_map(|note| note.entry.as_ref())
            .filter(|other| other.kind == "encounter" && encounter_uses_entry(other, entry))
            .map(|other| other.name.clone())
            .collect();
        let filename = |at: usize| {
            Path::new(&self.notes[at].path)
                .file_name()
                .unwrap_or_default()
        };
        let mut names = std::collections::HashMap::new();
        for &at in &files {
            *names.entry(filename(at)).or_insert(0usize) += 1;
        }
        let in_folder = |at: usize| {
            let name = filename(at);
            let shown = name.to_string_lossy();
            if names[name] > 1 {
                format!("{shown} in {}/", self.notes[at].owner.folder())
            } else {
                shown.into_owned()
            }
        };
        let mut choices = Vec::new();
        for (position, &at) in files.iter().enumerate() {
            let Ok(copy) = self.duplicate_entry(at) else {
                continue;
            };
            // Every choice has at least one other file.
            let remaining = if position == 0 { files[1] } else { files[0] };
            choices.push(RepairChoice {
                words: crate::world::separate_choice(
                    crate::world::IdentityNoun::Entry,
                    &in_folder(at),
                ),
                press: LibraryPress::SeparateEntry(copy),
                help: (!users.is_empty())
                    .then(|| duplicate_consequence(&users, &in_folder(remaining), position == 0)),
            });
        }

        let Some(mut folders) = self.duplicate_folders() else {
            return Some(choices);
        };
        for (position, &at) in files.iter().enumerate() {
            let owner = &self.notes[at].owner;
            let Some(copies) = owner
                .root()
                .and_then(|root| folders.remove(root))
                .filter(|copies| copies.len() > 1)
            else {
                continue;
            };
            let users = self.outside_encounters(&copies);
            let remaining = files
                .iter()
                .map(|&other| &self.notes[other].owner)
                .find(|other| other.key() != owner.key());
            choices.push(RepairChoice {
                words: crate::choice!(
                    "Make all {} files in {}/ separate entries",
                    copies.len(),
                    owner.folder()
                ),
                press: LibraryPress::SeparateEntries(copies.into()),
                help: remaining.filter(|_| !users.is_empty()).map(|remaining| {
                    duplicate_consequence(
                        &users,
                        &format!("the files in {}/", remaining.folder()),
                        position == 0,
                    )
                }),
            });
        }
        Some(choices)
    }

    /// Index the batch once. An outside encounter checks its requirements and
    /// roster once, however many notes are in the folder.
    fn outside_encounters(&self, copies: &[DuplicateEntry]) -> Vec<String> {
        use std::collections::HashSet;
        let mut batch = HashSet::new();
        let mut ids = HashSet::new();
        let mut npcs = HashSet::new();
        for copy in copies {
            let at = copy.row.at;
            batch.insert(at);
            if let Some(entry) = &self.notes[at].entry {
                ids.insert(entry.id);
                npcs.extend(npc_slot(entry));
            }
        }
        let mut seen = HashSet::new();
        self.notes
            .iter()
            .enumerate()
            .filter(|(at, _)| !batch.contains(at))
            .filter_map(|(_, note)| note.entry.as_ref())
            .filter(|entry| {
                entry.kind == "encounter"
                    && encounter_uses(entry, |id| ids.contains(&id), |slot| npcs.contains(&slot))
                    && seen.insert(&entry.name)
            })
            .map(|entry| entry.name.clone())
            .collect()
    }
}

/// The page's last error (`Library::error`, the New entry form's `new_error`): the app's own
/// words, a checked sentence, or words from outside the app (the system's, the workspace's,
/// the content layer's), which only the typed footer's escape takes (ruling M17).
#[derive(Clone, Debug, PartialEq)]
pub enum PageError {
    Own(Sentence),
    Outside(String),
    /// A completed write's warning survives the reload that the write requested.
    AfterWrite(String),
    /// The app's own words, then the outside words that say why (`because`).
    Because {
        own: Sentence,
        cause: String,
        words: String,
    },
}

impl From<String> for PageError {
    fn from(words: String) -> Self {
        Self::Outside(words)
    }
}

impl PageError {
    pub fn after_write(words: &str) -> Self {
        Self::AfterWrite(words.to_owned())
    }

    /// Registering a package can also write its choice in the campaign.
    pub fn package_warnings(package: Option<&str>, campaign: Option<&str>) -> Option<Self> {
        match (package, campaign) {
            (None, None) => None,
            (Some(words), None) => Some(Self::after_write(words)),
            (None, Some(words)) => Some(Self::AfterWrite(format!("Campaign.md: {words}"))),
            (Some(first), Some(next)) => {
                Some(Self::AfterWrite(format!("{first} Campaign.md: {next}")))
            }
        }
    }

    /// The app's own words `own`, then the outside words `cause`.
    pub fn because(own: &Sentence, cause: String) -> Self {
        Self::Because {
            words: format!("{own} {cause}"),
            own: own.clone(),
            cause,
        }
    }

    /// Its words, for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn words(&self) -> &str {
        match self {
            Self::Own(words) => words.as_str(),
            Self::Outside(words) | Self::AfterWrite(words) | Self::Because { words, .. } => words,
        }
    }
}

/// Why `Undo package choice` wrote nothing: the campaign's choices changed since (note §4).
pub static CHOICES_CHANGED: Sentence = crate::sentence!(
    "Campaign choices changed. Keep them and edit the package choices in Campaign."
);
/// Why `Undo unregister` wrote nothing: its folder holds another package now.
pub static FOLDER_HOLDS_ANOTHER_PACKAGE: Sentence =
    crate::sentence!("That folder now holds a different package.");
/// Why loading stopped before it finished.
pub static LOADING_STOPPED: Sentence =
    crate::sentence!("Library loading stopped. Reload to retry.");
/// Why a new entry made in a package is not chosen for the open campaign (its cause follows).
pub static ENTRY_NOT_CHOSEN: Sentence =
    crate::sentence!("Entry created. Splat could not use it in this campaign.");
/// Why a save's search for its moved file stopped: one folder has two files with its ID.
pub static SEVERAL_FILES_KEEP_ONE: Sentence =
    crate::sentence!("Several files have this entry’s ID. Keep one file, then try again.");
/// Why a save's search for its moved file stopped: two folders have a file with its ID.
pub static SEVERAL_FILES_CHOOSE_ONE: Sentence =
    crate::sentence!("Several files have this entry’s ID. Choose one in Library.");
/// Why a new entry was not made: its name.
pub static NAME_WITHOUT_SEPARATORS: Sentence =
    crate::sentence!("Use a name without path separators or line breaks.");

/// A fault of the Library page, as its typed footer states it.
pub enum LibraryFault<'a> {
    /// The app's own words, checked.
    Own(&'a Sentence),
    /// Words from outside the app: the system's or the workspace's.
    Error(&'a str),
    /// The app's own words, then the outside words that say why.
    Because(&'a Sentence, &'a str),
    /// A repair draft's fault (the content layer's words, a YAML fault), or Save's refusal
    /// before the write, in the tone its diagnosis gives (a deleted manifest is a warning).
    Repair(&'a str, Tone),
    /// The disk's failure of the last Save of this draft (the system's words).
    NotSaved(&'a str),
    /// The link Campaign sent the DM here to fix: its line and the content layer's words for it,
    /// in the form of the broken-link lines beside it (`Line 21: …`).
    Link { line: usize, words: &'a str },
    /// The app's own warning, checked (a file changed on disk, a copied package folder).
    Warning(&'a Sentence),
    /// A file that cannot be read: what is wrong and its recovery (World's `FileFault` words),
    /// and whether a draft of it waits (`Your draft is safe here until you choose.`).
    Unread(&'a FileFault, bool),
}

impl<'a> From<&'a PageError> for LibraryFault<'a> {
    fn from(error: &'a PageError) -> Self {
        match error {
            PageError::Own(words) => Self::Own(words),
            PageError::Outside(words) => Self::Error(words),
            PageError::AfterWrite(words) => Self::Repair(words, Tone::Warning),
            PageError::Because { own, cause, .. } => Self::Because(own, cause),
        }
    }
}

impl design::outcome::Fault for LibraryFault<'_> {
    fn severity(&self) -> design::outcome::Severity {
        use design::outcome::Severity;
        match self {
            Self::Repair(_, Tone::Warning) | Self::Link { .. } | Self::Warning(_) => {
                Severity::NeedsFixing
            }
            Self::Repair(..) | Self::Unread(..) => Severity::CannotRead,
            // An act's write or read did not work: the error tone, as the legacy line had.
            Self::Own(_) | Self::Error(_) | Self::Because(..) | Self::NotSaved(_) => {
                Severity::NotSaved
            }
        }
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "the page’s error carries the system’s or the workspace’s words (ruling M17)"
    )]
    fn cause(&self) -> Sentence {
        match self {
            Self::Own(words) | Self::Warning(words) => (*words).clone(),
            // World's words for a read fault and its recovery, which the Library shows too.
            Self::Unread(fault, draft) => Sentence::outside(if *draft {
                format!(
                    "{} Your draft is safe here until you choose. {}",
                    fault_here(fault),
                    fault.recovery_with_try_again()
                )
            } else {
                format!("{} {}", fault_here(fault), fault.recovery_with_try_again())
            })
            .unwrap_or(crate::sentence!("Splat cannot read this file.")),
            Self::Because(own, cause) => match Sentence::outside(*cause) {
                Some(cause) => (*own).clone().then(cause),
                None => (*own).clone(),
            },
            // `Error:` leads, as before; the words after it keep their spelling (a path).
            Self::Error(words) => Sentence::outside_after(crate::lead!("Error:"), *words)
                .unwrap_or(crate::sentence!("Something went wrong.")),
            Self::Repair(words, _) => {
                Sentence::outside(*words).unwrap_or(crate::sentence!("This file needs fixing."))
            }
            Self::NotSaved(words) => {
                Sentence::outside(*words).unwrap_or(crate::sentence!("The draft was not saved."))
            }
            Self::Link { line, words } => {
                let fix = crate::sentence!(
                    "Replace the link on this line with another creature, or remove its row."
                );
                match Sentence::outside(format!("Line {line}: {words}")) {
                    Some(words) => words.then(fix),
                    None => fix,
                }
            }
        }
    }
}

/// The page's errors as typed footer faults: a form's own error first, then the page's.
pub fn page_faults(messages: &mut Messages<'_, LibraryPress>, errors: &[Option<&PageError>]) {
    for error in errors.iter().flatten() {
        messages.outcome(FaultMessage::new(&LibraryFault::from(*error)));
    }
}

/// A copied package's registration: its result's Undo.
pub const PACKAGE_REGISTRATION_UNDO: UndoStep = UndoStep::words("Undo package registration");
/// `Use the copy in encounters`: its result's Undo.
pub const SOURCE_CHANGE_UNDO: UndoStep = UndoStep::words("Undo source change");
/// `Use whole package now` on a package About page: its result's Undo.
pub const PACKAGE_CHOICE_UNDO: UndoStep = UndoStep::words("Undo package choice");
/// A link update after a rename: its result's Undo.
pub const LINK_UPDATE_UNDO: UndoStep = UndoStep::words("Undo link update");
/// Why an act waits for a campaign entry's draft, as a typed lock: `DraftBlocks`' own words.
pub static DRAFT_BLOCKS_IN_CAMPAIGN: Sentence =
    crate::sentence!("Save or discard to copy, add an entry, change packages or switch campaign.");
/// Why an act waits for a package entry's draft, as a typed lock: `DraftBlocks`' own words.
pub static DRAFT_BLOCKS_IN_PACKAGE: Sentence =
    crate::sentence!("Save or discard to copy, add an entry or change packages.");

/// Why the page's other actions wait while the open entry's file changed on disk.
pub static CHANGED_FILE_FIRST: design::outcome::Sentence =
    splat::sentence!("Choose what to do with the changed file first.");
pub use crate::file_act::UNDO_WAITS_FOR_DRAFT;

/// Where an entry can go: ONE policy for `Copy to…` (into a package or any campaign: the copy
/// dialog lists them all) and `New entry` (into a package or the open campaign). Each action's
/// availability and its words come from here, so the two cannot disagree about why they wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Places {
    pub packages: bool,
    pub campaigns: bool,
    open_campaign: bool,
}

impl Places {
    pub fn of(campaigns: &Campaigns) -> Self {
        Self {
            packages: !campaigns.modules().is_empty(),
            campaigns: !campaigns.all().is_empty(),
            open_campaign: campaigns.active_campaign().is_some(),
        }
    }

    /// Why `Copy to…` waits: no package and no campaign to copy into.
    pub fn copy(self) -> Option<design::outcome::Sentence> {
        (!self.packages && !self.campaigns)
            .then(|| splat::sentence!("Add a campaign or a package to copy entries into."))
    }

    /// Why `New entry` waits: no package and no open campaign to make it in.
    pub fn create(self) -> Option<design::outcome::Sentence> {
        if self.packages || self.open_campaign {
            None
        } else if self.campaigns {
            Some(splat::sentence!(
                "Open a campaign or add a package to create entries."
            ))
        } else {
            Some(splat::sentence!(
                "Add a campaign or a package to create entries."
            ))
        }
    }
}

/// The reader's kind line keeps its kind, class, level and source. A spell's level part
/// names its school too, as the books print it (`spell`: the list's part and the reader's).
pub fn reader_subtitle(
    owner: &Owner,
    listed: &str,
    class_level: Option<String>,
    spell: Option<(String, String)>,
) -> String {
    match class_level {
        Some(level) => format!("Class feature · {level} · {}", owner.source()),
        None => rule_kind(listed, spell, *owner == Owner::Builtin),
    }
}

/// A rule's subtitle in the entry reader, shared by Library and Lookup.
pub fn rule_kind(listed: &str, spell: Option<(String, String)>, builtin: bool) -> String {
    let listed = match spell {
        Some((list, reader)) => listed
            .split(" · ")
            .map(|part| if part == list { reader.as_str() } else { part })
            .collect::<Vec<_>>()
            .join(" · "),
        None => listed.to_owned(),
    };
    if builtin {
        let listed = listed
            .strip_suffix(&format!(" · {BUILTIN_SHORT}"))
            .unwrap_or(&listed);
        format!("{listed} · {BUILTIN_NAME}")
    } else {
        listed
    }
}

/// A spell's level part of the list line (`Level 1`, `Cantrip`), and the reader's form of it with
/// the spell's school (`Level 1 Evocation`, `Evocation Cantrip`), from its `splat_spell`
/// fields. `None` without a school.
pub fn spell_kind(spell: &serde_yaml_ng::Value) -> Option<(String, String)> {
    use serde_yaml_ng::Value;
    let school = spell.get("school")?.as_str()?.trim();
    let mut letters = school.chars();
    let school = format!("{}{}", letters.next()?.to_uppercase(), letters.as_str());
    Some(match spell.get("level").and_then(Value::as_u64)? {
        0 => ("Cantrip".to_owned(), format!("{school} Cantrip")),
        level => (format!("Level {level}"), format!("Level {level} {school}")),
    })
}

/// The reader's kind line from its list line. The owner line names the package, so the kind line
/// does not. Where two packages share that name, the list adds the folder, and only the folder
/// stays: `Creature · CR 1 · ashen-marches/`.
pub fn reader_kind_line(owner: &Owner, listed: &str) -> String {
    let Owner::Package(module) = owner else {
        return listed.to_owned();
    };
    let name = format!(" · {}", module.name);
    let folder = format!(" · {}/", owner.folder());
    match listed.strip_suffix(&format!("{name}{folder}")) {
        Some(head) => format!("{head}{folder}"),
        None => listed.strip_suffix(&name).unwrap_or(listed).to_owned(),
    }
}

/// The scope's name, as its menu says it.
pub fn scope_name(campaigns: &Campaigns, scope: Scope) -> String {
    match scope {
        Scope::Uses => "Available here".to_owned(),
        Scope::All => "All sources".to_owned(),
        Scope::Builtin => BUILTIN_NAME.to_owned(),
        Scope::Package(id) => campaigns
            .module_positions()
            .get(&id)
            .map(|&at| &campaigns.modules()[at])
            .map_or_else(|| "A package".to_owned(), |m| m.name.clone()),
        Scope::Campaign => "Campaign only".to_owned(),
    }
}

/// The action after an empty search or filter that keeps the words in the widest scope.
pub const SEARCH_EVERYTHING: &str = "Search all sources";

/// What the catalogue shows. The default is what the active campaign can use.
#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub enum Scope {
    #[default]
    Uses,
    All,
    Builtin,
    Package(Uuid),
    Campaign,
}

/// Count direct choices separately from entries included through other choices.
pub fn chosen_count(chosen: usize, needed: usize, total: usize, whole: bool) -> String {
    if whole {
        return "Whole package, including future additions".into();
    }
    let mut count = design::outcome::chosen_count(chosen, total, "entries");
    if needed > 0 {
        count.push_str(&format!(
            " · {} required",
            design::count(needed, "entry", "entries")
        ));
    }
    count
}

/// How many entries leave Splat's lists when a package is unregistered. The manifest is not one.
pub fn unregister_count(notes: &[Note], package: Uuid) -> usize {
    notes
        .iter()
        .filter(|n| {
            n.owner.is_package(package)
                && !n.is_manifest()
                && n.entry.as_ref().is_none_or(|e| e.kind != "reference")
        })
        .count()
}

#[derive(Clone)]
pub struct Note {
    pub path: String,
    /// The file's text, with its revision (layout PR 9b-C): set when the note loads, saves or
    /// follows the disk, so an open draft's compare with it is two revisions on a quiet frame.
    pub text: crate::design::memo::Revised<SharedText>,
    pub entry: Option<Entry>,
    pub error: Option<String>,
    /// Why the file could not be read at all, from the system error's kind. Such a note has no
    /// text, so it offers no source editing or repair until a read succeeds.
    pub fault: Option<FileFault>,
    /// The package's manifest was deleted: this note stands in for it. Its entries still
    /// read, so it is a fault to fix (a warning), not a file that cannot be read.
    pub manifest_gone: bool,
    pub owner: Owner,
}
impl Note {
    /// A readable entry at its parsed path, with the source its owner supplied.
    pub fn from_entry(entry: Entry, text: impl Into<SharedText>, owner: Owner) -> Self {
        Self {
            path: entry.path.clone(),
            text: crate::design::memo::Revised::new(text.into()),
            entry: Some(entry),
            error: None,
            fault: None,
            manifest_gone: false,
            owner,
        }
    }

    pub fn is_manifest(&self) -> bool {
        // A readable note is a manifest only by its kind; the file name and the kind line are
        // guesses for a note that cannot be read.
        matches!(self.owner, Owner::Package(_))
            && match &self.entry {
                Some(entry) => entry.kind == "package",
                None => {
                    matches!(self.path.as_str(), "Package.md" | "Module.md")
                        || self.text.lines().any(|line| line == "splat_kind: package")
                }
            }
    }

    /// The About row's words. `flagged` is true when the header counts a problem in this file,
    /// such as a first heading that differs from the name. The mark has the fault's tone: a
    /// manifest that cannot be read is an error, and a deleted one or another problem is a warning.
    pub fn about_label(&self, flagged: bool) -> String {
        let name = match &self.owner {
            Owner::Package(module) => &module.name,
            _ => self.name(),
        };
        let deleted = self.error.as_deref() == Some(crate::content_workspace::DELETED_MANIFEST);
        let mark = if self.error.is_some() && !deleted {
            Some(icons::ERROR)
        } else if deleted || flagged {
            Some(icons::WARN)
        } else {
            None
        };
        format!(
            "{}About {name}",
            mark.map_or_else(String::new, |mark| format!("{mark} "))
        )
    }

    pub fn unreadable_kind(&self) -> Section {
        if self.is_manifest() {
            return Section::PackageDetails;
        }
        let declared = self
            .text
            .lines()
            .find_map(|line| line.strip_prefix("splat_kind: "))
            .map(|kind| Section::for_kind(kind.trim().trim_matches(['\'', '"'])))
            .unwrap_or(Section::Unreadable);
        if ![Section::Other, Section::Unreadable].contains(&declared) {
            return declared;
        }
        self.text
            .lines()
            .find_map(|line| {
                let kind = line.strip_prefix("splat_")?.split_once(':')?.0;
                let section = Section::for_kind(kind);
                (![Section::Other, Section::Unreadable].contains(&section)).then_some(section)
            })
            .unwrap_or(Section::Unreadable)
    }
    pub fn name(&self) -> &str {
        if self.error.as_deref() == Some(crate::content_workspace::DELETED_MANIFEST)
            && let Owner::Package(module) = &self.owner
        {
            return &module.name;
        }
        self.entry.as_ref().map_or(&self.path, |e| &e.name)
    }
    pub fn section(&self) -> Section {
        self.entry
            .as_ref()
            .map_or(Section::Unreadable, Section::for_entry)
    }
    /// How the row matches, as `matching::with_other` ranks it, or None if it does not. Plain
    /// words match the name (in any order, or with a typo), path or section, or a creature's
    /// facts. `habitat:forest` and the other fact terms match creatures only. A creature's name
    /// ranks in the one creature order (M3, `Typed::creature`), as Lookup and the encounter
    /// search rank it; every other kind keeps its word tiers.
    pub fn search_rank(
        &self,
        section: Section,
        query: &Query,
        typed: &Typed,
        facets: Option<&Facets>,
    ) -> Option<Rank> {
        let words = query.words.as_str();
        if words.is_empty() && !query.names_facts() {
            return (section == Section::All || self.section() == section)
                .then_some(Rank::typed(0));
        }
        if !query.accepts_facts(facets) {
            return None;
        }
        if words.is_empty() {
            return Some(Rank::typed(0));
        }
        let other = index::searched_path(&self.path).contains(words)
            || self.section().label().to_lowercase().contains(words)
            || facets.is_some_and(|facets| query.words_in(self.name(), facets));
        let name = self.name().to_lowercase();
        let name = if self.entry.as_ref().is_some_and(|e| e.kind == "creature") {
            typed.creature(&name, crate::matching::words(&name))
        } else {
            typed.name(&name)
        };
        with_other(name, other)
    }
}
#[derive(Default)]
pub struct DuplicateIndex {
    ids: std::collections::HashMap<Uuid, Vec<usize>>,
    pub keys: std::collections::HashMap<String, Vec<usize>>,
    /// Each path's notes (two owners can each have a note at one path).
    paths: std::collections::HashMap<String, Vec<usize>>,
}

/// `at` among the notes of `key` in `map` (sorted), after the notes there now go to `also`.
fn list_note<K: std::hash::Hash + Eq>(
    map: &mut std::collections::HashMap<K, Vec<usize>>,
    key: K,
    at: usize,
    also: &mut Vec<usize>,
) {
    let notes = map.entry(key).or_default();
    also.extend(notes.iter().copied());
    if let Err(place) = notes.binary_search(&at) {
        notes.insert(place, at);
    }
}

/// `at` out of the notes of `key` in `map`; the notes left there go to `also`.
fn unlist_note<K, Q>(
    map: &mut std::collections::HashMap<K, Vec<usize>>,
    key: &Q,
    at: usize,
    also: &mut Vec<usize>,
) where
    K: std::borrow::Borrow<Q> + std::hash::Hash + Eq,
    Q: std::hash::Hash + Eq + ?Sized,
{
    if let Some(notes) = map.get_mut(key) {
        if let Ok(place) = notes.binary_search(&at) {
            notes.remove(place);
        }
        also.extend(notes.iter().copied());
        if notes.is_empty() {
            map.remove(key);
        }
    }
}

/// Note `note` (number `at`) in the duplicate index: its id, key and path. The notes already
/// there go to `also`.
fn list_all(maps: &mut DuplicateIndex, note: &Note, at: usize, also: &mut Vec<usize>) {
    if let Some(entry) = &note.entry {
        list_note(&mut maps.ids, entry.id, at, also);
        if let Some(key) = &entry.key {
            list_note(&mut maps.keys, key.clone(), at, also);
        }
    }
    let mut same_path = Vec::new();
    list_note(&mut maps.paths, note.path.clone(), at, &mut same_path);
}

/// Note `note` (number `at`) out of the duplicate index. The notes left with its id or key go
/// to `also`.
fn unlist_all(maps: &mut DuplicateIndex, note: &Note, at: usize, also: &mut Vec<usize>) {
    if let Some(entry) = &note.entry {
        unlist_note(&mut maps.ids, &entry.id, at, also);
        if let Some(key) = &entry.key {
            unlist_note(&mut maps.keys, key.as_str(), at, also);
        }
    }
    let mut same_path = Vec::new();
    unlist_note(&mut maps.paths, note.path.as_str(), at, &mut same_path);
}

/// An entry as other entries name it: its id, and its key when it has one.
pub type EntryRef = (Uuid, Option<String>);

/// The entries that need one entry, by name, as `Loaded` keeps them: a lookup hands out the
/// kept names (an `Arc`), never a copy. Only `new` makes one, from names just found, so every
/// copy of names is counted in tests.
#[derive(Clone, Default)]
pub struct DependentNames(std::sync::Arc<[String]>);

impl DependentNames {
    pub fn new(names: Vec<String>) -> Self {
        #[cfg(any(test, feature = "test-support"))]
        DEPENDENT_NAMES.with(|copied| copied.set(copied.get() + names.len()));
        Self(names.into())
    }
}

impl std::ops::Deref for DependentNames {
    type Target = [String];
    fn deref(&self) -> &[String] {
        &self.0
    }
}

/// How one note uses another entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum UseKind {
    /// It needs the entry (`splat_requires` and the other reference fields).
    Requires,
    /// Its body links to the entry (`[[Name]]`).
    Link,
    /// It is a copy of the entry (`splat_origin`).
    Origin,
}

/// What a note may point at: an entry's id or key, or a link's words in lower case.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum UseTarget {
    Id(Uuid),
    Key(String),
    Link(String),
}

/// The names that can make a rename ambiguous and the editable files
/// that may need a rewrite. Keep both with the Library's reverse links.
#[derive(Hash, Eq, PartialEq)]
enum RenameKey {
    Name(String),
    Link(String),
}

fn rename_keys(note: &Note) -> impl Iterator<Item = RenameKey> + '_ {
    let names = note
        .entry
        .iter()
        .flat_map(|entry| rename_names(&entry.name, &note.path))
        .map(|name| RenameKey::Name(name.to_ascii_lowercase()));
    let links = note
        .owner
        .root()
        .into_iter()
        .flat_map(|_| crate::link_rename::targets(&note.text))
        .map(RenameKey::Link);
    names.chain(links)
}

/// What uses each entry, kept with the notes ([`Loaded::users`]): each note's uses (its
/// reference fields, the links in its body and its `splat_origin`) by what they point at, and the
/// notes that do not parse, which may use any entry. Made once at the load; [`Loaded::apply`]
/// moves one note's uses at a time, so a change costs its own uses, never a read of every note.
#[derive(Default)]
pub struct UsersIndex {
    body_links: std::collections::HashMap<String, std::collections::HashSet<usize>>,
    rename: std::collections::HashMap<RenameKey, std::collections::BTreeSet<usize>>,
    /// Only roots represented by loaded files take part in a rename.
    roots: std::collections::BTreeMap<PathBuf, usize>,
    by: std::collections::HashMap<UseTarget, std::collections::HashSet<(usize, UseKind)>>,
    unread: std::collections::BTreeSet<usize>,
}

/// The uses of note `note`, each once.
fn uses_of(note: &Note) -> Vec<(UseTarget, UseKind)> {
    let Some(entry) = &note.entry else {
        return Vec::new();
    };
    let mut uses = Vec::new();
    let reference = |reference: content::Reference| match reference {
        content::Reference::Id(id) => UseTarget::Id(id),
        content::Reference::Key(key) => UseTarget::Key(key),
    };
    // Unknown requirements make the note `unread` (`UsersIndex::list`): it may use anything.
    if let content::Requirements::Known(references) = content::required_references(entry) {
        uses.extend(
            references
                .into_iter()
                .map(|r| (reference(r), UseKind::Requires)),
        );
    }
    uses.extend(
        crate::world::links_in(&note.text)
            .into_iter()
            .map(|link| (UseTarget::Link(link), UseKind::Link)),
    );
    if let Some(world) = entry.fields.get("splat_world") {
        // A picker link can also be written as a bare name. A copied list can hold ids.
        for target in content::uses::world_references(world)
            .filter(|value| value.is_string())
            .flat_map(content::uses::world_targets)
        {
            use content::uses::UseTarget as Field;
            let target = match target {
                Field::Id(id) => UseTarget::Id(id),
                Field::Key(key) => UseTarget::Key(key),
                Field::Name(name) => UseTarget::Link(name),
                Field::Anything => continue,
            };
            uses.push((target, UseKind::Link));
        }
    }
    if let Some(origin) = entry.fields.get("splat_origin") {
        if let Some(id) = origin
            .get("id")
            .and_then(|id| id.as_str())
            .and_then(|id| id.parse().ok())
        {
            uses.push((UseTarget::Id(id), UseKind::Origin));
        }
        if let Some(key) = origin.get("key").and_then(|key| key.as_str()) {
            uses.push((UseTarget::Key(key.to_owned()), UseKind::Origin));
        }
    }
    uses.sort_unstable();
    uses.dedup();
    uses
}

// A link can resolve as either an exact id or key, or a name without its .md suffix.
fn body_targets(note: &Note) -> std::collections::HashSet<String> {
    use content::links::LinkText;
    let mut targets = std::collections::HashSet::new();
    if note.owner.editable()
        && !note.is_manifest()
        && let Some(entry) = &note.entry
    {
        for target in crate::lookup::ContentIndex::body_links(&entry.body) {
            let link = LinkText::of(&target);
            targets.extend(link.lower());
            if let Some(exact) = link.exact() {
                targets.insert(exact.to_string());
            }
        }
    }
    targets
}

impl UsersIndex {
    fn new(notes: &[Note]) -> Self {
        let mut index = Self::default();
        for (at, note) in notes.iter().enumerate() {
            index.list(note, at);
        }
        index
    }

    /// Note `note`, number `at`, joins the index.
    fn list(&mut self, note: &Note, at: usize) {
        if let Some(root) = note.owner.root() {
            *self.roots.entry(root.to_owned()).or_default() += 1;
        }
        for key in rename_keys(note) {
            self.rename.entry(key).or_default().insert(at);
        }
        // A note that does not parse, or whose requirements cannot be read, may use anything.
        if note.entry.as_ref().is_none_or(|entry| {
            matches!(
                content::required_references(entry),
                content::Requirements::Unknown(_)
            )
        }) {
            self.unread.insert(at);
        }
        for target in body_targets(note) {
            self.body_links.entry(target).or_default().insert(at);
        }
        for (target, kind) in uses_of(note) {
            self.by.entry(target).or_default().insert((at, kind));
        }
    }

    /// Note `note`, number `at`, leaves the index.
    fn unlist(&mut self, note: &Note, at: usize) {
        if let Some(root) = note.owner.root()
            && let Some(count) = self.roots.get_mut(root)
        {
            *count -= 1;
            if *count == 0 {
                self.roots.remove(root);
            }
        }
        for key in rename_keys(note) {
            if let Some(notes) = self.rename.get_mut(&key) {
                notes.remove(&at);
                if notes.is_empty() {
                    self.rename.remove(&key);
                }
            }
        }
        self.unread.remove(&at);
        for target in body_targets(note) {
            if let Some(sources) = self.body_links.get_mut(&target) {
                sources.remove(&at);
                if sources.is_empty() {
                    self.body_links.remove(&target);
                }
            }
        }
        for (target, kind) in uses_of(note) {
            if let Some(users) = self.by.get_mut(&target) {
                users.remove(&(at, kind));
                if users.is_empty() {
                    self.by.remove(&target);
                }
            }
        }
    }
}

/// What uses one entry, by kind: the names of the notes that need it, link to it and were
/// copied from it, and the files Splat could not read (they may use it too).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EntryUsers {
    pub requires: Vec<String>,
    pub links: Vec<String>,
    pub copies: Vec<String>,
    pub unread: Vec<String>,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many times the notes were read to count a rename's links.
    pub static RENAME_LINK_SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many times the notes were read to find the entries that need one entry.
    pub static DEPENDENT_SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many dependent names were copied into a new `DependentNames`.
    pub static DEPENDENT_NAMES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[path = "problems.rs"]
mod problems;
use problems::BrokenLinks;
pub use problems::{IssueLines, IssueLinks, IssuePages, IssueRows};

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    // Notes examined for diagnostics, subtitles and the header's link counts.
    pub(super) static VALIDATED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub static SUBTITLED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(super) static LINKS_CHECKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// A quiet frame makes no new header rows.
    pub static ISSUE_ROWS_MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A file row of the issues menu, as its press keeps it: the rows it was drawn from and
/// its note. [`Loaded::issue_note`] reads it only while those rows stand, so a press on a row
/// whose links a later change fixed (or a load moved) does nothing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct IssueLink {
    rows: crate::design::memo::Revision,
    note: NoteAt,
}

/// A problem the Library header counts, and the file it belongs to.
#[derive(Clone)]
pub struct Diagnostic {
    pub file: FileId,
    /// The file (with its owner when another owner has the same path) and the problem.
    pub text: String,
    /// The reader's line-specific correction, when the original text is a parser diagnostic.
    pub correction: Option<String>,
}

/// Marks a checked entry whose path another owner shares, so its problems go back to its own note.
const SHARED_PATH_TAG: &str = "\u{0}note:";

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static CHOICE_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The Library's notes, which every reader reads as a slice (`Deref`) and no reader can change:
/// after a load, [`Loaded::apply`] is the one way they change, so every part kept with them (the
/// list's index, the facets, the duplicates) follows each change.
#[derive(Default)]
pub struct Notes(Vec<Note>);

impl std::ops::Deref for Notes {
    type Target = [Note];
    fn deref(&self) -> &[Note] {
        &self.0
    }
}

impl<'a> IntoIterator for &'a Notes {
    type Item = &'a Note;
    type IntoIter = std::slice::Iter<'a, Note>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl From<Vec<Note>> for Notes {
    fn from(notes: Vec<Note>) -> Self {
        Self(notes)
    }
}

impl Notes {
    /// Tests only: the notes, to set a fixture up. Call [`Loaded::fixture_changed`] after, so
    /// what was worked out from the old notes is worked out again.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture_mut(&mut self) -> &mut Vec<Note> {
        &mut self.0
    }
}

/// A change of the Library's notes after a load: what [`Loaded::apply`] takes.
pub enum NoteChange {
    /// Note `at` is now this note: an edit, a move, a new identity, or the file's own words
    /// again after a change outside Splat.
    Edit(usize, Note),
    /// A new note: it takes the place after the last.
    Add(Note),
    /// Note `at` leaves the notes. The last note takes its number, so this starts a new layout.
    Remove(usize),
}

/// What a note's move, found on disk, asks of the page ([`Loaded::move_note`]).
#[must_use]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Moved {
    /// A move inside one owner to a path no other note has: the notes followed it.
    Followed,
    /// A move to another owner, or onto another note's path: that note's file may be gone and
    /// the scopes change, so the notes are loaded again.
    LoadAgain,
}

/// One layout of the notes: which note has which number. A load and each Remove (which moves
/// the last note's number) start a new one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Layout(crate::design::memo::Revision);

impl Default for Layout {
    fn default() -> Self {
        Self(crate::design::memo::Revised::new(()).revision())
    }
}

/// A note's number in one layout of the notes: what a holder keeps (the open note). Only that
/// layout reads it ([`Loaded::at`]), so a number that a Remove moved is never read as another
/// note's; [`Applied::follow`] carries it across the change.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct NoteAt {
    at: usize,
    layout: Layout,
}

impl NoteAt {
    /// The layout this number is of.
    pub fn layout(self) -> Layout {
        self.layout
    }
}

/// What [`Loaded::apply`] did: the changed note's number (None for a removed note), and the
/// numbers it moved.
pub struct Applied {
    note: Option<usize>,
    /// Each moved number, in order: where it went (None: the note left).
    moves: Vec<(usize, Option<usize>)>,
    from: Layout,
    to: Layout,
}

impl Applied {
    /// The changed note, where it is now (None: it left).
    pub fn note(&self) -> Option<usize> {
        self.note
    }

    /// `note` (of the layout before the change) in the layout after it: None when its note
    /// left, or when it was of another layout.
    pub fn follow(&self, note: NoteAt) -> Option<NoteAt> {
        if note.layout != self.from {
            return None;
        }
        let mut at = note.at;
        for &(from, to) in &self.moves {
            if at == from {
                at = to?;
            }
        }
        Some(NoteAt {
            at,
            layout: self.to,
        })
    }
}

#[derive(Default)]
struct Subtitles {
    lines: Vec<String>,
    /// Only built-ins need a source mark when an editable entry shares their name.
    builtin: std::collections::HashMap<String, Vec<usize>>,
    other: std::collections::HashMap<String, usize>,
    campaign: std::collections::HashMap<String, std::collections::HashSet<usize>>,
    /// The closest named subsection for a repeated imported heading.
    context: std::collections::HashMap<usize, String>,
}

#[derive(Default)]
pub struct Loaded {
    pub notes: Notes,
    /// Which note has which number now ([`NoteAt`]).
    layout: Layout,
    pub owners: Vec<Owner>,
    /// Problems that kept content from loading. The notes cannot show these again.
    /// Each keyed by its package or campaign id, so two packages with one name count twice.
    load_errors: Vec<(FileId, String)>,
    /// The problems the header counts ([`Loaded::diagnostics`]), and the files they are of.
    /// `refresh_diagnostics` makes both at once.
    diagnostics: IssueLines,
    problems_ready: bool,
    problem_files: std::collections::HashSet<FileId>,
    /// Files the header counts that have no message of their own: each file of a duplicate
    /// identity or key, whose row says `Same entry in two files`. The check names one side only.
    duplicate_files: std::collections::HashSet<FileId>,
    /// Files whose every counted problem is a link to an entry that cannot be found. Their row
    /// says `N broken links` once, with no second `Needs fixing` mark.
    pub link_faults_only: std::collections::HashSet<FileId>,
    /// A counted file cannot be read, so the header count has the error tone.
    pub unreadable_counted: bool,
    /// Paths that more than one note has, such as `Rules/Watch.md` in two packages, with the
    /// owner name of each note there. Rows that name one of these files name its owner too.
    /// [`Loaded::apply`] keeps it.
    shared_paths: std::sync::OnceLock<std::collections::HashMap<String, Vec<String>>>,
    /// What the active campaign can use: its selections and what they require.
    pub uses: Option<std::collections::HashSet<Uuid>>,
    /// The entries the DM chose for the active campaign, without the entries those choices
    /// need. Counts that say `chosen` count only these (round 26 FC2, FD4).
    pub chosen: Option<std::collections::HashSet<Uuid>>,
    pub whole: crate::content_workspace::WholePackages,
    subtitles: std::sync::OnceLock<Subtitles>,
    pub counts: std::sync::OnceLock<Vec<(Section, usize)>>,
    duplicate_ids: std::sync::OnceLock<std::collections::HashSet<Uuid>>,
    duplicates: std::sync::OnceLock<DuplicateIndex>,
    repairs: std::sync::Mutex<Option<(usize, Vec<RepairChoice>)>>,
    /// What uses each entry (`users_of`): made at the load, kept by [`Loaded::apply`].
    users: std::sync::OnceLock<UsersIndex>,
    /// Each note's creature facts, for search and the creature filter.
    facets: std::sync::OnceLock<Vec<Option<Facets>>>,
    /// The list's index of these notes (`index::LibraryIndex`): made at its first read, and
    /// kept by [`Loaded::apply`].
    index: std::sync::OnceLock<index::LibraryIndex>,
    /// Link counts by note, plus the notes edited since the header was drawn.
    broken_links: std::sync::Mutex<BrokenLinks>,
    /// How many links a rename's offer would change, for its old and new names. A reload (a new
    /// `Loaded`) or an edited note ([`Loaded::apply`]) counts them again.
    rename_links: std::sync::Mutex<Option<((String, String), usize)>>,
    /// The entries that need an entry (by its id and key), by name: Remove's result and a
    /// deleted draft's warning show them in every frame. A reload (a new `Loaded`) or an edited
    /// note ([`Loaded::apply`]) finds them again.
    pub dependents: std::sync::Mutex<std::collections::HashMap<EntryRef, DependentNames>>,
    /// Creatures' Spellcasting resolved through these notes, cleared with the other caches.
    pub spells: spells::SpellCache,
}
impl Loaded {
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture(notes: Vec<Note>) -> Self {
        Self {
            notes: notes.into(),
            ..Self::default()
        }
    }

    /// The list's index of these notes: a search, a filter, a count and a frame read it, not
    /// the notes. Made once for these notes at their first read; [`Loaded::apply`] makes it
    /// follow each change.
    pub fn index(&self) -> &index::LibraryIndex {
        self.index.get_or_init(|| index::LibraryIndex::new(self))
    }

    pub fn facets(&self) -> &[Option<Facets>] {
        self.facets.get_or_init(|| {
            self.notes
                .iter()
                .map(|note| note.entry.as_ref().and_then(Facets::of))
                .collect()
        })
    }

    /// The listed entries whose rows say `broken link`, as (note position, broken link count):
    /// campaign and package entries, not manifests. Scanning every body is the work the cache
    /// keeps out of each frame, the header menu included.
    pub fn broken_link_notes(
        &self,
        index: &std::sync::Arc<crate::lookup::ContentIndex>,
    ) -> Vec<(usize, usize)> {
        self.issue_rows(Some(index)).links.notes()
    }

    /// The note of an issues-menu row, while the rows it was drawn from are the rows for
    /// `index` now.
    pub fn issue_note(
        &self,
        link: IssueLink,
        index: Option<&std::sync::Arc<crate::lookup::ContentIndex>>,
    ) -> Option<usize> {
        (self.issue_rows(index).links.made == link.rows)
            .then(|| self.at(link.note))
            .flatten()
    }

    /// The count and the write use the same editable candidates, including a
    /// link in front matter or in the readable text of a broken entry.
    fn linking_notes(&self, old: &str) -> impl Iterator<Item = (&Path, &Note)> {
        self.users()
            .rename
            .get(&RenameKey::Link(old.trim().to_lowercase()))
            .into_iter()
            .flatten()
            .filter_map(|&at| {
                let note = &self.notes[at];
                Some((note.owner.root()?, note))
            })
    }

    /// Only the candidate files go to the worker. Folder checks and link
    /// parsing run there. The caller alone can commit the answer.
    pub fn check_links(
        &self,
        offer: LinkOffer,
        ctx: &StateContext,
    ) -> std::sync::mpsc::Receiver<Option<crate::link_rename::PlannedEdits>> {
        let files = self
            .linking_notes(&offer.old)
            .map(|(root, note)| crate::link_rename::Linking {
                root: root.to_path_buf(),
                path: note.path.clone(),
                text: note.text.to_string(),
            })
            .collect();
        let roots: Vec<_> = self.users().roots.keys().cloned().collect();
        ctx.background(move || {
            let rule = crate::link_rename::by_name(&offer.old, &offer.new);
            let plan = crate::link_rename::LinkEdits::plan(
                files,
                Vec::new(),
                crate::link_rename::Renames {
                    link: &rule,
                    markdown: None,
                },
            );
            roots
                .iter()
                .all(|root| offer.unambiguous_in(root))
                .then_some(plan)
        })
    }

    /// True while a rename's offer still holds: its entry still has the new name, and the old and
    /// new names name no other entry or file.
    pub fn offer_holds(&self, offer: &LinkOffer) -> bool {
        self.duplicate_index()
            .ids
            .get(&offer.owner)
            .into_iter()
            .flatten()
            .copied()
            .find(|&at| self.notes[at].owner.root() == Some(offer.source.root.as_path()))
            .is_some_and(|at| {
                let note = &self.notes[at];
                note.path == offer.source.path
                    && note.text.as_str() == offer.source.text
                    && note
                        .entry
                        .as_ref()
                        .is_some_and(|entry| entry.name == offer.new)
                    && self.can_rename_links(at, &offer.old, &offer.new)
            })
    }

    /// How many links in the notes name `old`, for the offer to change them to `new`. Counted
    /// once per pair of names until a change ([`Loaded::apply`]) or a reload.
    pub fn rename_link_count(&self, old: &str, new: &str) -> usize {
        let mut cache = self
            .rename_links
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(((known_old, known_new), count)) = cache.as_ref()
            && known_old == old
            && known_new == new
        {
            return *count;
        }
        #[cfg(any(test, feature = "test-support"))]
        RENAME_LINK_SCANS.with(|scans| scans.set(scans.get() + 1));
        let rule = crate::link_rename::by_name(old, new);
        let count = crate::link_rename::LinkEdits::count(
            self.linking_notes(old)
                .map(|(_, note)| (note.path.as_str(), note.text.as_str())),
            crate::link_rename::Renames {
                link: &rule,
                markdown: None,
            },
        );
        *cache = Some(((old.to_owned(), new.to_owned()), count));
        count
    }

    pub fn can_rename_links(&self, selected: usize, old: &str, new: &str) -> bool {
        ![old, new].iter().any(|name| {
            self.users()
                .rename
                .get(&RenameKey::Name(name.to_ascii_lowercase()))
                .is_some_and(|notes| notes.len() > 1 || !notes.contains(&selected))
        })
    }

    pub fn duplicate_entry(&self, at: usize) -> Result<DuplicateEntry, String> {
        let note = &self.notes[at];
        Ok(DuplicateEntry {
            row: self.note_at(at),
            revision: note.text.revision(),
            copy: DuplicateCopy::library(note)?,
            original: (*note.text).clone(),
        })
    }

    /// A folder repair is available only when every duplicate forms a pair
    /// across the same two roots.
    fn duplicate_folders(&self) -> Option<std::collections::HashMap<&Path, Vec<DuplicateEntry>>> {
        let mut roots = std::collections::HashSet::new();
        let mut folders = std::collections::HashMap::<_, Vec<_>>::new();
        for (at, note) in self.notes.iter().enumerate() {
            if note
                .entry
                .as_ref()
                .is_none_or(|entry| entry.kind == "package")
            {
                continue;
            }
            let duplicates = self.duplicates(at);
            if duplicates.is_empty() {
                continue;
            }
            if duplicates.len() != 1 {
                return None;
            }
            let pair = &self.notes[duplicates[0]];
            let (here, there) = (note.owner.root()?, pair.owner.root()?);
            roots.extend([here, there]);
            if here == there || roots.len() > 2 {
                return None;
            }
            folders
                .entry(here)
                .or_default()
                .push(self.duplicate_entry(at).ok()?);
        }
        Some(folders)
    }
    pub fn duplicate_ids(&self) -> &std::collections::HashSet<Uuid> {
        self.duplicate_ids.get_or_init(|| {
            self.notes
                .iter()
                .enumerate()
                .filter(|(at, _)| !self.duplicates(*at).is_empty())
                .filter_map(|(_, note)| note.entry.as_ref().map(|entry| entry.id))
                .collect()
        })
    }
    pub fn dependents(&self, note: &Note) -> DependentNames {
        let Some(id) = crate::content_workspace::note_id(&note.text) else {
            return DependentNames::default();
        };
        let known = (id, note.entry.as_ref().and_then(|entry| entry.key.clone()));
        let mut cache = self
            .dependents
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(names) = cache.get(&known) {
            return names.clone();
        }
        #[cfg(any(test, feature = "test-support"))]
        DEPENDENT_SCANS.with(|scans| scans.set(scans.get() + 1));
        let names = DependentNames::new(
            self.notes
                .iter()
                .filter_map(|other| {
                    let entry = other.entry.as_ref()?;
                    (entry.id != id
                        && required_or_unknown(entry, |refs| {
                            refs.contains(&content::Reference::Id(id))
                                || note
                                    .entry
                                    .as_ref()
                                    .and_then(|entry| entry.key.as_ref())
                                    .is_some_and(|key| {
                                        refs.contains(&content::Reference::Key(key.clone()))
                                    })
                        }))
                    .then(|| entry.name.clone())
                })
                .collect(),
        );
        cache.insert(known, names.clone());
        names
    }
    /// How many loaded files have the entry `id` at `path` (one for each owner that has the path,
    /// by the path index: a lookup, not a scan of the notes). Two or more are files a link by id
    /// and path cannot choose between.
    pub fn files_of(&self, id: Uuid, path: &str) -> usize {
        self.duplicate_index().paths.get(path).map_or(0, |notes| {
            notes
                .iter()
                .filter(|&&at| {
                    self.notes[at]
                        .entry
                        .as_ref()
                        .is_some_and(|entry| entry.id == id)
                })
                .count()
        })
    }

    /// The note that is the file `path` of `owner`, by the path index: a lookup, not a scan of
    /// the notes (two owners can each have a note at one path).
    pub fn file(&self, owner: OwnerKey, path: &str) -> Option<usize> {
        self.duplicate_index()
            .paths
            .get(path)?
            .iter()
            .copied()
            .find(|&at| self.notes[at].owner.key() == owner)
    }

    /// A valid manifest carries its own package's id. A duplicate in
    /// another folder must never supply this package's display name.
    pub fn package_name(&self, package: Uuid) -> Option<&str> {
        self.duplicate_index()
            .ids
            .get(&package)?
            .iter()
            .find_map(|&at| {
                let note = &self.notes[at];
                let entry = note.entry.as_ref()?;
                (note.owner.is_package(package) && note.error.is_none() && entry.kind == "package")
                    .then_some(entry.name.as_str())
            })
    }

    /// A moved file can only be followed by ID while one note has that ID.
    pub fn only_entry(&self, id: Uuid) -> Option<usize> {
        match self.duplicate_index().ids.get(&id)?.as_slice() {
            [at] => Some(*at),
            _ => None,
        }
    }

    /// The index of what uses each entry.
    fn users(&self) -> &UsersIndex {
        self.users.get_or_init(|| UsersIndex::new(&self.notes.0))
    }

    /// Look up the exact creature id. A link by name or an origin is not a roster slot.
    pub fn roster_using(
        &self,
        id: Uuid,
        changing: &std::collections::HashSet<&Path>,
    ) -> Option<&str> {
        self.users()
            .by
            .get(&UseTarget::Id(id))?
            .iter()
            .find_map(|&(at, kind)| {
                let note = &self.notes[at];
                if kind != UseKind::Requires
                    || !matches!(note.owner, Owner::Campaign(_))
                    || changing.contains(note.owner.root()?.join(&note.path).as_path())
                {
                    return None;
                }
                let entry = note.entry.as_ref()?;
                let (field, rows) = match entry.kind.as_str() {
                    "encounter" => ("splat_encounter", "roster"),
                    "encounter_group" => ("splat_encounter_group", "members"),
                    _ => return None,
                };
                let rows = entry.fields.get(field)?.get(rows)?.as_sequence()?;
                rows.iter()
                    .filter_map(|row| {
                        row.get("creature")?
                            .get("id")?
                            .as_str()?
                            .parse::<Uuid>()
                            .ok()
                    })
                    .any(|creature| creature == id)
                    .then_some(note.path.as_str())
            })
    }

    /// What uses note `at`'s entry, from the index: its id, its key, and a link to its name,
    /// its file name or its path. A note that does not parse is named in `unread`.
    pub fn users_of(&self, at: usize) -> EntryUsers {
        let note = &self.notes[at];
        let Some(entry) = &note.entry else {
            return EntryUsers::default();
        };
        let mut targets = vec![
            UseTarget::Id(entry.id),
            UseTarget::Link(entry.id.to_string()),
        ];
        targets.extend(entry.key.clone().map(UseTarget::Key));
        targets.extend(
            content::links::names_of(entry)
                .into_iter()
                .map(UseTarget::Link),
        );
        let index = self.users();
        let mut found: Vec<(usize, UseKind)> = targets
            .iter()
            .filter_map(|target| index.by.get(target))
            .flatten()
            .copied()
            .filter(|&(user, _)| user != at)
            .collect();
        found.sort_unstable_by_key(|&(user, kind)| (kind, user));
        found.dedup();
        let names = |kind: UseKind| {
            found
                .iter()
                .filter(|&&(_, of)| of == kind)
                .map(|&(user, _)| self.notes[user].name().to_owned())
                .collect::<Vec<_>>()
        };
        EntryUsers {
            requires: names(UseKind::Requires),
            links: names(UseKind::Link),
            copies: names(UseKind::Origin),
            unread: index
                .unread
                .iter()
                .filter(|&&user| user != at)
                .map(|&user| self.notes[user].path.clone())
                .collect(),
        }
    }

    fn duplicate_index(&self) -> &DuplicateIndex {
        self.duplicates.get_or_init(|| {
            let mut index = DuplicateIndex::default();
            for (at, note) in self.notes.iter().enumerate() {
                if let Some(entry) = &note.entry {
                    index.ids.entry(entry.id).or_default().push(at);
                    if let Some(key) = &entry.key {
                        index.keys.entry(key.clone()).or_default().push(at);
                    }
                }
                index.paths.entry(note.path.clone()).or_default().push(at);
            }
            index
        })
    }
    /// Why Save would refuse this parse of note `index`'s draft, without writing anything. Save
    /// asks this before it writes, and a repair draft shows the same reason as its notice. It
    /// reads the identity index, which [`Loaded::apply`] keeps.
    pub fn draft_refusal(&self, index: usize, draft: &Result<Entry, String>) -> Option<String> {
        let entry = match draft {
            Ok(entry) => entry,
            Err(error) => return Some(error.clone()),
        };
        let note = &self.notes[index];
        if let Some(old) = &note.entry {
            if entry.id != old.id || entry.kind != old.kind {
                return Some("Keep this entry’s UUID and kind unchanged.".into());
            }
            if matches!(note.owner, Owner::Campaign(_)) && entry.key != old.key {
                return Some("Keep the entry’s UUID, kind and key unchanged.".into());
            }
            if old.kind == "package"
                && entry.fields.get("splat_namespace") != old.fields.get("splat_namespace")
            {
                return Some("Keep the package namespace unchanged.".into());
            }
        }
        let lookup = self.duplicate_index();
        let other = |at: &Vec<usize>| at.iter().any(|&at| at != index);
        let id_taken = note.entry.as_ref().is_none_or(|old| old.id != entry.id)
            && lookup.ids.get(&entry.id).is_some_and(other);
        let key_taken = entry.key.as_ref().is_some_and(|key| {
            note.entry
                .as_ref()
                .is_none_or(|old| old.key.as_ref() != Some(key))
                && lookup.keys.get(key).is_some_and(other)
        });
        (id_taken || key_taken).then(|| "Another entry already uses this UUID or key.".into())
    }
    pub fn duplicates(&self, index: usize) -> Vec<usize> {
        let Some(target) = self.notes[index].entry.as_ref() else {
            return Vec::new();
        };
        let lookup = self.duplicate_index();
        let mut matches: Vec<_> = lookup
            .ids
            .get(&target.id)
            .into_iter()
            .flatten()
            .chain(
                target
                    .key
                    .as_ref()
                    .and_then(|key| lookup.keys.get(key))
                    .into_iter()
                    .flatten(),
            )
            .copied()
            .filter(|&at| at != index)
            .collect();
        // The original scan returns each matching note once, in Library order.
        matches.sort_unstable();
        matches.dedup();
        matches
    }
    /// Paths that more than one note has, each with the owner names there. Built once per change
    /// of the notes.
    fn shared_paths(&self) -> &std::collections::HashMap<String, Vec<String>> {
        self.shared_paths.get_or_init(|| {
            let mut owners: std::collections::HashMap<String, Vec<String>> =
                std::collections::HashMap::new();
            for note in &self.notes {
                owners
                    .entry(note.path.clone())
                    .or_default()
                    .push(note.owner.source().to_owned());
            }
            owners.retain(|_, names| names.len() > 1);
            owners
        })
    }

    /// The note's file as a menu row names it: its path, after its owner when another owner has
    /// the same path (`Ashen Marches · Rules/Watch.md`). When that other owner has the same name
    /// too, the row names the folder (`Ashen Marches · ashen-copy/Rules/Watch.md`).
    pub fn file_label(&self, note: &Note) -> String {
        let source = note.owner.source();
        match self.shared_paths().get(&note.path) {
            None => note.path.clone(),
            Some(names) if names.iter().filter(|name| *name == source).count() > 1 => {
                format!("{source} · {}/{}", note.owner.folder(), note.path)
            }
            Some(_) => format!("{source} · {}", note.path),
        }
    }

    pub fn file_key(note: &Note) -> FileId {
        (note.owner.key(), note.path.clone())
    }

    fn note_problem(&self, note: &Note, message: &str) -> Diagnostic {
        Diagnostic {
            file: Self::file_key(note),
            text: format!("{}: {message}", self.file_label(note)),
            correction: None,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn diagnostic_texts(&self) -> Vec<&str> {
        self.diagnostics.iter().map(String::as_str).collect()
    }

    /// True when the header counts a problem in this note's file.
    pub fn has_problem(&self, note: &Note) -> bool {
        self.problem_files.contains(&Self::file_key(note))
    }

    /// The problems the header counts.
    pub fn diagnostics(&self) -> impl Iterator<Item = &Diagnostic> {
        self.diagnostics.entries()
    }

    /// How many files the header counts: each file once, by owner and path, for a problem, a
    /// broken link, a duplicate identity or more than one.
    /// `extra` is a file the loaded notes do not know is faulty yet: an open draft's file that
    /// stopped reading.
    pub fn files_to_fix(&self, broken: &[(usize, usize)], extra: Option<&FileId>) -> usize {
        self.diagnostics
            .entries()
            .map(|d| (d.file.0, d.file.1.as_str()))
            .chain(broken.iter().map(|&(at, _)| {
                let note = &self.notes[at];
                (note.owner.key(), note.path.as_str())
            }))
            .chain(
                self.duplicate_files
                    .iter()
                    .map(|(owner, path)| (*owner, path.as_str())),
            )
            .chain(extra.map(|(owner, path)| (*owner, path.as_str())))
            .collect::<std::collections::HashSet<_>>()
            .len()
    }

    /// Whether the DM chose this entry for the active campaign, not only needed it. With no
    /// campaign open, nothing is chosen.
    pub fn chose(&self, note: &Note) -> bool {
        #[cfg(any(test, feature = "test-support"))]
        CHOICE_READS.set(CHOICE_READS.get() + 1);
        self.chosen
            .as_ref()
            .zip(note.entry.as_ref())
            .is_some_and(|(chosen, entry)| chosen.contains(&entry.id))
    }

    pub fn in_scope(&self, note: &Note, scope: Scope) -> bool {
        if note.is_manifest() {
            return false;
        }
        match scope {
            Scope::All => true,
            Scope::Uses => match &self.uses {
                None => true,
                Some(uses) => {
                    matches!(note.owner, Owner::Campaign(_))
                        || note
                            .entry
                            .as_ref()
                            .is_some_and(|entry| self.duplicate_ids().contains(&entry.id))
                        || note.entry.as_ref().is_some_and(|e| uses.contains(&e.id))
                }
            },
            Scope::Builtin => note.owner == Owner::Builtin,
            Scope::Package(id) => note.owner.is_package(id),
            Scope::Campaign => matches!(note.owner, Owner::Campaign(_)),
        }
    }

    fn matching_entries<'a>(
        &'a self,
        reference: &'a content::Reference,
    ) -> impl Iterator<Item = usize> + 'a {
        self.notes.iter().enumerate().filter_map(move |(i, note)| {
            let entry = note.entry.as_ref()?;
            let matches = match reference {
                content::Reference::Id(id) => entry.id == *id,
                content::Reference::Key(key) => entry.key.as_ref() == Some(key),
            };
            matches.then_some(i)
        })
    }

    fn resolve_reference(&self, reference: &content::Reference) -> Option<usize> {
        let mut matches = self.matching_entries(reference);
        let first = matches.next()?;
        matches.next().is_none().then_some(first)
    }

    pub fn resolve_spell(&self, reference: &content::Reference) -> Option<usize> {
        view::unique_spell(self, self.matching_entries(reference))
            .ok()
            .map(|(at, _)| at)
    }

    pub fn subtitles(&self) -> &Vec<String> {
        &self.subtitles.get_or_init(|| self.make_subtitles()).lines
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn count(&self, section: Section) -> usize {
        self.counts
            .get_or_init(|| {
                Section::GROUPS
                    .iter()
                    .flat_map(|(_, sections)| sections.iter())
                    .map(|&section| {
                        (
                            section,
                            self.notes
                                .iter()
                                .filter(|n| section == Section::All || n.section() == section)
                                .count(),
                        )
                    })
                    .collect()
            })
            .iter()
            .find(|(s, _)| *s == section)
            .map_or(0, |(_, n)| *n)
    }
    /// Applies one change to the notes, and makes every part kept with the notes follow it: the
    /// list's index (only the changed notes are read and split into words), the facets, the
    /// duplicates, shared paths, problems, subtitles and link sources. Structural changes
    /// can move rows or change how other entries resolve, and rebuild the affected indexes.
    pub fn apply(&mut self, change: NoteChange) -> Applied {
        if self.index.get().is_some() {
            // The index's Uses scope reads the duplicates.
            let _ = self.duplicate_index();
        }
        let from = self.layout;
        let mut moves = Vec::new();
        let mut edited = None;
        let note = match change {
            NoteChange::Edit(at, note) => {
                let old = std::mem::replace(&mut self.notes.0[at], note);
                edited = self
                    .can_follow_problems(&old, at)
                    .then(|| (at, old.name().to_lowercase()));
                self.followed(at, Some(old));
                Some(at)
            }
            NoteChange::Add(note) => {
                self.notes.0.push(note);
                self.followed(self.notes.len() - 1, None);
                Some(self.notes.len() - 1)
            }
            NoteChange::Remove(at) => {
                let last = self.notes.len() - 1;
                self.remove_note(at);
                moves.push((at, None));
                if at != last {
                    moves.push((last, Some(at)));
                }
                self.layout = Layout::default();
                None
            }
        };
        self.drop_asked();
        if let Some((at, old_name)) = edited {
            self.recheck(at);
            self.patch_subtitles(at, old_name);
            self.broken_links
                .get_mut()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .dirty
                .insert(at);
        } else {
            self.refresh_diagnostics();
        }
        Applied {
            note,
            moves,
            from,
            to: self.layout,
        }
    }

    /// Note `at` of this layout, to keep: [`Loaded::at`] reads it while the layout lasts.
    pub fn note_at(&self, at: usize) -> NoteAt {
        NoteAt {
            at,
            layout: self.layout,
        }
    }

    /// The number of a kept note, when it is of this layout.
    pub fn at(&self, note: NoteAt) -> Option<usize> {
        (note.layout == self.layout && note.at < self.notes.len()).then_some(note.at)
    }

    /// Note `at` was `old` (None: it is new): the duplicates, facets, shared paths and the
    /// list's index follow it.
    fn followed(&mut self, at: usize, old: Option<Note>) {
        let also = self.patch_maps(at, old.as_ref());
        if let Some(users) = self.users.get_mut() {
            if let Some(old) = &old {
                users.unlist(old, at);
            }
            users.list(&self.notes.0[at], at);
        }
        let facets = self.notes[at].entry.as_ref().and_then(Facets::of);
        let old_facets = match self.facets.get_mut() {
            Some(kept) if at < kept.len() => std::mem::replace(&mut kept[at], facets),
            Some(kept) => {
                kept.push(facets);
                None
            }
            None => None,
        };
        let mut ids: Vec<Uuid> = old
            .iter()
            .filter_map(|old| old.entry.as_ref())
            .map(|e| e.id)
            .collect();
        ids.extend(
            std::iter::once(&at)
                .chain(&also)
                .filter_map(|&note| self.notes[note].entry.as_ref().map(|e| e.id)),
        );
        self.patch_duplicate_ids(ids);
        let mut paths: Vec<String> = old.iter().map(|old| old.path.clone()).collect();
        paths.push(self.notes[at].path.clone());
        self.patch_shared_paths(paths);
        if let Some(mut index) = self.index.take() {
            index.apply(
                self,
                at,
                old.as_ref().map(|old| (old, old_facets.as_ref())),
                &also,
            );
            let _ = self.index.set(index);
        }
    }

    /// Note `at` leaves; the last note takes its number. The duplicates, facets, shared paths
    /// and the list's index follow: only the moved note and the notes that shared an id or a
    /// key with the one that left are read.
    fn remove_note(&mut self, at: usize) {
        let last = self.notes.len() - 1;
        if let Some(users) = self.users.get_mut() {
            users.unlist(&self.notes.0[at], at);
            if at != last {
                users.unlist(&self.notes.0[last], last);
                users.list(&self.notes.0[last], at);
            }
        }
        let mut also = Vec::new();
        if let Some(maps) = self.duplicates.get_mut() {
            unlist_all(maps, &self.notes.0[at], at, &mut also);
            if at != last {
                let mut moved = Vec::new();
                unlist_all(maps, &self.notes.0[last], last, &mut moved);
                list_all(maps, &self.notes.0[last], at, &mut moved);
            }
        }
        // Whose duplicate state can change: the note that left, the note that moves, and each
        // note that shared an id or a key with the one that left. Read before the move, so a note
        // that moves into the place that left is not lost.
        let ids: Vec<Uuid> = also
            .iter()
            .chain([&at, &last])
            .filter_map(|&note| self.notes.0[note].entry.as_ref().map(|e| e.id))
            .collect();
        let removed = self.notes.0.swap_remove(at);
        let removed_facets = self.facets.get_mut().and_then(|kept| kept.swap_remove(at));
        // The places the list's index looks at again: the notes that shared an id or a key with
        // the one that left, by their numbers now (the moved note's place is the index's own).
        for note in &mut also {
            if *note == last {
                *note = at;
            }
        }
        also.sort_unstable();
        also.dedup();
        also.retain(|&other| other < self.notes.len() && (other != at || at == last));
        self.patch_duplicate_ids(ids);
        self.patch_shared_paths(vec![removed.path.clone()]);
        if let Some(mut index) = self.index.take() {
            index.remove(self, at, last, (&removed, removed_facets.as_ref()), &also);
            let _ = self.index.set(index);
        }
    }

    /// Note `at`'s id, key and path in the duplicate index, from `old`'s (None: a new note) to
    /// its own now. Gives the other notes with the old or the new id or key: their duplicate
    /// state can change with it.
    fn patch_maps(&mut self, at: usize, old: Option<&Note>) -> Vec<usize> {
        let Some(maps) = self.duplicates.get_mut() else {
            return Vec::new();
        };
        let mut also = Vec::new();
        if let Some(old) = old {
            unlist_all(maps, old, at, &mut also);
        }
        list_all(maps, &self.notes.0[at], at, &mut also);
        also.sort_unstable();
        also.dedup();
        also.retain(|&other| other != at);
        also
    }

    /// The duplicate ids (when worked out), looked at again for `ids`: the ids of the changed
    /// notes and of the notes that share an id or a key with them.
    fn patch_duplicate_ids(&mut self, mut ids: Vec<Uuid>) {
        if self.duplicate_ids.get().is_none() {
            return;
        }
        ids.sort_unstable();
        ids.dedup();
        let lookup = self.duplicate_index();
        let answers: Vec<(Uuid, bool)> = ids
            .into_iter()
            .map(|id| {
                let held = lookup.ids.get(&id).is_some_and(|notes| {
                    notes.iter().any(|&note| !self.duplicates(note).is_empty())
                });
                (id, held)
            })
            .collect();
        let set = self.duplicate_ids.get_mut().expect("worked out");
        for (id, held) in answers {
            if held {
                set.insert(id);
            } else {
                set.remove(&id);
            }
        }
    }

    /// The shared paths (when worked out), looked at again for `paths`: the old and new path of
    /// each change.
    fn patch_shared_paths(&mut self, paths: Vec<String>) {
        if self.shared_paths.get().is_none() {
            return;
        }
        let Some(maps) = self.duplicates.get() else {
            self.shared_paths.take();
            return;
        };
        let owners: Vec<(String, Vec<String>)> = paths
            .into_iter()
            .map(|path| {
                let names = maps.paths.get(&path).map_or_else(Vec::new, |notes| {
                    notes
                        .iter()
                        .map(|&note| self.notes[note].owner.source().to_owned())
                        .collect()
                });
                (path, names)
            })
            .collect();
        let shared = self.shared_paths.get_mut().expect("worked out");
        for (path, names) in owners {
            if names.len() > 1 {
                shared.insert(path, names);
            } else {
                shared.remove(&path);
            }
        }
    }

    /// Note `at` is now at `path` of `owner`, as a search by its id found it. The notes follow a
    /// move inside one owner to a free path; any other move asks for a load again.
    pub fn move_note(&mut self, at: usize, owner: Owner, path: String) -> Moved {
        let taken = self
            .duplicate_index()
            .paths
            .get(&path)
            .is_some_and(|notes| {
                notes
                    .iter()
                    .any(|&other| other != at && self.notes[other].owner == owner)
            });
        let moved = if taken || owner != self.notes[at].owner {
            Moved::LoadAgain
        } else {
            Moved::Followed
        };
        self.edit(at, |note| {
            note.path = path;
            note.owner = owner;
        });
        moved
    }

    /// Note `at` changed by `change`, through [`Loaded::apply`].
    pub fn edit(&mut self, at: usize, change: impl FnOnce(&mut Note)) {
        let mut note = self.notes[at].clone();
        change(&mut note);
        self.apply(NoteChange::Edit(at, note));
    }

    /// Package `id` is now called `name`: each of its notes names it so. The list's index does
    /// not read an owner's name; the shared paths and the subtitles name it, so they are worked
    /// out again.
    pub fn rename_package(&mut self, id: Uuid, name: &str) {
        for note in &mut self.notes.0 {
            if let Owner::Package(owner) = &mut note.owner
                && owner.id == id
            {
                owner.name = name.to_owned();
            }
        }
        self.shared_paths.take();
        self.drop_asked();
        self.refresh_diagnostics();
    }

    /// Drops what is worked out the first time a page asks: the next ask works it out again.
    fn drop_asked(&mut self) {
        self.repairs = Default::default();
        *self
            .rename_links
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        self.dependents
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        self.spells.clear();
        self.counts.take();
    }

    /// Tests only: the notes were changed through [`Notes::fixture_mut`]; everything worked out
    /// from them is worked out again.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture_changed(&mut self) {
        self.drop_asked();
        self.broken_links = Default::default();
        self.problems_ready = false;
        self.users.take();
        self.subtitles.take();
        self.duplicate_ids.take();
        self.duplicates.take();
        self.facets.take();
        self.shared_paths.take();
        self.index.take();
    }
    fn patch_subtitles(&mut self, at: usize, old: String) {
        let Some(mut kept) = self.subtitles.take() else {
            return;
        };
        let new = self.notes[at].name().to_lowercase();
        if old != new {
            if let Some(count) = kept.other.get_mut(&old) {
                *count -= 1;
                if *count == 0 {
                    kept.other.remove(&old);
                }
            }
            *kept.other.entry(new.clone()).or_default() += 1;
            if matches!(self.notes[at].owner, Owner::Campaign(_)) {
                if let Some(peers) = kept.campaign.get_mut(&old) {
                    peers.remove(&at);
                    if peers.len() == 1 {
                        let peer = *peers.iter().next().expect("remaining campaign entry");
                        kept.lines[peer] = self.subtitle(peer, &kept);
                    } else if peers.is_empty() {
                        kept.campaign.remove(&old);
                    }
                }
                let peers = kept.campaign.entry(new.clone()).or_default();
                peers.insert(at);
                if peers.len() == 2 {
                    let peer = *peers
                        .iter()
                        .find(|&&other| other != at)
                        .expect("first campaign entry");
                    kept.lines[peer] = self.subtitle(peer, &kept);
                }
            }
            for name in [old, new] {
                for &peer in kept.builtin.get(&name).into_iter().flatten() {
                    kept.lines[peer] = self.subtitle(peer, &kept);
                }
            }
        }
        kept.lines[at] = self.subtitle(at, &kept);
        let _ = self.subtitles.set(kept);
    }

    fn subtitle(&self, at: usize, kept: &Subtitles) -> String {
        let note = &self.notes[at];
        #[cfg(any(test, feature = "test-support"))]
        SUBTITLED.set(SUBTITLED.get() + 1);
        let source = match &note.owner {
            Owner::Builtin => {
                BuiltinName::of(kept.other.contains_key(&note.name().to_lowercase())).source()
            }
            Owner::Package(module) => Some(module.name.as_str()),
            Owner::Campaign(_) => Some("Campaign"),
        };
        let line = note.entry.as_ref().map_or_else(
            || {
                // A file the system will not read names its short cause, as World's
                // row does. Its owner line in the reader keeps `Cannot be read`. A file
                // that cannot be read is an error, so its mark has the error tone, as in
                // the reader and the header count.
                if let Some(fault) = &note.fault {
                    return format!("{} {}", icons::ERROR, fault.cause());
                }
                let (_, line) = crate::content_workspace::repair_problem(&note.path, &note.text);
                format!(
                    "{} {}",
                    icons::ERROR,
                    line.map_or_else(
                        || "Cannot be read".to_owned(),
                        |line| format!("Line {line}"),
                    )
                )
            },
            presentation::subtitle,
        );
        // Round 25 AC2: each known repair cause is named on its own, after one mark,
        // so a duplicate that also has a heading fault says both.
        let mut causes = Vec::new();
        if note
            .entry
            .as_ref()
            .is_some_and(|entry| self.duplicate_ids().contains(&entry.id))
        {
            causes.push(SAME_ENTRY);
        }
        if note
            .entry
            .as_ref()
            .is_some_and(|entry| presentation::heading_fix(&note.text, entry).is_some())
        {
            causes.push(HEADING_DIFFERS);
        }
        let line = if !causes.is_empty() {
            format!("{} {} · {line}", icons::WARN, causes.join(" · "))
        } else if note.entry.as_ref().is_some_and(|entry| {
            // A table fault marks its row where the row is drawn.
            crate::roll_table::fault_count(&entry.body) == 0
        }) && !note.is_manifest()
            && !line.contains(icons::WARN)
            && self.has_problem(note)
        {
            // Every other fault the header counts in this file marks its row too.
            format!("{} {NEEDS_FIXING} · {line}", icons::WARN)
        } else {
            line
        };
        let mut subtitle = presentation::list_subtitle(&line, source);
        if matches!(note.owner, Owner::Campaign(_))
            && kept
                .campaign
                .get(&note.name().to_lowercase())
                .is_some_and(|peers| peers.len() > 1)
        {
            let folder = note
                .path
                .rsplit_once('/')
                .map_or("Main folder", |(folder, _)| folder);
            subtitle.push_str(&format!(" · {folder}/"));
        }
        if let Owner::Package(module) = &note.owner
                    && self.owners.iter().any(|owner| matches!(owner, Owner::Package(other) if other.id != module.id && other.name == module.name))
                { subtitle.push_str(&format!(" · {}/", note.owner.folder())); }
        if let Some(context) = kept.context.get(&at)
            && let Some(parent) = note
                .entry
                .as_ref()
                .and_then(|e| e.fields.conversion_heading().parent)
        {
            if parent.eq_ignore_ascii_case(note.name()) {
                subtitle.push_str(&format!(" · {context}"));
            } else {
                subtitle =
                    subtitle.replace(&format!(" · {parent}"), &format!(" · {parent} › {context}"));
            }
        }
        subtitle
    }

    pub fn build_subtitles(&self) -> Vec<String> {
        self.make_subtitles().lines
    }

    fn make_subtitles(&self) -> Subtitles {
        use std::collections::{BTreeMap, HashMap};
        use std::ops::Bound::{Excluded, Unbounded};
        let mut kept = Subtitles::default();
        let mut headings = Vec::new();
        let mut counts = HashMap::new();
        for (at, note) in self.notes.iter().enumerate() {
            let lower = note.name().to_lowercase();
            if note.owner == Owner::Builtin {
                kept.builtin.entry(lower).or_default().push(at);
            } else {
                if matches!(note.owner, Owner::Campaign(_)) {
                    kept.campaign.entry(lower.clone()).or_default().insert(at);
                }
                *kept.other.entry(lower).or_default() += 1;
            }
            let Some(entry) = &note.entry else { continue };
            let heading = entry.fields.conversion_heading();
            let Some(parent) = heading.parent else {
                continue;
            };
            *counts.entry((parent, note.name())).or_insert(0_usize) += 1;
            if let Some(start) = heading.first_line {
                headings.push((at, note.owner.key(), parent, note.name(), start));
            }
        }
        // A repeated heading takes the nearest unique heading in its source, in line order.
        // Index these once. Looking through every note for each heading is quadratic.
        let mut sections = HashMap::new();
        for &(_, owner, parent, name, start) in &headings {
            if counts[&(parent, name)] == 1 {
                sections
                    .entry((owner, parent))
                    .or_insert_with(BTreeMap::new)
                    .entry(start)
                    .or_insert(name);
            }
        }
        for (at, owner, parent, name, start) in headings {
            if counts[&(parent, name)] < 2 {
                continue;
            }
            let Some(lines) = sections.get(&(owner, parent)) else {
                continue;
            };
            let context = if parent.eq_ignore_ascii_case(name) {
                lines.range((Excluded(start), Unbounded)).next()
            } else {
                lines.range(..start).next_back()
            };
            if let Some((_, context)) = context {
                kept.context.insert(at, (*context).to_owned());
            }
        }
        kept.lines = (0..self.notes.len())
            .map(|at| self.subtitle(at, &kept))
            .collect();
        kept
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Each spell the Library's notes look up for a stat block.
    pub static SPELL_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl view::Links for Loaded {
    fn find(&self, reference: &content::Reference) -> Option<(usize, String)> {
        let index = self.resolve_reference(reference)?;
        Some((index, self.notes[index].name().to_owned()))
    }
    fn find_spell(&self, reference: &content::Reference) -> Result<(usize, String), &'static str> {
        #[cfg(any(test, feature = "test-support"))]
        SPELL_LOOKUPS.with(|count| count.set(count.get() + 1));
        view::unique_spell(self, self.matching_entries(reference))
    }
    fn spell_cache(&self) -> Option<&spells::SpellCache> {
        Some(&self.spells)
    }
    fn revision(&self) -> crate::design::memo::Revision {
        // New with the notes and at each change ([`Loaded::apply`]), with the spells they resolve.
        self.spells.revision()
    }
    fn spells_named_in(&self, text: &str) -> Vec<(usize, String)> {
        #[cfg(any(test, feature = "test-support"))]
        SPELL_LOOKUPS.with(|count| count.set(count.get() + 1));
        self.notes
            .iter()
            .enumerate()
            .filter(|(_, note)| {
                note.entry.as_ref().is_some_and(|e| e.kind == "spell")
                    && crate::lookup::names_word(text, note.name())
            })
            .map(|(index, note)| (index, note.name().to_owned()))
            .collect()
    }
    fn spell_named(&self, name: &str) -> Option<(usize, String)> {
        #[cfg(any(test, feature = "test-support"))]
        SPELL_LOOKUPS.with(|count| count.set(count.get() + 1));
        let mut named = self.notes.iter().enumerate().filter_map(|(index, note)| {
            let entry = note.entry.as_ref()?;
            (entry.kind == "spell" && note.name().eq_ignore_ascii_case(name))
                .then_some((index, entry.id))
        });
        let (index, id) = named.next()?;
        // Two owners' copies of one spell (one id) are two files the name cannot choose
        // between: the spell is not found, so no tile opens the first copy.
        if named.any(|(_, other)| other == id) {
            return None;
        }
        Some((index, self.notes[index].name().to_owned()))
    }
    fn entry(&self, index: usize) -> Option<&Entry> {
        self.notes.get(index)?.entry.as_ref()
    }
    fn is_builtin(&self, index: usize) -> bool {
        self.notes
            .get(index)
            .is_some_and(|note| note.owner == Owner::Builtin)
    }
    fn owner(&self, index: usize) -> Option<String> {
        self.notes
            .get(index)
            .map(|note| format!("{:?}", note.owner.key()))
    }
    fn has_card(&self, index: usize) -> bool {
        self.notes
            .get(index)
            .and_then(|note| note.entry.as_ref())
            .is_some_and(|entry| self.files_of(entry.id, &entry.path) == 1)
    }
}

/// Whose a copied package's registration result is: the copy (its package id) in the campaign
/// it was registered in. The store keeps one result per owner, shows it only in its campaign,
/// and keys the copy's `Use the copy in encounters` result by the same owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RegistrationOwner {
    pub package: Uuid,
    pub campaign: Option<Uuid>,
}

design::results::result_scope!(RegistrationOwner, campaign: Option<Uuid>);

/// A copied package's registration and its kept result: everything its words say and its
/// Undo needs, in its store entry. Undo takes the entry whole, so the words go with the data.
pub struct Registration {
    /// The copy the registration wrote and registered.
    pub copy: crate::content_workspace::PackageCopy,
    /// The campaign open at the registration: the result's scope.
    pub campaign: Option<Campaign>,
    /// The campaign file the registration wrote, when it chose the copy: its path, its words
    /// before and after.
    pub written: Option<(String, String, String)>,
    /// The copy's choices in that campaign as the registration left them (none when it did not
    /// choose it). A later use change differs from them.
    pub choices: Vec<crate::content_workspace::PackageSelection>,
    /// R11: the clause (`, with no entries chosen for this campaign`) says what the
    /// registration chose. It holds until the copy's use changes after it; it never comes back.
    pub clause: bool,
    /// A copied file or the source change's files changed outside Splat: Undo waits.
    pub blocked: bool,
    /// Another campaign chose the copy: its Undo would leave that campaign's choices naming
    /// identities it removes, so it waits, and names that campaign.
    pub used_by: Option<String>,
}

impl design::results::Kept for Registration {
    type Owner = RegistrationOwner;
    // A second registration of the same folder ends it (`register_copy`).
    // A reload ends it once its copy is no longer registered (`reconcile_registrations`).
    const ENDS: design::results::Ends = design::results::Ends::UNDO_WHILE_FILES_MATCH;
    fn owner(&self) -> RegistrationOwner {
        RegistrationOwner {
            package: self.copy.module.id,
            campaign: self.campaign.as_ref().map(|campaign| campaign.id),
        }
    }
}

/// What a registration's check reads besides itself, made at the event that runs it.
pub struct RegistrationCheck {
    /// Each source change's owner, and whether its Undo waits.
    pub sources: Vec<(RegistrationOwner, bool)>,
    /// Every registered package's manifest, to read a choice that names a package by its key
    /// or by a link.
    pub manifests: Vec<Entry>,
    /// Every campaign the DM has.
    pub campaigns: Vec<Campaign>,
}

impl design::results::Reconcile for Registration {
    type With = RegistrationCheck;
    /// R11's one end event, at each write or refresh event and each reload (also after an
    /// outside edit). The clause ends when the copy's choices in the campaign differ from what
    /// the registration left, or encounters use the copy. Undo waits while a copied file or a
    /// source-change file changed, or while another campaign chose the copy.
    fn reconcile(&mut self, check: &RegistrationCheck) {
        use design::results::Kept;
        let package = self.copy.module.id;
        let owner = self.owner();
        let source = check
            .sources
            .iter()
            .find(|(source, _)| *source == owner)
            .map(|(_, blocked)| *blocked);
        self.blocked = source == Some(true) || !self.copy.on_disk();
        let own = self.campaign.as_ref().map(|campaign| campaign.id);
        self.used_by = used_elsewhere(package, own, &check.campaigns, &check.manifests);
        if self.clause {
            let choices_changed = self.campaign.as_ref().is_some_and(|campaign| {
                CampaignDocument::load(campaign).is_ok_and(|document| {
                    copy_choices(&document, package, &check.manifests) != self.choices
                })
            });
            if choices_changed || source.is_some() {
                self.clause = false;
            }
        }
    }
}

impl Registration {
    /// Why Undo waits, if it does.
    pub fn lock(&self) -> Option<design::outcome::Sentence> {
        if self.blocked {
            Some(crate::content_workspace::UNDO_ENDED_REASON)
        } else {
            self.used_by.as_deref().map(used_reason)
        }
    }
}

/// A campaign file's words without the package list's tasks that name `package`: each one's
/// lines as the reader gives them (`list_formats::package_tasks`: its task line and its `Only:`
/// lines), and nothing else, so Undo keeps every other choice and every other word.
fn without_package_lines(text: &str, package: Uuid, links: &[&str]) -> String {
    let mut drop: Vec<std::ops::Range<usize>> = content::list_formats::package_tasks(text)
        .into_iter()
        .filter(|task| task_names_package(task, package, links))
        .flat_map(|task| task.lines)
        .collect();
    drop.sort_by_key(|range| range.start);
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for range in drop {
        out.push_str(&text[at..range.start]);
        at = range.end;
    }
    out.push_str(&text[at..]);
    out
}

/// True when a task of the package list names `package`: by its id after ` ^` (spaces around
/// the id do not hide it) or, with no id, by one of `links`, the names that named it.
fn task_names_package(
    task: &content::list_formats::PackageTask,
    package: Uuid,
    links: &[&str],
) -> bool {
    if task.id.is_empty() {
        links.contains(&task.name.as_str())
    } else {
        Uuid::parse_str(task.id.trim()).is_ok_and(|id| id == package)
    }
}

/// Why a registration's Undo is refused when taking the copy out of the campaign's package
/// list would change another package's choice.
pub const PACKAGE_LIST_UNSAFE: &str = "The campaign’s package list has a form Splat cannot change safely, so Undo changed nothing. Remove this package from the list by hand, then undo.";

/// Why a registration's Undo waits while another campaign chose the copy.
pub fn used_reason(campaign: &str) -> design::outcome::Sentence {
    splat::sentence!(
        "{} uses this package. Remove it from {} first, then undo.",
        campaign,
        campaign
    )
}

/// The package a choice in a campaign file names, in each form the file may give: its id, its
/// key, or a link to its manifest. The one reading of a choice for the clause's check and for
/// Undo's removal.
pub fn chosen_package(
    reference: &crate::content_workspace::EntryRef,
    manifests: &[Entry],
) -> Option<Uuid> {
    match (reference.id, &reference.key, &reference.link) {
        (Some(id), _, _) => Some(id),
        (None, Some(key), _) => manifests
            .iter()
            .find(|manifest| manifest.key.as_deref() == Some(key.as_str()))
            .map(|manifest| manifest.id),
        // The packages' manifests: a short list.
        (None, None, Some(link)) => content::formats::Readable::new(manifests)
            .resolve(link, |_| true)
            .ok(),
        (None, None, None) => None,
    }
}

/// Every registered package's manifest.
pub fn package_manifests(campaigns: &Campaigns) -> Vec<Entry> {
    campaigns
        .modules()
        .iter()
        .filter_map(|module| {
            content::read_folder(&module.path)
                .ok()?
                .entries
                .iter()
                .find(|entry| entry.kind == "package")
                .cloned()
        })
        .collect()
}

/// The first campaign other than `own` that chose `package`.
pub fn used_elsewhere(
    package: Uuid,
    own: Option<Uuid>,
    campaigns: &[Campaign],
    manifests: &[Entry],
) -> Option<String> {
    campaigns
        .iter()
        .filter(|campaign| Some(campaign.id) != own)
        .find(|campaign| {
            CampaignDocument::load(campaign)
                .is_ok_and(|document| !copy_choices(&document, package, manifests).is_empty())
        })
        .map(|campaign| campaign.name.clone())
}

/// The copy's package choices in a campaign file, in any form that names it.
pub fn copy_choices(
    document: &CampaignDocument,
    package: Uuid,
    manifests: &[Entry],
) -> Vec<crate::content_workspace::PackageSelection> {
    document
        .selections
        .iter()
        .filter(|selection| chosen_package(&selection.package, manifests) == Some(package))
        .cloned()
        .collect()
}

impl Registration {
    /// The result's words. They say what the registration did, not what the campaign uses now.
    pub fn words(&self) -> Sentence {
        let choice = match (self.clause, self.written.is_some()) {
            (false, _) => "",
            (true, true) => ", with every entry chosen for this campaign",
            (true, false) => ", with no entries chosen for this campaign",
        };
        crate::sentence!("Registered “{}”{}.", self.copy.module.name, choice)
    }

    pub fn still_registered(&self, campaigns: &Campaigns) -> bool {
        campaigns.registered_module(self.copy.module.id) == Some(&self.copy.module)
    }

    /// Only the original registration and campaign can act on the copied files.
    pub fn check_campaign(&self, campaigns: &Campaigns) -> Result<(), &'static str> {
        match &self.campaign {
            Some(campaign) => campaigns.original_campaign(campaign.id, &campaign.path),
            None if campaigns.active_id().is_none() => Ok(()),
            None => Err("The active campaign changed. Review the package choice again."),
        }?;
        self.still_registered(campaigns)
            .then_some(())
            .ok_or("The package registration changed. Check its folder again.")
    }

    /// The campaign file's part of Undo: the copy's choices leave it, every other choice and
    /// word stays. When the file still holds exactly what the registration wrote, it goes back
    /// to its words before. The write is checked against the words read here.
    pub fn campaign_undo(
        &self,
        manifests: &[Entry],
        campaigns: &Campaigns,
    ) -> Result<Option<(PathBuf, String, String, String)>, String> {
        self.check_campaign(campaigns)?;
        let Some(campaign) = &self.campaign else {
            return Ok(None);
        };
        let edit = self.campaign_edit(campaign, manifests)?;
        if edit.is_some() {
            campaigns.check_choice()?;
        }
        Ok(edit)
    }

    fn campaign_edit(
        &self,
        campaign: &Campaign,
        manifests: &[Entry],
    ) -> Result<Option<(PathBuf, String, String, String)>, String> {
        let document = CampaignDocument::load(campaign)?;
        if let Some((path, before, after)) = &self.written
            && *path == document.path
            && document.text == *after
        {
            return Ok(Some((
                campaign.path.clone(),
                path.clone(),
                after.clone(),
                before.clone(),
            )));
        }
        let keep: Vec<_> = document
            .selections
            .iter()
            .filter(|selection| {
                chosen_package(&selection.package, manifests) != Some(self.copy.module.id)
            })
            .cloned()
            .collect();
        if keep.len() == document.selections.len()
            && !document
                .text
                .contains(&format!(" ^{}", self.copy.module.id))
        {
            return Ok(None);
        }
        // Only the copy's own task lines (with their `Only:` lines) leave the file, by the
        // reader's ranges, from the file's own words. The file's writer (`text_with`) is not
        // used: it would rewrite other packages' lines (a hand-written `Only: [[spell/aid]]`
        // becomes a key reference), and this Undo touches nothing but the copy's lines.
        let links: Vec<&str> = document
            .selections
            .iter()
            .filter(|selection| {
                chosen_package(&selection.package, manifests) == Some(self.copy.module.id)
            })
            .filter_map(|selection| selection.package.link.as_deref())
            .collect();
        let text = without_package_lines(&document.text, self.copy.module.id, &links);
        // The guard after the removal, before the write: the file read back must hold exactly
        // the choices that stay. A form of the list that the change would alter otherwise (an
        // item that turns into a code block, say) refuses the Undo, and nothing is written.
        let read_back = Entry::parse(&document.path, &text).ok().and_then(|entry| {
            match entry.fields.get("splat_packages") {
                Some(value) => serde_yaml_ng::from_value::<
                    Vec<crate::content_workspace::PackageSelection>,
                >(value.clone())
                .ok(),
                None => Some(Vec::new()),
            }
        });
        if read_back.as_ref() != Some(&keep) {
            return Err(PACKAGE_LIST_UNSAFE.into());
        }
        Ok(Some((
            campaign.path.clone(),
            document.path.clone(),
            document.text.clone(),
            text,
        )))
    }
}

/// `Use the copy in encounters`: the encounter files it changed, with its Undo. It belongs to
/// its registration's owner: that registration's Undo also reverses it, and no other's does.
pub struct RostersUse {
    pub owner: RegistrationOwner,
    pub edits: crate::content_workspace::ContentEdits,
    /// One of its files changed outside Splat: its Undo (and the registration's) waits.
    pub blocked: bool,
}

impl design::results::Kept for RostersUse {
    type Owner = RegistrationOwner;
    // Its registration's Undo ends it.
    // A reload ends it with its registration (`reconcile_registrations`).
    const ENDS: design::results::Ends = design::results::Ends::UNDO_WHILE_FILES_MATCH;
    fn owner(&self) -> RegistrationOwner {
        self.owner
    }
}

impl design::results::Reconcile for RostersUse {
    type With = ();
    fn reconcile(&mut self, (): &()) {
        self.blocked = !self.edits.on_disk();
    }
}

/// A draft that `Close entry and lose draft` dropped after its file left the disk, for one step of undo, and
/// whether this campaign used its entry then.
pub struct LetGo {
    pub note: Note,
    pub used: bool,
    /// Whether the DM chose the entry itself, not only needed it.
    pub chosen: bool,
    /// The campaign that was open when the entry was removed, once the page has seen it. Its
    /// `used` flag and the catalogue it goes back into belong to that campaign.
    pub campaign: Option<Option<Uuid>>,
}

/// The offer to change links after a rename. It belongs to the renamed entry (by its id, in
/// its root) and shows only in that entry's reader. It carries the version of the entry's file
/// it was made from: the root, the path and the exact text the rename saved. The offer holds
/// only while that file still has those bytes (round 26 review).
/// Its footer order is the store's (`Library::renamed_links`), issued when the rename (or the
/// Undo that gave the offer back) made it.
#[derive(Clone)]
pub struct LinkOffer {
    pub owner: Uuid,
    pub source: OfferSource,
    pub old: String,
    pub new: String,
}

/// A name and a file stem both resolve a link, in memory and on disk.
fn rename_names<'a>(name: &'a str, path: &'a str) -> impl Iterator<Item = &'a str> {
    std::iter::once(name).chain(Path::new(path).file_stem().and_then(|stem| stem.to_str()))
}

impl LinkOffer {
    /// A file added by sync may claim either name or the source identity.
    /// An unreadable folder cannot prove the names are still free.
    fn unambiguous_in(&self, root: &Path) -> bool {
        let Ok(folder) = content::read_folder(root) else {
            return false;
        };
        folder.entries.iter().all(|entry| {
            (root == self.source.root && entry.path == self.source.path)
                || (entry.id != self.owner
                    && !rename_names(&entry.name, &entry.path).any(|name| {
                        name.eq_ignore_ascii_case(&self.old) || name.eq_ignore_ascii_case(&self.new)
                    }))
        })
    }

    /// Check the exact source again at the write, after the worker has answered.
    pub fn source_unchanged(&self) -> bool {
        note_path(&self.source.root, &self.source.path)
            .is_ok_and(|path| fs::read_to_string(path).is_ok_and(|text| text == self.source.text))
    }
}

/// The entry a link offer or a link result belongs to: its identity in its root. The root is
/// its scope, so another campaign's or package's entry with the same identity never shows it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LinkOwner {
    pub id: Uuid,
    pub root: PathBuf,
}

design::results::result_scope!(LinkOwner, root: Path);

impl design::results::Kept for LinkOffer {
    type Owner = LinkOwner;
    /// A saved edit of its entry ends it (a rename that passes the check gives a new one); a
    /// reload keeps it while it still holds; its press uses it up, written or not.
    const ENDS: design::results::Ends = design::results::Ends {
        owner_changed: design::results::OwnerChanged::Ends,
        disk_changed: design::results::DiskChanged::Checked,
        press: design::results::Press::Use,
    };
    fn owner(&self) -> LinkOwner {
        LinkOwner {
            id: self.owner,
            root: self.source.root.clone(),
        }
    }
}

/// The renamed entry's file as the rename saved it.
#[derive(Clone, PartialEq)]
pub struct OfferSource {
    pub root: PathBuf,
    pub path: String,
    pub text: String,
}

/// A link update's result and its Undo. It belongs to the renamed entry and shows only in its
/// reader: while another entry is open it is hidden, not ended. It ends on its owner's next link
/// update or saved edit, its Undo, or when its Undo owns no file: a file leaves its Undo for
/// good on another write or the first reload that sees other bytes in it.
/// Undo gives back the rename's offer, so the links that say the old name again
/// can be changed again (round 26 FD6).
pub struct LinkResult {
    pub owner: Uuid,
    /// The offer's source version, which its Undo gives back to the offer.
    pub source: OfferSource,
    pub edits: crate::link_rename::LinkEdits,
    pub old: String,
    pub new: String,
}

impl design::results::Kept for LinkResult {
    type Owner = LinkOwner;
    /// A saved edit of its entry ends it; a reload keeps it while its Undo owns a file;
    /// it leaves by its Undo only when the Undo works.
    const ENDS: design::results::Ends = design::results::Ends::UNDO_WHILE_FILES_MATCH;
    fn owner(&self) -> LinkOwner {
        LinkOwner {
            id: self.owner,
            root: self.source.root.clone(),
        }
    }
}

/// What the typed footers of a pane need to know besides the stores: whether this pane shows
/// the package choice, the manifest write and the separate-entry results, and the open draft's
/// lock on their Undo.
#[derive(Default)]
pub struct ReaderResults {
    /// Every entry in this package is now chosen for this campaign.
    pub package_use: bool,
    /// A manifest write's result.
    pub manifest: bool,
    /// A folder's separate-entries result.
    pub identities: bool,
    /// Why Undo of a file change waits now: the open draft, or its changed file. The Undo
    /// paints it on its own line (ruling Q-u); while open, the line keeps its room.
    pub locked: Option<&'static design::outcome::Sentence>,
}

impl ReaderResults {
    /// Keep the reason only while an open draft or changed file blocks Undo.
    pub fn draft_lock<A>(&self, step: UndoStep, id: A) -> design::outcome::Undo<A> {
        let undo = step.pressed_as(id);
        match self.locked {
            Some(reason) => undo.blocked(reason.clone()),
            None => undo,
        }
    }
}

/// Why the scope widened to show the entry `name`: the scope notice's one form of words.
pub fn scope_notice_words(name: &str) -> Sentence {
    crate::sentence!("Scope is now All sources, to show {}.", name)
}

/// The result of `Use whole package now` on a package About page.
pub const PACKAGE_USE_RESULT: Sentence =
    crate::sentence!("Every entry in this package is now chosen for this campaign.");

/// Why a link update wrote nothing: the renamed entry changed on disk since the offer was made.
pub static LINKS_NOT_CHANGED: Sentence = crate::sentence!(
    "No links were changed. This entry changed on disk since it was renamed. Reload from disk, then rename it again."
);

/// The warning for a draft whose file changed on disk (R10): the entry by its name, or `This
/// entry` when it has none.
pub fn changed_on_disk(name: &str) -> Sentence {
    let thing = if name.trim().is_empty() {
        "This entry"
    } else {
        name.trim()
    };
    crate::sentence!(
        "{} changed on disk. Your draft is safe until you choose.",
        thing
    )
}

/// The warning for a draft whose file was deleted on disk.
pub const DELETED_ON_DISK: Sentence =
    crate::sentence!("This entry’s file was deleted on disk. Your draft is safe until you choose.");

/// A row's short cause for an entry whose identity or key another file claims too.
pub const SAME_ENTRY: &str = "Same entry in two files";
/// A row's short cause for a first heading that does not say the entry's name.
pub const HEADING_DIFFERS: &str = "First heading differs";
/// A row's short cause for any other problem the header counts in its file.
pub const NEEDS_FIXING: &str = "Needs fixing";

/// A list row's line without the fault it leads with (`⚠ First heading differs · `). The reader
/// states that fault in its own warning, so its kind line does not. The rest of the line stays,
/// with the folder that tells two packages of one name apart.
pub fn row_line_without_fault(line: &str) -> String {
    let Some(mut rest) = line.strip_prefix(&format!("{} ", icons::WARN)) else {
        return line.to_owned();
    };
    // One mark, then one or more causes, each followed by ` · `.
    let mut stripped = false;
    while let Some(after) = [SAME_ENTRY, HEADING_DIFFERS, NEEDS_FIXING]
        .into_iter()
        .find_map(|cause| rest.strip_prefix(&format!("{cause} · ")))
    {
        rest = after;
        stripped = true;
    }
    if stripped {
        rest.to_owned()
    } else {
        line.to_owned()
    }
}

pub fn local_module(path: &Path) -> Result<Module, String> {
    let path = path
        .canonicalize()
        .map_err(splat_content::file_fault::on_read(path))?;
    let (entries, _) = content::read_directory(&path)?;
    module_from_entries(path, &entries)
}

fn module_from_entries(path: PathBuf, entries: &[Entry]) -> Result<Module, String> {
    let manifests: Vec<_> = entries.iter().filter(|e| e.kind == "package").collect();
    if manifests.len() != 1 || entries.iter().any(|e| e.kind == "campaign") {
        return Err(
            "Choose a package folder with exactly one package manifest and no campaign manifest."
                .into(),
        );
    }
    let manifest = manifests[0];
    let ns = manifest
        .fields
        .get("splat_namespace")
        .and_then(|v| v.as_str())
        .ok_or("The package needs a namespace.")?;
    if !content::resource_key(&format!("{ns}:library")) || ns == "dnd2024" {
        return Err(
            "Use a valid package namespace other than the built-in dnd2024 namespace.".into(),
        );
    }
    Ok(Module {
        id: manifest.id,
        name: manifest.name.clone(),
        path,
    })
}

pub fn note_text(name: &str, kind: &str, namespace: Option<&str>) -> String {
    let mut fields = serde_yaml_ng::Mapping::new();
    fields.insert("splat_schema".into(), 2.into());
    fields.insert(
        "splat_id".into(),
        crate::hermetic::new_uuid().to_string().into(),
    );
    fields.insert("splat_kind".into(), kind.into());
    fields.insert("splat_name".into(), name.into());
    if namespace.is_none() {
        fields.insert(
            format!("splat_{kind}").into(),
            serde_yaml_ng::Value::Mapping(serde_yaml_ng::Mapping::new()),
        );
    }
    if let Some(ns) = namespace {
        fields.insert("splat_namespace".into(), ns.into());
    }
    if kind == "world" {
        fields.remove("splat_world");
        fields.insert("splat_type".into(), "other".into());
    }
    if kind == "creature" {
        fields.insert(
            "splat_creature".into(),
            serde_yaml_ng::from_str::<serde_yaml_ng::Value>(
                "size: medium\ntype: humanoid\nalignment: Neutral\nmovement_text: 30 ft.\ncr_text: '1 (XP 200; PB +2)'\n",
            )
            .expect("creature identity"),
        );
        fields.insert(
            "splat_stats".into(),
            serde_yaml_ng::from_str::<serde_yaml_ng::Value>(
                "initiative: {value: 0}\nspeed: {value: 30, unit: ft}\nstrength: {value: 10}\ndexterity: {value: 10}\nconstitution: {value: 10}\nintelligence: {value: 10}\nwisdom: {value: 10}\ncharisma: {value: 10}\n",
            )
            .expect("creature fields"),
        );
    }
    if kind == "spell" {
        fields.insert("splat_spell".into(), serde_yaml_ng::from_str::<serde_yaml_ng::Value>("level: 1\nschool: evocation\ncasting_time: Action\nrange_text: 60 feet\ncomponents: [verbal, somatic]\nduration: Instantaneous\n").expect("spell fields"));
    }
    if kind == "item" {
        fields.insert(
            "splat_item".into(),
            serde_yaml_ng::from_str::<serde_yaml_ng::Value>(
                "category: wondrous_item\nrarity: common\nequipment: {attunement: none}\n",
            )
            .expect("item fields"),
        );
    }
    if ["creature", "spell", "item"].contains(&kind) {
        fields.insert("splat_schema".into(), 2.into());
        let table = content::stat_blocks::render(&fields, kind).expect("fixed starter stats");
        for key in content::stat_blocks::data_roots(kind) {
            fields.remove(*key);
        }
        let yaml = serde_yaml_ng::to_string(&fields).expect("string fields");
        return format!(
            "---\n{yaml}---\n\n# {name}\n\n{table}{}",
            if kind == "creature" {
                "## Traits\n\n## Actions\n\n"
            } else if kind == "spell" {
                "## Description\n\nDescribe the spell.\n"
            } else {
                "Describe the item and its use.\n"
            }
        );
    }
    if kind == "campaign" {
        fields.remove("splat_campaign");
    }
    let yaml = serde_yaml_ng::to_string(&fields).expect("string fields");
    format!(
        "---\n{yaml}---\n\n# {name}\n\n{}",
        if kind == "campaign" {
            "## Packages\n\n## Rule choices\n\n| Rule | Choice |\n| --- | --- |\n"
        } else if kind == "effect" {
            "Describe what changes and when it ends.\n"
        } else if kind == "rule" {
            "Describe when and how this rule applies.\n"
        } else if kind == "rule_group" {
            "## Rules\n\nDescribe the rules this group enables.\n"
        } else {
            ""
        }
    )
}

/// Existing folders, with an optional kind folder as the first suggestion.
pub fn kind_folder(kind: &str) -> &'static str {
    match kind {
        "creature" => "Creatures",
        "spell" => "Spells",
        "item" => "Items",
        "effect" => "Effects",
        _ => "Rules",
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many folder reads `visit_folders` made on this thread, for the tests' idle bound.
    pub static FOLDER_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Every folder under `root` (no hidden ones) and `kind`'s own folder, sorted, each once: the
/// folder field's suggestions, read from disk.
pub fn folder_choices(root: &Path, kind: Option<&str>) -> Vec<String> {
    let mut folders = Vec::new();
    visit_folders(root, root, &mut folders);
    if let Some(kind) = kind {
        folders.push(kind_folder(kind).to_owned());
    }
    folders.sort();
    folders.dedup();
    folders
}

fn visit_folders(root: &Path, path: &Path, folders: &mut Vec<String>) {
    #[cfg(any(test, feature = "test-support"))]
    FOLDER_READS.with(|reads| reads.set(reads.get() + 1));
    let Ok(entries) = fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir())
            && !entry.file_name().to_string_lossy().starts_with('.')
        {
            if let Ok(path) = entry.path().strip_prefix(root) {
                folders.push(path.to_string_lossy().to_string());
            }
            visit_folders(root, &entry.path(), folders);
        }
    }
}

pub fn package_path_problem(path: &Path, name: &str, namespace: &str) -> Option<&'static str> {
    if name.trim().is_empty() {
        Some("Type a name first.")
    } else if namespace == "dnd2024" {
        Some("Dnd2024 is reserved. Choose another package name.")
    } else if !content::resource_key(&format!("{namespace}:library")) {
        Some("Choose a package name with letters and numbers, such as My Homebrew.")
    } else if !path.is_absolute() {
        Some("Enter an absolute path for the parent folder.")
    } else {
        None
    }
}

/// A later choice failure leaves both the folder and its registration intact.
pub struct CreatedPackage {
    pub module: Module,
    pub choice_failure: Option<(Uuid, String)>,
    pub warning: Option<PageError>,
}

impl Campaigns {
    /// No folder, including a parent, is written until this registration can proceed.
    /// Registration checks again after the write in case settings changed meanwhile.
    pub fn create_package(
        &mut self,
        path: &Path,
        name: &str,
        namespace: &str,
        choose: bool,
    ) -> Result<CreatedPackage, String> {
        if let Some(problem) = package_path_problem(path, name, namespace) {
            return Err(problem.into());
        }
        self.check_package(path, Some(namespace))?;
        let campaign = self.active_id().filter(|_| choose);
        if campaign.is_some() {
            self.check_choice()?;
        }
        let parent = path.parent().ok_or("Choose a parent folder.")?;
        fs::create_dir_all(parent).map_err(splat_content::file_fault::on_make_folder(parent))?;
        let (module, wrote) = write_module(path, name, namespace)?;
        self.register_module(module.clone()).map_err(|reason| format!(
            "Created {} but could not register it. Add this folder after fixing the problem. {reason}",
            path.display()
        ))?;
        let choice = campaign
            .map(|id| {
                self.choose_in_campaign(id, module.id, None)
                    .map_err(|reason| (id, reason))
            })
            .transpose();
        let warning = PageError::package_warnings(
            wrote.unsynced(),
            choice
                .as_ref()
                .ok()
                .and_then(Option::as_ref)
                .and_then(|choice| choice.warning()),
        );
        Ok(CreatedPackage {
            module,
            choice_failure: choice.err(),
            warning,
        })
    }
}

/// A fixture can make a package without settings or a registration.
#[cfg(any(test, feature = "test-support"))]
pub fn create_module(path: &Path, name: &str, namespace: &str) -> Result<Module, String> {
    if let Some(problem) = package_path_problem(path, name, namespace) {
        return Err(problem.into());
    }
    write_module(path, name, namespace).map(|(module, _)| module)
}

fn write_module(
    path: &Path,
    name: &str,
    namespace: &str,
) -> Result<(Module, crate::file_act::Wrote), String> {
    fs::create_dir(path).map_err(splat_content::file_fault::on_make_folder(path))?;
    let text = note_text(name.trim(), "package", Some(namespace));
    #[allow(
        clippy::disallowed_methods,
        reason = "create the manifest of a new package"
    )]
    let (_, wrote) =
        crate::file_act::save_entry(path, "Package.md", None, &text).inspect_err(|_| {
            let _ = fs::remove_dir(path);
        })?;
    Ok((local_module(path)?, wrote))
}

// Refuse traversal and symlinks, and preserve external edits before atomic replacement.
/// The rule a note's path must keep, checked without the disk: relative, inside its folder.
pub(crate) fn note_path_rule(relative: &str) -> Option<&'static str> {
    let relative = Path::new(relative);
    (relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_))))
    .then_some("Use a relative note path within the package.")
}

/// What a note's file holds now: its text, None when it has gone, or why it cannot be read.
pub fn read_disk(root: &Path, relative: &str) -> Result<Option<String>, FileFault> {
    let Ok(path) = note_path(root, relative) else {
        return Ok(None);
    };
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(FileFault::read(relative, &error)),
    }
}

/// Both ways to add a creature must still point at the saved note the DM saw.
pub fn saved_note_matches(root: &Path, relative: &str, expected: &str) -> bool {
    read_disk(root, relative)
        .is_ok_and(|on_disk| on_disk.is_some_and(|text| text.replace("\r\n", "\n") == expected))
}

pub fn note_path(root: &Path, relative: &str) -> Result<PathBuf, String> {
    checked_note_path(root, relative, || {
        "The package folder was replaced with a symbolic link. Register the actual folder.".into()
    })
}

pub(crate) fn checked_note_path(
    root: &Path,
    relative: &str,
    linked_root: impl FnOnce() -> String,
) -> Result<PathBuf, String> {
    if fs::symlink_metadata(root)
        .map_err(|error| crate::world::file_fault::FileFault::read(root, &error).message())?
        .file_type()
        .is_symlink()
    {
        return Err(linked_root());
    }
    if let Some(rule) = note_path_rule(relative) {
        return Err(rule.into());
    }
    let relative = Path::new(relative);
    let mut path = root.to_path_buf();
    for component in relative.components() {
        path.push(component);
        if fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err("Editing through symbolic links is not supported.".into());
        }
    }
    Ok(path)
}

/// An inaccessible root cannot prove a path changed on reload.
pub fn note_path_changed(root: &Path, relative: &str) -> bool {
    note_path(root, relative).is_err() && fs::symlink_metadata(root).is_ok()
}

/// What makes `save_entry` refuse a note before it writes: the file is read only, or the
/// campaign folder is. Save's reason names it and says what to do (AL1, FL2, SL1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadOnly {
    File,
    Folder,
}

impl ReadOnly {
    pub fn of(root: &Path, path: &Path) -> Option<Self> {
        if fs::metadata(path).is_ok_and(|m| m.permissions().readonly()) {
            Some(Self::File)
        } else if fs::metadata(root).is_ok_and(|m| m.permissions().readonly()) {
            Some(Self::Folder)
        } else {
            None
        }
    }

    pub fn reason(self) -> &'static str {
        match self {
            Self::File => "This file is read only. Make it writable, then Save again.",
            Self::Folder => "The campaign folder is read only. Make it writable, then Save again.",
        }
    }

    /// Why Delete entry wrote nothing.
    pub fn delete_reason(self) -> &'static str {
        match self {
            Self::File => "This file is read only. Make it writable, then delete it again.",
            Self::Folder => {
                "The campaign folder is read only. Make it writable, then delete the entry again."
            }
        }
    }
}

/// A note that the folder reading reported a problem with. A file the system will not read keeps
/// its fault, from the error's kind, so the reader names the real cause and never offers a
/// repair of text it does not have. Nothing here changes the file.
/// A loaded note's text: the bytes the folder load kept, or the file read again.
fn loaded_text(root: &Path, folder: &content::Folder, path: &str) -> Result<SharedText, String> {
    let full = note_path(root, path)?;
    match folder.shared_text(path) {
        Some(text) => Ok(text.into()),
        None => fs::read_to_string(full)
            .map(SharedText::from)
            .map_err(|e| FileFault::read(path, &e).message()),
    }
}

fn problem_note(
    root: &Path,
    folder: &content::Folder,
    error: content::Diagnostic,
    owner: Owner,
) -> Result<Note, String> {
    let full = note_path(root, &error.path)?;
    let read = match folder.shared_text(&error.path) {
        Some(text) => Ok(text.into()),
        // A folder that could not be listed: its own error kind says why.
        None if full.is_dir() => fs::read_dir(&full).map(|_| SharedText::default()),
        None => fs::read_to_string(&full).map(SharedText::from),
    };
    let (text, fault) = match read {
        Ok(text) => (text, None),
        Err(e) => (
            SharedText::default(),
            Some(FileFault::read(&error.path, &e)),
        ),
    };
    Ok(Note {
        error: Some(
            fault
                .as_ref()
                .map_or(error.message, |fault| fault.cause().to_owned()),
        ),
        path: error.path,
        text: crate::design::memo::Revised::new(text),
        entry: None,
        fault,
        manifest_gone: false,
        owner,
    })
}

pub fn load(module: Option<&Module>) -> Result<Loaded, String> {
    let mut notes = match module {
        Some(module) => package_notes(module, package_folder(module)?.as_ref())?,
        None => builtin_notes()?,
    };
    notes.sort_by_cached_key(|n| natural_key(n.name()));
    Ok(Loaded {
        notes: notes.into(),
        ..Default::default()
    })
}

fn package_folder(module: &Module) -> Result<std::sync::Arc<content::Folder>, String> {
    let path = module
        .path
        .canonicalize()
        .map_err(splat_content::file_fault::on_read(&module.path))?;
    content::read_folder(&path)
}

// A combined catalogue sorts once, after all its sources have arrived.
fn package_notes(module: &Module, folder: &content::Folder) -> Result<Vec<Note>, String> {
    let mut notes = Vec::new();
    let mut errors = folder.errors.clone();
    let manifest_path = crate::content_workspace::manifest_path_in(folder, module);
    let has_manifest = folder.entries.iter().any(|entry| entry.kind == "package");
    let missing_manifest =
        !has_manifest && !crate::content_workspace::manifest_file_exists(module, &manifest_path);
    if !has_manifest && !missing_manifest && !errors.iter().any(|error| error.path == manifest_path)
    {
        let message = loaded_text(&module.path, folder, &manifest_path)
            .and_then(|text| Entry::parse(&manifest_path, &text))
            .err();
        if let Some(message) = message {
            errors.push(content::Diagnostic {
                path: manifest_path.clone(),
                message,
            });
        }
    }
    for entry in &folder.entries {
        let text = loaded_text(&module.path, folder, &entry.path)?;
        let mut note = Note::from_entry(entry.clone(), text, Owner::Package(module.clone()));
        if entry.kind == "package" && entry.id != module.id {
            note.entry = None;
            note.error = Some("Package details have another identity. Replace with the registered details, or restore the original id.".into());
        }
        notes.push(note);
    }
    if missing_manifest {
        notes.push(Note {
            path: manifest_path.clone(),
            text: crate::design::memo::Revised::default(),
            entry: None,
            error: Some(crate::content_workspace::DELETED_MANIFEST.into()),
            fault: None,
            manifest_gone: true,
            owner: Owner::Package(module.clone()),
        });
    }
    for error in errors {
        notes.push(problem_note(
            &module.path,
            folder,
            error,
            Owner::Package(module.clone()),
        )?);
    }
    Ok(notes)
}

fn builtin_notes() -> Result<Vec<Note>, String> {
    let mut notes = Vec::new();
    for entry in content::definitions::entries()?.iter().cloned() {
        let text = content::definitions::source_file(&entry.path).ok_or("Missing built-in note")?;
        notes.push(Note::from_entry(
            entry,
            SharedText::embedded(text),
            Owner::Builtin,
        ));
    }
    Ok(notes)
}

/// The whole catalogue: built-in, every package, and the active campaign's own entries.
pub fn load_all(modules: &[Module], campaign: Option<&Campaign>) -> Result<Loaded, String> {
    let mut all = Loaded {
        notes: builtin_notes()?.into(),
        ..Default::default()
    };
    all.owners = modules
        .iter()
        .cloned()
        .map(Owner::Package)
        .chain(campaign.cloned().map(Owner::Campaign))
        .collect();
    let mut folders = Vec::with_capacity(modules.len() + 1);
    for module in modules {
        // A load error names its package, and its folder when another package has the same name.
        let owner = Owner::Package(module.clone());
        let name = if modules.iter().filter(|m| m.name == module.name).count() > 1 {
            format!("{} · {}/", module.name, owner.folder())
        } else {
            module.name.clone()
        };
        let key = (OwnerKey::Package(module.id), String::new());
        if let Err(error) = splat::content::art::ArtIndex::default().add_package(&module.path) {
            all.load_errors
                .push((key.clone(), format!("{name}: {error}")));
        }
        let read = package_folder(module);
        match read
            .clone()
            .and_then(|folder| package_notes(module, &folder))
        {
            Ok(notes) => all.notes.0.extend(notes),
            Err(error) => all.load_errors.push((key, format!("{name}: {error}"))),
        }
        folders.push(read);
    }
    if let Some(campaign) = campaign {
        let owner = Owner::Campaign(campaign.clone());
        let read = crate::content_workspace::read_campaign_folder(&campaign.path);
        if let Ok(folder) = &read {
            for entry in folder.entries.iter().filter(|e| {
                e.kind != "campaign" && !splat::character::campaign_package::is_manifest(e)
            }) {
                let text = loaded_text(&campaign.path, folder, &entry.path)?;
                all.notes
                    .0
                    .push(Note::from_entry(entry.clone(), text, owner.clone()));
            }
            for error in folder.errors.iter().cloned() {
                all.notes
                    .0
                    .push(problem_note(&campaign.path, folder, error, owner.clone())?);
            }
        }
        // If the selections cannot be read, say so and show everything rather than nothing.
        let selections = read.and_then(|folder| {
            let document = CampaignDocument::from_folder(campaign, &folder)?;
            folders.push(Ok(folder));
            let catalogue = Catalogue::from_folders(modules, Some(campaign), folders)?;
            let closure = catalogue.closure(&document.selections, campaign.id);
            all.whole = document.whole_packages(&catalogue);
            Ok(closure)
        });
        match selections {
            Ok(closure) => {
                all.chosen = Some(closure.direct.iter().copied().collect());
                all.uses = Some(
                    closure
                        .direct
                        .iter()
                        .copied()
                        .chain(closure.required.keys().copied())
                        .collect(),
                );
            }
            Err(error) => all.load_errors.push((
                (OwnerKey::Campaign(campaign.id), String::new()),
                format!("{}: {error}", campaign.name),
            )),
        }
    }
    all.notes.0.sort_by_cached_key(|n| natural_key(n.name()));
    all.refresh_diagnostics();
    // Each pass reads the same checked notes. Prepare them together so that
    // the first visible row never builds subtitles for the whole Library.
    std::thread::scope(|scope| {
        scope.spawn(|| all.users());
        scope.spawn(|| all.subtitles());
        let _ = all.index();
    });
    Ok(all)
}

/// The catalogue needs reloading when either of these changes.
pub type LoadKey = (Option<Uuid>, Vec<Uuid>);

pub fn load_key(campaigns: &Campaigns) -> LoadKey {
    (
        campaigns.active_id(),
        campaigns.modules().iter().map(|m| m.id).collect(),
    )
}

pub fn catalogue_subtitles(
    catalogue: &crate::content_workspace::Catalogue,
) -> std::collections::HashMap<Uuid, String> {
    let loaded = Loaded {
        notes: catalogue
            .entries
            .values()
            .map(|e| Note::from_entry(e.entry.clone(), String::new(), Owner::Builtin))
            .collect::<Vec<_>>()
            .into(),
        ..Default::default()
    };
    loaded
        .notes
        .iter()
        .zip(loaded.subtitles())
        .filter_map(|(note, suffix)| Some((note.entry.as_ref()?.id, suffix.clone())))
        .collect()
}

/// Sort so that "Level 2" comes before "Level 18".
pub fn natural_key(name: &str) -> Vec<(String, u64)> {
    let lower = name.to_lowercase();
    let mut parts = Vec::new();
    let mut text = String::new();
    let mut chars = lower.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() {
            let mut number = u64::from(c.to_digit(10).unwrap_or(0));
            while let Some(digit) = chars.peek().and_then(|c| c.to_digit(10)) {
                number = number.saturating_mul(10).saturating_add(u64::from(digit));
                chars.next();
            }
            parts.push((std::mem::take(&mut text), number));
        } else {
            text.push(c);
        }
    }
    parts.push((text, 0));
    parts
}

pub static NOTE_CHANGED: Sentence = crate::sentence!(splat_campaign::file_batch::ENTRY_CHANGED);
