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
pub const BUILTIN_SHORT: &str = "SRD";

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

pub const USE_COPY: &str = "Use the copy in encounters";
pub const USE_COPY_RESULT: Sentence = crate::sentence!("Encounters now use the copy.");

pub const UNREAD_EDIT: design::outcome::Sentence =
    splat::sentence!("Splat cannot read this file. Fix it outside Splat, then choose Try again.");

fn fault_here(fault: &FileFault) -> String {
    match fault.act {
        crate::world::file_fault::Act::Read => fault.headline_naming("this file"),
        _ => fault.headline(),
    }
}

pub fn draft_repair_problem(
    note: &Note,
    draft: &str,
    refusal: Option<String>,
    recovery: Option<&(Module, String, bool)>,
) -> (Option<String>, Option<usize>) {
    let (problem, line) = crate::content_workspace::repair_problem(&note.path, draft);
    if note.fault.is_some() {
        return (None, line);
    }
    let Some(error) = note.error.as_ref() else {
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

pub type FileId = (OwnerKey, String);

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
    pub fn package_id(&self) -> Option<Uuid> {
        match self {
            Self::Package(module) => Some(module.id),
            Self::Builtin | Self::Campaign(_) => None,
        }
    }
    pub fn is_package(&self, id: Uuid) -> bool {
        matches!(self, Self::Package(module) if module.id == id)
    }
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

fn required_or_unknown(entry: &Entry, needs: impl Fn(&[content::Reference]) -> bool) -> bool {
    match content::required_references(entry) {
        content::Requirements::Known(references) => needs(&references),
        content::Requirements::Unknown(_) => true,
    }
}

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DuplicateEntry {
    row: NoteAt,
    revision: design::memo::Revision,
    copy: DuplicateCopy,
    pub(crate) original: SharedText,
}

impl DuplicateEntry {
    pub fn target(&self) -> &DuplicateCopy {
        &self.copy
    }

    pub fn checked(&self, loaded: Option<&Loaded>, campaigns: &Campaigns) -> Result<usize, String> {
        if !self.copy.key().current(campaigns) {
            return Err(self.copy.changed());
        }
        loaded
            .and_then(|loaded| {
                let at = loaded.at(self.row)?;
                (loaded.duplicate_entry(at).ok().as_ref() == Some(self)).then_some(at)
            })
            .ok_or_else(|| self.copy.changed())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LibraryPress {
    Undo,
    UndoFight,
    UpdateLinks,
    UndoLinks,
    UndoRegistration,
    UseCopy,
    UndoRosters,
    FixHeading,
    UseVital(&'static str, &'static str, i64),
    Repair,
    EditLine(NoteAt, usize),
    SeparateEntry(DuplicateEntry),
    SeparateEntries(std::sync::Arc<[DuplicateEntry]>),
    CopyDependency(Uuid),
}

pub const HEADING_CHANGE_UNDO: UndoStep = UndoStep::words("Undo heading change");
pub const STAT_CHANGE_UNDO: UndoStep = UndoStep::words("Undo stat change");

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

pub fn manifest_replace_help(path: &str) -> Sentence {
    crate::sentence!(
        "This keeps the package name and its links. It replaces the other contents of {}, including its description. The entries stay unchanged.",
        path
    )
}

fn duplicate_consequence(users: &[String], remaining: &str, keeps: bool) -> Sentence {
    crate::world::duplicate_consequence(crate::world::KeptBy::Encounters(users), remaining, keeps)
}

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

#[derive(Clone, Debug, PartialEq)]
pub enum PageError {
    Own(Sentence),
    Outside(String),
    SkippedLinks(String),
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
    pub fn because(own: &Sentence, cause: String) -> Self {
        Self::Because {
            words: format!("{own} {cause}"),
            own: own.clone(),
            cause,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn words(&self) -> &str {
        match self {
            Self::Own(words) => words.as_str(),
            Self::Outside(words) | Self::SkippedLinks(words) | Self::Because { words, .. } => words,
        }
    }
}

pub static CHOICES_CHANGED: Sentence = crate::sentence!(
    "Campaign choices changed. Keep them and edit the package choices in Campaign."
);
pub static FOLDER_HOLDS_ANOTHER_PACKAGE: Sentence =
    crate::sentence!("That folder now holds a different package.");
pub static LOADING_STOPPED: Sentence =
    crate::sentence!("Library loading stopped. Reload to retry.");
pub static ENTRY_NOT_CHOSEN: Sentence =
    crate::sentence!("Entry created. Splat could not use it in this campaign.");
pub static SEVERAL_FILES_KEEP_ONE: Sentence =
    crate::sentence!("Several files have this entry’s ID. Keep one file, then try again.");
pub static SEVERAL_FILES_CHOOSE_ONE: Sentence =
    crate::sentence!("Several files have this entry’s ID. Choose one in Library.");
pub static NAME_WITHOUT_SEPARATORS: Sentence =
    crate::sentence!("Use a name without path separators or line breaks.");

pub enum LibraryFault<'a> {
    Own(&'a Sentence),
    Error(&'a str),
    Because(&'a Sentence, &'a str),
    Repair(&'a str, Tone),
    NotSaved(&'a str),
    Link { line: usize, words: &'a str },
    Warning(&'a Sentence),
    Unread(&'a FileFault, bool),
}

impl<'a> From<&'a PageError> for LibraryFault<'a> {
    fn from(error: &'a PageError) -> Self {
        match error {
            PageError::Own(words) => Self::Own(words),
            PageError::Outside(words) => Self::Error(words),
            PageError::SkippedLinks(words) => Self::Repair(words, Tone::Warning),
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

pub fn page_faults(messages: &mut Messages<'_, LibraryPress>, errors: &[Option<&PageError>]) {
    for error in errors.iter().flatten() {
        messages.outcome(FaultMessage::new(&LibraryFault::from(*error)));
    }
}

pub const PACKAGE_REGISTRATION_UNDO: UndoStep = UndoStep::words("Undo package registration");
pub const SOURCE_CHANGE_UNDO: UndoStep = UndoStep::words("Undo source change");
pub const PACKAGE_CHOICE_UNDO: UndoStep = UndoStep::words("Undo package choice");
pub const LINK_UPDATE_UNDO: UndoStep = UndoStep::words("Undo link update");
pub static DRAFT_BLOCKS_IN_CAMPAIGN: Sentence =
    crate::sentence!("Save or discard to copy, add an entry, change packages or switch campaign.");
pub static DRAFT_BLOCKS_IN_PACKAGE: Sentence =
    crate::sentence!("Save or discard to copy, add an entry or change packages.");

pub static CHANGED_FILE_FIRST: design::outcome::Sentence =
    splat::sentence!("Choose what to do with the changed file first.");
pub use crate::file_act::UNDO_WAITS_FOR_DRAFT;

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

    pub fn copy(self) -> Option<design::outcome::Sentence> {
        (!self.packages && !self.campaigns)
            .then(|| splat::sentence!("Add a campaign or a package to copy entries into."))
    }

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

pub const SEARCH_EVERYTHING: &str = "Search all sources";

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub enum Scope {
    #[default]
    Uses,
    All,
    Builtin,
    Package(Uuid),
    Campaign,
}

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
    pub text: crate::design::memo::Revised<SharedText>,
    pub entry: Option<Entry>,
    pub error: Option<String>,
    pub fault: Option<FileFault>,
    pub manifest_gone: bool,
    pub owner: Owner,
}
impl Note {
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
        matches!(self.owner, Owner::Package(_))
            && match &self.entry {
                Some(entry) => entry.kind == "package",
                None => {
                    self.path == "Package.md"
                        || self.text.lines().any(|line| line == "splat_kind: package")
                }
            }
    }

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
    paths: std::collections::HashMap<String, Vec<usize>>,
}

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

pub type EntryRef = (Uuid, Option<String>);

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum UseKind {
    Requires,
    Link,
    Origin,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum UseTarget {
    Id(Uuid),
    Key(String),
    Link(String),
}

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

#[derive(Default)]
pub struct UsersIndex {
    body_links: std::collections::HashMap<String, std::collections::HashSet<usize>>,
    rename: std::collections::HashMap<RenameKey, std::collections::BTreeSet<usize>>,
    roots: std::collections::BTreeMap<PathBuf, usize>,
    by: std::collections::HashMap<UseTarget, std::collections::HashSet<(usize, UseKind)>>,
    unread: std::collections::BTreeSet<usize>,
}

fn uses_of(note: &Note) -> Vec<(UseTarget, UseKind)> {
    let Some(entry) = &note.entry else {
        return Vec::new();
    };
    let mut uses = Vec::new();
    let reference = |reference: content::Reference| match reference {
        content::Reference::Id(id) => UseTarget::Id(id),
        content::Reference::Key(key) => UseTarget::Key(key),
    };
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

    fn list(&mut self, note: &Note, at: usize) {
        if let Some(root) = note.owner.root() {
            *self.roots.entry(root.to_owned()).or_default() += 1;
        }
        for key in rename_keys(note) {
            self.rename.entry(key).or_default().insert(at);
        }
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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EntryUsers {
    pub requires: Vec<String>,
    pub links: Vec<String>,
    pub copies: Vec<String>,
    pub unread: Vec<String>,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static RENAME_LINK_SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub static DEPENDENT_SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub static DEPENDENT_NAMES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[path = "problems.rs"]
mod problems;
use problems::BrokenLinks;
pub use problems::{IssueLines, IssueLinks, IssuePages, IssueRows};

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub(super) static VALIDATED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub static SUBTITLED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(super) static LINKS_CHECKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub static ISSUE_ROWS_MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct IssueLink {
    rows: crate::design::memo::Revision,
    note: NoteAt,
}

#[derive(Clone)]
pub struct Diagnostic {
    pub file: FileId,
    pub text: String,
    pub correction: Option<String>,
}

const SHARED_PATH_TAG: &str = "\u{0}note:";

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static CHOICE_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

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
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture_mut(&mut self) -> &mut Vec<Note> {
        &mut self.0
    }
}

pub enum NoteChange {
    Edit(usize, Note),
    Add(Note),
    Remove(usize),
}

#[must_use]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Moved {
    Followed,
    LoadAgain,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Layout(crate::design::memo::Revision);

impl Default for Layout {
    fn default() -> Self {
        Self(crate::design::memo::Revised::new(()).revision())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct NoteAt {
    at: usize,
    layout: Layout,
}

impl NoteAt {
    pub fn layout(self) -> Layout {
        self.layout
    }
}

pub struct Applied {
    note: Option<usize>,
    moves: Vec<(usize, Option<usize>)>,
    from: Layout,
    to: Layout,
}

impl Applied {
    pub fn note(&self) -> Option<usize> {
        self.note
    }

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
    builtin: std::collections::HashMap<String, Vec<usize>>,
    other: std::collections::HashMap<String, usize>,
    campaign: std::collections::HashMap<String, std::collections::HashSet<usize>>,
    context: std::collections::HashMap<usize, String>,
}

#[derive(Default)]
pub struct Loaded {
    pub notes: Notes,
    layout: Layout,
    pub owners: Vec<Owner>,
    load_errors: Vec<(FileId, String)>,
    diagnostics: IssueLines,
    problems_ready: bool,
    problem_files: std::collections::HashSet<FileId>,
    duplicate_files: std::collections::HashSet<FileId>,
    pub link_faults_only: std::collections::HashSet<FileId>,
    pub unreadable_counted: bool,
    shared_paths: std::sync::OnceLock<std::collections::HashMap<String, Vec<String>>>,
    pub uses: Option<std::collections::HashSet<Uuid>>,
    pub chosen: Option<std::collections::HashSet<Uuid>>,
    pub whole: crate::content_workspace::WholePackages,
    subtitles: std::sync::OnceLock<Subtitles>,
    pub counts: std::sync::OnceLock<Vec<(Section, usize)>>,
    duplicate_ids: std::sync::OnceLock<std::collections::HashSet<Uuid>>,
    duplicates: std::sync::OnceLock<DuplicateIndex>,
    repairs: std::sync::Mutex<Option<(usize, Vec<RepairChoice>)>>,
    users: std::sync::OnceLock<UsersIndex>,
    facets: std::sync::OnceLock<Vec<Option<Facets>>>,
    index: std::sync::OnceLock<index::LibraryIndex>,
    broken_links: std::sync::Mutex<BrokenLinks>,
    rename_links: std::sync::Mutex<Option<((String, String), usize)>>,
    pub dependents: std::sync::Mutex<std::collections::HashMap<EntryRef, DependentNames>>,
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

    pub fn broken_link_notes(
        &self,
        index: &std::sync::Arc<crate::lookup::ContentIndex>,
    ) -> Vec<(usize, usize)> {
        self.issue_rows(Some(index)).links.notes()
    }

    pub fn issue_note(
        &self,
        link: IssueLink,
        index: Option<&std::sync::Arc<crate::lookup::ContentIndex>>,
    ) -> Option<usize> {
        (self.issue_rows(index).links.made == link.rows)
            .then(|| self.at(link.note))
            .flatten()
    }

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
            copy: DuplicateCopy::library(note).ok_or("Repair this entry first.")?,
            original: (*note.text).clone(),
        })
    }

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
    pub fn entries_with_id(&self, id: Uuid) -> &[usize] {
        self.duplicate_index()
            .ids
            .get(&id)
            .map_or(&[], Vec::as_slice)
    }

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

    pub fn file(&self, owner: OwnerKey, path: &str) -> Option<usize> {
        self.duplicate_index()
            .paths
            .get(path)?
            .iter()
            .copied()
            .find(|&at| self.notes[at].owner.key() == owner)
    }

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

    pub fn only_entry(&self, id: Uuid) -> Option<usize> {
        match self.entries_with_id(id) {
            [at] => Some(*at),
            _ => None,
        }
    }

    fn users(&self) -> &UsersIndex {
        self.users.get_or_init(|| UsersIndex::new(&self.notes.0))
    }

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
        matches.sort_unstable();
        matches.dedup();
        matches
    }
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

    pub fn has_problem(&self, note: &Note) -> bool {
        self.problem_files.contains(&Self::file_key(note))
    }

    pub fn diagnostics(&self) -> impl Iterator<Item = &Diagnostic> {
        self.diagnostics.entries()
    }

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
    pub fn apply(&mut self, change: NoteChange) -> Applied {
        if self.index.get().is_some() {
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

    pub fn note_at(&self, at: usize) -> NoteAt {
        NoteAt {
            at,
            layout: self.layout,
        }
    }

    pub fn at(&self, note: NoteAt) -> Option<usize> {
        (note.layout == self.layout && note.at < self.notes.len()).then_some(note.at)
    }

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
        let ids: Vec<Uuid> = also
            .iter()
            .chain([&at, &last])
            .filter_map(|&note| self.notes.0[note].entry.as_ref().map(|e| e.id))
            .collect();
        let removed = self.notes.0.swap_remove(at);
        let removed_facets = self.facets.get_mut().and_then(|kept| kept.swap_remove(at));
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

    fn patch_duplicate_ids(&mut self, mut ids: Vec<Uuid>) {
        let Some(mut set) = self.duplicate_ids.take() else {
            return;
        };
        ids.sort_unstable();
        ids.dedup();
        let lookup = self.duplicate_index();
        for id in ids {
            if lookup
                .ids
                .get(&id)
                .is_some_and(|notes| notes.iter().any(|&note| !self.duplicates(note).is_empty()))
            {
                set.insert(id);
            } else {
                set.remove(&id);
            }
        }
        self.duplicate_ids = set.into();
    }

    fn patch_shared_paths(&mut self, paths: Vec<String>) {
        let Some(shared) = self.shared_paths.get_mut() else {
            return;
        };
        let Some(maps) = self.duplicates.get() else {
            self.shared_paths.take();
            return;
        };
        for path in paths {
            if let Some(notes) = maps.paths.get(&path).filter(|notes| notes.len() > 1) {
                let names = notes
                    .iter()
                    .map(|&note| self.notes[note].owner.source().to_owned())
                    .collect();
                shared.insert(path, names);
            } else {
                shared.remove(&path);
            }
        }
    }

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

    pub fn edit(&mut self, at: usize, change: impl FnOnce(&mut Note)) {
        let mut note = self.notes[at].clone();
        change(&mut note);
        self.apply(NoteChange::Edit(at, note));
    }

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
        } else if note
            .entry
            .as_ref()
            .is_some_and(|entry| crate::roll_table::fault_count(&entry.body) == 0)
            && !note.is_manifest()
            && !line.contains(icons::WARN)
            && self.has_problem(note)
        {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RegistrationOwner {
    pub package: Uuid,
    pub campaign: Option<Uuid>,
}

design::results::result_scope!(RegistrationOwner, campaign: Option<Uuid>);

pub struct Registration {
    pub copy: crate::content_workspace::PackageCopy,
    pub campaign: Option<Campaign>,
    pub written: Option<(String, String, String)>,
    pub choices: Vec<crate::content_workspace::PackageSelection>,
    pub clause: bool,
    pub blocked: bool,
    pub used_by: Option<String>,
}

impl design::results::Kept for Registration {
    type Owner = RegistrationOwner;
    const ENDS: design::results::Ends = design::results::Ends::UNDO_WHILE_FILES_MATCH;
    fn owner(&self) -> RegistrationOwner {
        RegistrationOwner {
            package: self.copy.module.id,
            campaign: self.campaign.as_ref().map(|campaign| campaign.id),
        }
    }
}

pub struct RegistrationCheck {
    pub sources: Vec<(RegistrationOwner, bool)>,
    pub manifests: Vec<Entry>,
    pub campaigns: Vec<Campaign>,
}

impl design::results::Reconcile for Registration {
    type With = RegistrationCheck;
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
    pub fn lock(&self) -> Option<design::outcome::Sentence> {
        if self.blocked {
            Some(crate::content_workspace::UNDO_ENDED_REASON)
        } else {
            self.used_by.as_deref().map(used_reason)
        }
    }
}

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

pub const PACKAGE_LIST_UNSAFE: &str = "The campaign’s package list has a form Splat cannot change safely, so Undo changed nothing. Remove this package from the list by hand, then undo.";

pub fn used_reason(campaign: &str) -> design::outcome::Sentence {
    splat::sentence!(
        "{} uses this package. Remove it from {} first, then undo.",
        campaign,
        campaign
    )
}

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
        (None, None, Some(link)) => content::formats::Readable::new(manifests)
            .resolve(link, |_| true)
            .ok(),
        (None, None, None) => None,
    }
}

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
        let links: Vec<&str> = document
            .selections
            .iter()
            .filter(|selection| {
                chosen_package(&selection.package, manifests) == Some(self.copy.module.id)
            })
            .filter_map(|selection| selection.package.link.as_deref())
            .collect();
        let text = without_package_lines(&document.text, self.copy.module.id, &links);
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

pub struct RostersUse {
    pub owner: RegistrationOwner,
    pub edits: crate::content_workspace::ContentEdits,
    pub blocked: bool,
}

impl design::results::Kept for RostersUse {
    type Owner = RegistrationOwner;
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

pub struct LetGo {
    pub note: Note,
    pub used: bool,
    pub chosen: bool,
    pub campaign: Option<Option<Uuid>>,
}

#[derive(Clone)]
pub struct LinkOffer {
    pub owner: Uuid,
    pub source: OfferSource,
    pub old: String,
    pub new: String,
}

fn rename_names<'a>(name: &'a str, path: &'a str) -> impl Iterator<Item = &'a str> {
    std::iter::once(name).chain(Path::new(path).file_stem().and_then(|stem| stem.to_str()))
}

impl LinkOffer {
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

    pub fn source_unchanged(&self) -> bool {
        note_path(&self.source.root, &self.source.path)
            .is_ok_and(|path| fs::read_to_string(path).is_ok_and(|text| text == self.source.text))
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LinkOwner {
    pub id: Uuid,
    pub root: PathBuf,
}

design::results::result_scope!(LinkOwner, root: Path);

impl design::results::Kept for LinkOffer {
    type Owner = LinkOwner;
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

#[derive(Clone, PartialEq)]
pub struct OfferSource {
    pub root: PathBuf,
    pub path: String,
    pub text: String,
}

pub struct LinkResult {
    pub owner: Uuid,
    pub source: OfferSource,
    pub edits: crate::link_rename::LinkEdits,
    pub old: String,
    pub new: String,
}

impl design::results::Kept for LinkResult {
    type Owner = LinkOwner;
    const ENDS: design::results::Ends = design::results::Ends::UNDO_WHILE_FILES_MATCH;
    fn owner(&self) -> LinkOwner {
        LinkOwner {
            id: self.owner,
            root: self.source.root.clone(),
        }
    }
}

#[derive(Default)]
pub struct ReaderResults {
    pub package_use: bool,
    pub manifest: bool,
    pub identities: bool,
    pub locked: Option<&'static design::outcome::Sentence>,
}

impl ReaderResults {
    pub fn draft_lock<A>(&self, step: UndoStep, id: A) -> design::outcome::Undo<A> {
        let undo = step.pressed_as(id);
        match self.locked {
            Some(reason) => undo.blocked(reason.clone()),
            None => undo,
        }
    }
}

pub fn scope_notice_words(name: &str) -> Sentence {
    crate::sentence!("Scope is now All sources, to show {}.", name)
}

pub const PACKAGE_USE_RESULT: Sentence =
    crate::sentence!("Every entry in this package is now chosen for this campaign.");

pub static LINKS_NOT_CHANGED: Sentence = crate::sentence!(
    "No links were changed. This entry changed on disk since it was renamed. Reload from disk, then rename it again."
);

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

pub const DELETED_ON_DISK: Sentence =
    crate::sentence!("This entry’s file was deleted on disk. Your draft is safe until you choose.");

pub const SAME_ENTRY: &str = "Same entry in two files";
pub const HEADING_DIFFERS: &str = "First heading differs";
pub const NEEDS_FIXING: &str = "Needs fixing";

pub fn row_line_without_fault(line: &str) -> String {
    let Some(mut rest) = line.strip_prefix(&format!("{} ", icons::WARN)) else {
        return line.to_owned();
    };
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

pub fn module_from_entries(path: PathBuf, entries: &[Entry]) -> Result<Module, String> {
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
    pub static FOLDER_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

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

pub struct CreatedPackage {
    pub module: Module,
    pub choice_failure: Option<(Uuid, String)>,
}

impl Campaigns {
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
        let module = write_module(path, name, namespace)?;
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
        Ok(CreatedPackage {
            module,
            choice_failure: choice.err(),
        })
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn create_module(path: &Path, name: &str, namespace: &str) -> Result<Module, String> {
    if let Some(problem) = package_path_problem(path, name, namespace) {
        return Err(problem.into());
    }
    write_module(path, name, namespace)
}

fn write_module(path: &Path, name: &str, namespace: &str) -> Result<Module, String> {
    fs::create_dir(path).map_err(splat_content::file_fault::on_make_folder(path))?;
    let text = note_text(name.trim(), "package", Some(namespace));
    #[allow(
        clippy::disallowed_methods,
        reason = "create the manifest of a new package"
    )]
    crate::file_act::save_entry(path, "Package.md", None, &text).inspect_err(|_| {
        let _ = fs::remove_dir(path);
    })?;
    local_module(path)
}

pub(crate) fn note_path_rule(relative: &str) -> Option<&'static str> {
    let relative = Path::new(relative);
    (relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_))))
    .then_some("Use a relative note path within the package.")
}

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

pub fn saved_note_matches(root: &Path, relative: &str, expected: &str) -> bool {
    read_disk(root, relative).is_ok_and(|on_disk| {
        on_disk.is_some_and(|text| splat_content::normalise_line_endings(&text) == expected)
    })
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

pub fn note_path_changed(root: &Path, relative: &str) -> bool {
    note_path(root, relative).is_err() && fs::symlink_metadata(root).is_ok()
}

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

    pub fn delete_reason(self) -> &'static str {
        match self {
            Self::File => "This file is read only. Make it writable, then delete it again.",
            Self::Folder => {
                "The campaign folder is read only. Make it writable, then delete the entry again."
            }
        }
    }
}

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
        let read = content::read_folder(&campaign.path);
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
    std::thread::scope(|scope| {
        scope.spawn(|| all.users());
        scope.spawn(|| all.subtitles());
        let _ = all.index();
    });
    Ok(all)
}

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
