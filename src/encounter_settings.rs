//! Campaign combat folders and the selected rules.

use crate::{
    content_workspace::{CampaignDocument, Catalogue, Closure, EntryRef},
    design::Tone,
    library::note_path,
    persistence::Campaign,
};
use serde_yaml_ng::Value;
pub use splat::content::formats::WEIGH_FOR_MOST;
use splat::content::formats::{WEIGH_FOR_CHARACTERS, WEIGH_FOR_LEVEL};
use splat::content::inspiration::{self, Inspiration};
use splat::content::{Entry, list_formats};
use splat_campaign::campaign::StorageFolder;
use splat_campaign::trackers::{IN_PLAY, rules_in_play};
use splat_content::file_fault::on_read;
use splat_session_records::encounter_run::RunFile;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};
use uuid::Uuid;

const MECHANIC: &str = "dnd2024:rules/combat_initiative";
const INITIATIVE_NOTE: &str = "Rules/Encounter Initiative.md";
pub use splat_combat::encounter_run::{Grouping, Initiative};
pub trait GroupingWords {
    fn label(self) -> &'static str;
    fn arrival_rule(self) -> &'static str;
}

impl GroupingWords for Grouping {
    fn label(self) -> &'static str {
        match self {
            Self::Identical => "In groups of identical NPCs (D&D default)",
            Self::Individual => "Individually",
            Self::BySide => "In one group per side",
            Self::Explicit => "In the encounter’s initiative groups",
        }
    }
    fn arrival_rule(self) -> &'static str {
        match self {
            Self::Identical => {
                "A group rolls once, with the first member’s bonus, even with different creatures."
            }
            Self::Individual => "Each member of a group rolls alone, by the campaign’s rule.",
            Self::BySide => {
                "A group takes the initiative its side already has. A side with none rolls once."
            }
            Self::Explicit => {
                "A group rolls once, with the first member’s bonus, as its own initiative group."
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct InspirationRule {
    pub id: Uuid,
    pub name: String,
    pub effect: Inspiration,
}
#[derive(Clone, Debug, PartialEq)]
pub struct FolderValue {
    raw: Value,
    problem: Option<String>,
}

impl FolderValue {
    pub fn as_str(&self) -> &str {
        self.raw.as_str().unwrap_or_default()
    }

    /// The value of the file, also one that is not a folder name.
    pub(crate) fn raw(&self) -> &Value {
        &self.raw
    }

    pub(crate) fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }
}

impl From<&str> for FolderValue {
    fn from(name: &str) -> Self {
        Self {
            raw: name.into(),
            problem: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CombatFolder {
    Runs,
    Encounters,
    Groups,
}

impl CombatFolder {
    pub const ALL: [Self; 3] = [Self::Runs, Self::Encounters, Self::Groups];

    pub fn label(self) -> &'static str {
        match self {
            Self::Runs => "Run folder",
            Self::Encounters => "Encounter folder",
            Self::Groups => "Group folder",
        }
    }

    fn default_name(self) -> &'static str {
        match self {
            Self::Runs => "Encounter Runs",
            Self::Encounters => "Encounters",
            Self::Groups => "Encounter Groups",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Runs => "splat_run_folder",
            Self::Encounters => "splat_encounter_folder",
            Self::Groups => "splat_group_folder",
        }
    }

    pub(crate) fn value(self, options: &Options) -> &FolderValue {
        match self {
            Self::Runs => &options.folder,
            Self::Encounters => &options.encounter_folder,
            Self::Groups => &options.group_folder,
        }
    }

    fn note_value(self, entry: &Entry) -> Value {
        entry
            .fields
            .get(self.key())
            .cloned()
            .unwrap_or_else(|| self.default_name().into())
    }

    fn read_note(self, entry: &Entry, campaign: &Campaign) -> FolderValue {
        let raw = self.note_value(entry);
        let problem = self
            .note_directory(campaign, &entry.path, raw.as_str().unwrap_or_default())
            .err();
        FolderValue { raw, problem }
    }

    pub(crate) fn note_directory(
        self,
        campaign: &Campaign,
        path: &str,
        words: &str,
    ) -> Result<String, String> {
        self.check_directory(campaign, words)
            .map_err(|why| format!("{path}: {why}"))
    }

    fn check_directory(self, campaign: &Campaign, words: &str) -> Result<String, String> {
        let path = Path::new(words.trim());
        let relative = if path.is_absolute() {
            path.strip_prefix(&campaign.path).unwrap_or(path)
        } else {
            path
        };
        let invalid = || {
            format!(
                "Choose a {} inside the campaign. It cannot be hidden or inside Campaign Package.",
                self.label().to_lowercase()
            )
        };
        let mut parts = Vec::new();
        for part in relative.components() {
            match part {
                std::path::Component::Normal(name)
                    if !name.as_encoded_bytes().starts_with(b".") =>
                {
                    parts.push(name.to_str().ok_or_else(invalid)?)
                }
                std::path::Component::CurDir => (),
                _ => return Err(invalid()),
            }
        }
        let folder = parts.join("/");
        if folder.is_empty() || crate::character::campaign_package::in_folder(&folder) {
            return Err(invalid());
        }
        let full = note_path(&campaign.path, &folder)?;
        match fs::metadata(full) {
            Ok(meta) if meta.is_dir() => (),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            _ => return Err(invalid()),
        }
        Ok(folder)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub folder: FolderValue,
    pub encounter_folder: FolderValue,
    pub group_folder: FolderValue,
    pub rules: Rules,
    // The selected rule may come from a package. Only the campaign note is writable.
    selected_initiative: SelectedInitiative,
    initiative_text: Result<Option<Arc<str>>, BlockedInitiative>,
}

#[derive(Clone, Debug, PartialEq)]
enum SelectedInitiative {
    Default,
    Rule {
        id: Uuid,
        value: Initiative,
        source: String,
    },
    Invalid(BlockedInitiative),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BlockedInitiative {
    pub unread_line: Option<usize>,
    pub reason: String,
    pub repair: &'static str,
    pub tone: Tone,
}

/// Save may create a missing rule. It cannot fix a duplicate ID or a damaged file.
fn initiative_text(
    catalogue: &Catalogue,
    entry: &Entry,
) -> Result<Option<Arc<str>>, BlockedInitiative> {
    let Some(files) = &catalogue.campaign_files else {
        return Ok(None);
    };
    let unread_line = if chosen(entry, MECHANIC).is_none() {
        list_formats::rule_choice_line(entry, MECHANIC)
    } else {
        None
    };
    let blocked = |reason, repair, tone| BlockedInitiative {
        unread_line,
        reason,
        repair,
        tone,
    };
    let path = INITIATIVE_NOTE;
    // A note in another campaign is hidden. Its path is still taken.
    if let Err(why) = files.other_campaigns.check_destination(path) {
        let repair = "Restore the Rules folder to this campaign before changing initiative.";
        return Err(blocked(why, repair, Tone::Error));
    }
    let restore = "Restore the rule or move the file before changing initiative.";
    if files.is_plain_note(path) {
        return Err(blocked(
            format!("Splat reads {path} as a plain note."),
            restore,
            Tone::Error,
        ));
    }
    let repair = "Repair the rule in Library before changing initiative.";
    if files.errors.iter().any(|error| error.path == path) {
        return Err(blocked(
            format!("{path} cannot be read."),
            repair,
            Tone::Error,
        ));
    }
    let note = files.note(path);
    if let Some(rule) = note
        && let Some(fault) = catalogue.unreadable.get(&rule.id)
        && fault.copies > 1
    {
        return Err(blocked(fault.word.clone(), repair, Tone::Warning));
    }
    let Some(text) = files.shared_text(path) else {
        return Ok(None);
    };
    if !note.is_some_and(|note| {
        note.kind == "rule" && note.fields.get("splat_run_settings") == Some(&true.into())
    }) {
        return Err(blocked(
            format!("{path} holds another note."),
            restore,
            Tone::Error,
        ));
    }
    // Save replaces an unread choice even on a party-only edit. Try that repair
    // in memory first, including the parameters the form leaves alone.
    if unread_line.is_some() {
        Options::default()
            .initiative_note(Some(&text))
            .map_err(|why| blocked(format!("{path}: {why}"), repair, Tone::Error))?;
    }
    Ok(Some(text))
}

impl Default for Options {
    fn default() -> Self {
        Self {
            folder: CombatFolder::Runs.default_name().into(),
            encounter_folder: CombatFolder::Encounters.default_name().into(),
            group_folder: CombatFolder::Groups.default_name().into(),
            rules: Rules::default(),
            selected_initiative: SelectedInitiative::Default,
            initiative_text: Ok(None),
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Rules {
    /// The form edits these fields. New fights must use `Options::initiative`.
    pub(crate) initiative: Initiative,
    pub inspiration_rules: Vec<InspirationRule>,
    pub inspiration_choice: Option<Uuid>,
    pub house_rules: Vec<(Uuid, String)>,
    pub in_play: Result<Vec<Uuid>, String>,
    pub weigh_for: Option<crate::difficulty::Stated>,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            initiative: Initiative::default(),
            inspiration_rules: Vec::new(),
            inspiration_choice: None,
            house_rules: Vec::new(),
            in_play: Ok(Vec::new()),
            weigh_for: None,
        }
    }
}

fn read_weigh_for(fields: &splat::content::Fields) -> Option<crate::difficulty::Stated> {
    let (count, level) = splat::content::formats::fallback_party(fields).ok()??;
    Some(crate::difficulty::Stated { count, level })
}

fn to_yaml(value: impl serde::Serialize) -> Result<Value, String> {
    serde_yaml_ng::to_value(value).map_err(|error| error.to_string())
}

/// The choice of `mechanic` in the campaign file.
fn chosen<'a>(entry: &'a Entry, mechanic: &str) -> Option<&'a Value> {
    entry.fields.get("splat_rule_choices")?.get(mechanic)
}

fn choice(id: Uuid, name: &str) -> Result<Value, String> {
    to_yaml(EntryRef {
        id: Some(id),
        key: None,
        link: Some(name.into()),
    })
}

/// A proposed repair must pass the same checks as the selected rule.
fn read_initiative(value: Option<&Value>) -> Result<Initiative, String> {
    let bad = |key: &str, value: Option<&Value>| match value {
        Some(value) => {
            let shown = splat::content::yaml::words(value).unwrap_or_default();
            format!("Splat cannot use “{}” for “{key}”.", shown.trim())
        }
        None => format!("The initiative rule has no “{key}”."),
    };
    let params = value.and_then(|rule| rule.get("parameters"));
    let params = params
        .and_then(Value::as_mapping)
        .ok_or_else(|| bad("parameters", params))?;
    let invalid = |key: &str| bad(key, params.get(key));
    let word = |key: &str| {
        params
            .get(key)
            .map(|v| v.as_str().ok_or_else(|| invalid(key)))
            .transpose()
    };
    let grouping = if let Some(grouping) = params.get("grouping") {
        serde_yaml_ng::from_value(grouping.clone()).map_err(|_| invalid("grouping"))?
    } else {
        match word("identical_monster_group")? {
            Some("one_shared_roll") => Grouping::Identical,
            Some(_) => return Err(invalid("identical_monster_group")),
            None => return Err(invalid("grouping")),
        }
    };
    let roster_ties = match word("tie")? {
        None | Some("core_rule") => false,
        Some("roster") => true,
        _ => {
            return Err(format!(
                "The selected initiative tie rule is not supported. {}",
                invalid("tie")
            ));
        }
    };
    let dead_keep_turns = match word("monsters_at_0_hp")? {
        None | Some("leave_order") => false,
        Some("keep_turns") => true,
        _ => return Err(invalid("monsters_at_0_hp")),
    };
    if word("within_group")?.is_some_and(|value| !["roster", "controller"].contains(&value)) {
        return Err(invalid("within_group"));
    }
    Ok(Initiative {
        grouping,
        roster_ties,
        dead_keep_turns,
    })
}

fn patch_settings(
    document: &CampaignDocument,
    fields: &[(&str, Option<Value>)],
) -> Result<String, String> {
    splat::content::formats::patch_model(&document.text, fields)
        .map_err(|why| format!("{}: {why}", document.path))
}

/// The switches and the first tracker share the reference list. A new row goes below the
/// rows that are there, and these stay as the DM wrote them.
fn set_in_play(path: &str, text: &str, ids: &[Uuid]) -> Result<String, String> {
    use splat::content::formats;
    let in_manifest = |why| format!("{path}: {why}");
    let entry = Entry::parse(path, text).map_err(in_manifest)?;
    let list = entry.fields.get(IN_PLAY);
    let previous = rules_in_play(&entry)?;
    if previous == ids {
        return Ok(text.to_owned());
    }
    if (1..previous.len()).any(|at| previous[..at].contains(&previous[at])) {
        return Err(format!(
            "{path}: “{IN_PLAY}” lists the same rule twice. Keep one copy first."
        ));
    }
    let old = list.and_then(Value::as_sequence);
    let row = |id: &Uuid| match previous.iter().position(|old| old == id) {
        Some(at) => old.map(|rows| rows[at].clone()),
        None => Some(splat::content::map([("id", id.to_string().into())])),
    };
    let rows: Vec<_> = ids.iter().filter_map(row).collect();
    let value = (!rows.is_empty()).then_some(Value::Sequence(rows));
    if let (true, Some(new), Some(value)) = (list.is_some(), ids.strip_prefix(&*previous), &value)
        && let Some(done) = formats::add_rows(&entry, text, new.len(), (IN_PLAY, value))
    {
        return done.map_err(in_manifest);
    }
    formats::patch_model(text, &[(IN_PLAY, value)]).map_err(in_manifest)
}

impl Rules {
    pub(crate) fn switched_on(&self, id: Uuid) -> Option<bool> {
        Some(self.in_play.as_ref().ok()?.contains(&id))
    }

    pub fn inspiration(&self) -> Option<Inspiration> {
        let rule = match self.inspiration_rules.as_slice() {
            [only] => Some(only),
            rules => rules
                .iter()
                .find(|rule| Some(rule.id) == self.inspiration_choice),
        };
        rule.map(|rule| rule.effect)
    }
}
impl Options {
    pub fn load(campaign: &Campaign, catalogue: &Catalogue) -> Result<Self, String> {
        let document = CampaignDocument::load(campaign)?;
        let closure = catalogue.closure(&document.selections, campaign.id);
        Self::from_document(campaign, catalogue, &document, &closure)
    }

    pub(crate) fn from_document(
        campaign: &Campaign,
        catalogue: &Catalogue,
        document: &CampaignDocument,
        closure: &Closure,
    ) -> Result<Self, String> {
        let mut entry = Entry::parse(&document.path, &document.text)?;
        list_formats::resolve(&mut entry, catalogue.links(), &document.text);
        Self::read(&entry, campaign, catalogue, closure)
    }

    fn read(
        entry: &Entry,
        campaign: &Campaign,
        catalogue: &Catalogue,
        closure: &Closure,
    ) -> Result<Self, String> {
        let raw = CombatFolder::Runs.note_value(entry);
        let problem = run_directory(raw.as_str().unwrap_or_default(), campaign)
            .err()
            .map(|why| format!("{}: {why}", entry.path));
        let folder = FolderValue { raw, problem };
        let mut result = Self {
            folder,
            encounter_folder: CombatFolder::Encounters.read_note(entry, campaign),
            group_folder: CombatFolder::Groups.read_note(entry, campaign),
            initiative_text: initiative_text(catalogue, entry),
            ..Default::default()
        };
        if let Some(reference) = chosen(entry, MECHANIC) {
            let reference: EntryRef =
                serde_yaml_ng::from_value(reference.clone()).map_err(|e| e.to_string())?;
            let note = &catalogue.entries[&catalogue.resolve_ref(&reference)?];
            let rule = &note.entry;
            let source = if note.private {
                rule.path.clone()
            } else {
                format!("{} · {}", catalogue.package_label(note.owner), rule.path)
            };
            result.selected_initiative = match read_initiative(rule.fields.get("splat_rule")) {
                Ok(value) => {
                    result.rules.initiative = value.clone();
                    SelectedInitiative::Rule {
                        id: rule.id,
                        value,
                        source,
                    }
                }
                Err(why) => SelectedInitiative::Invalid(BlockedInitiative {
                    unread_line: None,
                    reason: format!("{source}: {why}"),
                    repair: "Fix the selected initiative rule before starting a new fight.",
                    tone: Tone::Error,
                }),
            };
        }
        result.rules.inspiration_rules = inspiration_rules(campaign, catalogue, closure);
        result.rules.house_rules = house_rule_notes(campaign, catalogue, closure);
        result.rules.in_play = rules_in_play(entry);
        result.rules.weigh_for = read_weigh_for(&entry.fields);
        for id in result.rules.in_play.iter().flatten() {
            if !result.rules.house_rules.iter().any(|(note, _)| note == id) {
                result
                    .rules
                    .house_rules
                    .push((*id, format!("{id} (not found)")));
            }
        }
        result.rules.inspiration_choice = chosen_inspiration(
            chosen(entry, inspiration::CHOICE),
            catalogue,
            &result.rules.inspiration_rules,
        );
        Ok(result)
    }
    pub fn directory(&self, campaign: &Campaign) -> Result<PathBuf, String> {
        run_directory(self.folder.as_str(), campaign)
    }

    /// An unread choice can use the default. A selected rule with bad parameters cannot.
    pub(crate) fn initiative(&self) -> Result<&Initiative, &BlockedInitiative> {
        match &self.selected_initiative {
            SelectedInitiative::Invalid(fault) => Err(fault),
            _ => Ok(&self.rules.initiative),
        }
    }

    pub(crate) fn blocked_initiative(&self) -> Option<&BlockedInitiative> {
        self.initiative()
            .err()
            .or_else(|| self.initiative_text.as_ref().err())
    }

    /// The note supplying the current value can differ from the one Save writes.
    pub(crate) fn initiative_source(&self) -> Option<&str> {
        match &self.selected_initiative {
            SelectedInitiative::Rule { source, .. } => Some(source),
            _ => None,
        }
    }

    /// A bad destination alone does not hide the saved value.
    pub(crate) fn unread_initiative(&self) -> bool {
        self.initiative().is_err()
            || self
                .initiative_text
                .as_ref()
                .is_err_and(|fault| fault.unread_line.is_some())
    }

    pub(crate) fn can_repair_choice(&self, line: usize) -> bool {
        self.blocked_initiative()
            .is_none_or(|fault| fault.unread_line != Some(line))
    }

    /// Only the three fields on the form belong to a later edit of the rule.
    fn initiative_note(&self, text: Option<&str>) -> Result<(Uuid, String), String> {
        let Initiative {
            grouping,
            roster_ties,
            dead_keep_turns,
        } = self.rules.initiative;
        let (within, tie) = match roster_ties {
            true => ("roster", "roster"),
            false => ("controller", "core_rule"),
        };
        let at_zero = if dead_keep_turns {
            "keep_turns"
        } else {
            "leave_order"
        };
        if let Some(text) = text {
            let rule = Entry::parse(INITIATIVE_NOTE, text)?;
            let mut value = rule.fields["splat_rule"].clone();
            let params = value
                .get_mut("parameters")
                .and_then(Value::as_mapping_mut)
                .ok_or("Check the initiative rule’s parameters.")?;
            let was = match &self.selected_initiative {
                SelectedInitiative::Rule { id, value, .. } if *id == rule.id => Some(value),
                _ => None,
            };
            let mut set = |key: &str, new: Value| {
                if params.get(key).is_some_and(|old| !old.is_string()) {
                    return Err(format!("Check {key} in the initiative rule."));
                }
                params.insert(key.into(), new);
                Ok(())
            };
            if was.is_none_or(|old| old.grouping != grouping) {
                set("grouping", to_yaml(grouping)?)?;
            }
            if was.is_none_or(|old| old.roster_ties != roster_ties) {
                set("tie", tie.into())?;
            }
            if was.is_none_or(|old| old.dead_keep_turns != dead_keep_turns) {
                set("monsters_at_0_hp", at_zero.into())?;
            }
            read_initiative(Some(&value))?;
            let text = splat::content::formats::patch_model(text, &[("splat_rule", Some(value))])?;
            return Ok((rule.id, text));
        }

        let rule_id = Uuid::new_v4();
        let value = to_yaml(serde_json::json!({
            "mechanic": MECHANIC,
            "mode": "replace",
            "implementation": "splat:manual_initiative",
            "parameters": {
                "grouping": grouping,
                "within_group": within,
                "tie": tie,
                "monsters_at_0_hp": at_zero,
                "group_bonus": "first_npc_in_roster",
            },
        }))?;
        let source = format!(
            "---\nsplat_schema: 2\nsplat_id: {rule_id}\nsplat_kind: rule\nsplat_name: Campaign initiative\nsplat_run_settings: true\nsplat_rule: {{}}\n---\n\nNPC group rolls use the first NPC in roster order as the group's initiative bonus and roll mode. Player initiative is entered separately.\n"
        );
        let rule = splat::content::formats::patch_model(
            &source,
            &[
                ("splat_rule", Some(value)),
                (
                    "splat_requires_mechanics",
                    Some(vec![Value::from("splat:manual_initiative")].into()),
                ),
            ],
        )?;
        Ok((rule_id, rule))
    }

    pub fn save(&self, campaign: &Campaign, baseline: &str) -> Result<(), String> {
        let document = document_at(campaign, baseline)?;
        let entry = Entry::parse(&document.path, &document.text)?;
        let mut changes = Vec::new();
        let mut choices = entry
            .fields
            .get("splat_rule_choices")
            .and_then(Value::as_mapping)
            .cloned()
            .unwrap_or_default();
        // A missing choice means the default. Repair only an unread choice with a usable note.
        let write_rule = match &self.selected_initiative {
            SelectedInitiative::Rule { value, .. } => value != &self.rules.initiative,
            SelectedInitiative::Invalid(fault) => {
                if self.rules.initiative != Initiative::default() {
                    return Err(fault.reason.clone());
                }
                false
            }
            SelectedInitiative::Default => {
                self.rules.initiative != Initiative::default()
                    || list_formats::rule_choice_line(&entry, MECHANIC)
                        .is_some_and(|line| self.can_repair_choice(line))
            }
        };
        if write_rule {
            let text = self
                .initiative_text
                .as_ref()
                .map_err(|blocked| blocked.reason.clone())?
                .as_deref();
            let path = note_path(&campaign.path, INITIATIVE_NOTE)?;
            let (id, rule) = self
                .initiative_note(text)
                .map_err(|why| format!("{INITIATIVE_NOTE}: {why}"))?;
            if !matches!(self.selected_initiative, SelectedInitiative::Rule { id: old, .. } if old == id)
            {
                choices.insert(MECHANIC.into(), choice(id, "Campaign initiative")?);
            }
            changes.push(crate::file_batch::Change::text(path, text, Some(&rule)));
        }
        choices.remove(inspiration::CHOICE);
        let rules = &self.rules.inspiration_rules;
        let mut offered = rules.iter().filter(|_| rules.len() > 1);
        if let Some(rule) = offered.find(|rule| Some(rule.id) == self.rules.inspiration_choice) {
            choices.insert(inspiration::CHOICE.into(), choice(rule.id, &rule.name)?);
        }
        let mut fields = vec![("splat_rule_choices", Some(choices.into()))];
        if self.folder.problem().is_none() {
            self.directory(campaign)?;
            let folder = self.folder.as_str().trim();
            fields.push((CombatFolder::Runs.key(), Some(folder.into())));
        }
        let was = read_weigh_for(&entry.fields);
        type Part = fn(crate::difficulty::Stated) -> u64;
        let parts: [(_, Part); 2] = [
            (WEIGH_FOR_CHARACTERS, |party| party.count),
            (WEIGH_FOR_LEVEL, |party| party.level),
        ];
        for (key, part) in parts {
            let now = self.rules.weigh_for.map(part);
            if was.map(part) != now {
                fields.push((key, now.map(Value::from)));
            }
        }
        let mut text = patch_settings(&document, &fields)?;
        if let Ok(ids) = &self.rules.in_play {
            text = set_in_play(&document.path, &text, ids)?;
        }
        changes.push(crate::file_batch::Change::text(
            note_path(&campaign.path, &document.path)?,
            document.baseline.as_deref(),
            Some(&text),
        ));
        campaign.check_files(changes.iter().map(|change| change.path.as_path()))?;
        crate::file_batch::apply(&changes)
    }
}

pub fn run_directory(folder: &str, campaign: &Campaign) -> Result<PathBuf, String> {
    campaign.storage_folder(folder, StorageFolder::Runs)
}

pub(crate) fn runs_left(from: &Path, to: &Path) -> Result<ReviewedRuns, String> {
    let mut runs = ReviewedRuns::default();
    if same_folder(from, to) || !from.try_exists().map_err(on_read(from))? {
        return Ok(runs);
    }
    for file in fs::read_dir(from).map_err(on_read(from))? {
        let file = file.map_err(on_read(from))?;
        match RunFile::classify(&file).map_err(on_read(from))? {
            Some(RunFile::Regular) => runs.record(file.path(), None),
            Some(RunFile::Link) => runs.record_link(file.path()),
            Some(RunFile::Other) | None => {}
        }
    }
    Ok(runs)
}

pub(crate) fn same_folder(from: &Path, to: &Path) -> bool {
    from == to
        || fs::canonicalize(to)
            .is_ok_and(|target| fs::canonicalize(from).is_ok_and(|old| old == target))
}

#[derive(Default)]
pub(crate) struct ReviewedRuns {
    files: BTreeMap<PathBuf, Option<crate::file_batch::Print>>,
    links: BTreeSet<PathBuf>,
}

impl ReviewedRuns {
    pub(crate) fn record(&mut self, path: PathBuf, print: Option<crate::file_batch::Print>) {
        self.files.insert(path, print);
    }

    pub(crate) fn record_link(&mut self, path: PathBuf) {
        self.links.insert(path);
    }

    pub(crate) fn links(&self) -> &BTreeSet<PathBuf> {
        &self.links
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.files.is_empty() && self.links.is_empty()
    }

    pub(crate) fn check(&self, from: &Path, target: &Path) -> Result<(), String> {
        let now = runs_left(from, target)?;
        if now.links != self.links || !now.files.keys().eq(self.files.keys()) {
            return Err("The run folder changed. Review its files before moving fights.".into());
        }
        Ok(())
    }
}

pub(crate) fn move_runs(
    folder: &str,
    old: &str,
    campaign: &Campaign,
    baseline: &str,
    review: &ReviewedRuns,
) -> Result<Option<String>, String> {
    let target = run_directory(folder, campaign)?;
    let source_folder = run_directory(old, campaign)?;
    review.check(&source_folder, &target)?;
    fs::create_dir_all(&target).map_err(splat_content::file_fault::on_make_folder(&target))?;
    let mut copied = Vec::new();
    let result = (|| {
        for (source, print) in &review.files {
            let Some(print) = print else {
                if splat_combat::encounter_run::read_saved(source, campaign.id).is_ok() {
                    return Err(format!(
                        "{} is now a save of this campaign. Review the run folder again.",
                        source.display()
                    ));
                }
                continue;
            };
            let destination = target.join(source.file_name().ok_or("Invalid run file name")?);
            let bytes =
                crate::file_batch::read_for_removal(source, print).map_err(|why| match why {
                    crate::file_batch::Refusal::Changed => {
                        format!("{} changed. Review the run folder again.", source.display())
                    }
                    _ => why.words(source),
                })?;
            // The one write path: a first creation, refused where a file has the path.
            crate::file_batch::write(&destination, None, &bytes).map_err(|why| {
                let why = why.words(&destination);
                format!("Could not move fights. No existing file was replaced: {why}")
            })?;
            copied.push((source.clone(), destination, bytes));
        }
        review.check(&source_folder, &target)?;
        save_folder(CombatFolder::Runs, folder, campaign, baseline)
    })();
    // Each copy and each source goes only while it holds the bytes this move read
    // (`file_batch::write`, the one conditional write).
    use crate::file_batch::remove_copied;
    let manifest = match result {
        Ok((_, manifest)) => manifest,
        Err(error) => {
            for (source, destination, bytes) in &copied {
                // A copy that changed since this move made it stays, with its words.
                drop(remove_copied(destination, source, bytes));
            }
            return Err(error);
        }
    };
    if copied.is_empty() {
        return Ok(None);
    }
    for folder in [
        target.as_path(),
        manifest.parent().unwrap_or(&campaign.path),
    ] {
        if let Err(error) = crate::file_batch::sync_folder(folder) {
            return Ok(Some(format!(
                "Splat copied the fights and kept the originals. The system could not confirm changes in {}. {}",
                splat_content::file_fault::shown(folder),
                splat_content::file_fault::cause(&error)
            )));
        }
    }
    let mut warnings = Vec::new();
    for (source, destination, bytes) in copied {
        if fs::read(&destination).ok().as_deref() != Some(bytes.as_slice()) {
            warnings.push(format!(
                "{} stays in the old folder: its copy in the new folder is gone or changed.",
                source.display()
            ));
            continue;
        }
        match remove_copied(&source, &destination, &bytes) {
            Ok(_) => {}
            Err(reason) => warnings.push(reason.words(&source)),
        }
    }
    Ok((!warnings.is_empty())
        .then(|| format!("Settings saved and fights copied. {}", warnings.join(" "))))
}

fn document_at(campaign: &Campaign, baseline: &str) -> Result<CampaignDocument, String> {
    let document = CampaignDocument::load(campaign)?;
    if document.text != baseline {
        let reload = crate::design::RELOAD;
        return Err(format!(
            "Campaign settings changed on disk. {reload}, then save."
        ));
    }
    Ok(document)
}

pub fn save_folder(
    kind: CombatFolder,
    folder: &str,
    campaign: &Campaign,
    baseline: &str,
) -> Result<(String, PathBuf), String> {
    match kind {
        CombatFolder::Runs => run_directory(folder, campaign).map(drop)?,
        CombatFolder::Encounters | CombatFolder::Groups => {
            kind.check_directory(campaign, folder)?;
        }
    }
    let change = (kind.key(), Some(folder.trim().into()));
    let document = document_at(campaign, baseline)?;
    let text = patch_settings(&document, &[change])?;
    let change = crate::file_batch::Change::text(
        note_path(&campaign.path, &document.path)?,
        document.baseline.as_deref(),
        Some(&text),
    );
    crate::file_batch::apply(std::slice::from_ref(&change))?;
    Ok((text, change.path))
}

fn chosen_inspiration(
    saved: Option<&Value>,
    catalogue: &Catalogue,
    rules: &[InspirationRule],
) -> Option<Uuid> {
    let reference = serde_yaml_ng::from_value::<EntryRef>(saved?.clone()).ok()?;
    let id = catalogue.resolve_ref(&reference).ok()?;
    rules.iter().any(|rule| rule.id == id).then_some(id)
}

const HOUSE_RULE_NOTE: &str = "House rules";

pub fn house_rule_note_text(id: Uuid, name: &str) -> String {
    format!(
        "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: rule\nsplat_name: {name}\n---\n\n\
# {name}\n\n\
Trackers for this campaign.\n\n\
> [!note]- Splat data (edit in Splat)\n\
> <!-- splat:yaml path=splat_members -->\n\
> \n\
> ```yaml\n\
> trackers:\n\
>   renown:\n\
>     name: Renown\n\
>     start: 0\n\
>     min: 0\n\
>     pin: true\n\
>     quick:\n\
>     - label: Good deed\n\
>       add: 1\n\
>     - label: Bad deed\n\
>       add: -1\n\
> ```\n\
> \n\
> <!-- splat:yaml path=splat_rule -->\n\
> \n\
> ```yaml\n\
> mechanic: campaign:house_rules\n\
> mode: augment\n\
> implementation: {implementation}\n\
> parameters: {{}}\n\
> ```\n",
        implementation = splat_campaign::trackers::IMPLEMENTATION,
    )
}

#[derive(Clone, Debug)]
pub struct MadeRule {
    pub entry: Entry,
    pub act: crate::file_batch::FileAct,
}

pub fn make_house_rule_note(
    campaign: &Campaign,
    members: Option<Value>,
) -> Result<MadeRule, String> {
    let id = crate::hermetic::new_uuid();
    let path = |name: &str| note_path(&campaign.path, &format!("{name}.md"));
    let taken = |name: &str| path(name).is_ok_and(|path| path.exists());
    let name = crate::encounters::matching_name(HOUSE_RULE_NOTE, taken);
    let note = path(&name)?;
    let mut note_text = house_rule_note_text(id, &name);
    if let Some(members) = members {
        note_text =
            splat::content::formats::patch_model(&note_text, &[("splat_members", Some(members))])?;
    }
    let document = CampaignDocument::load(campaign)?;
    let entry = Entry::parse(&document.path, &document.text)?;
    let mut in_play = rules_in_play(&entry)?;
    in_play.push(id);
    let manifest_after = set_in_play(&document.path, &document.text, &in_play)?;
    let manifest = note_path(&campaign.path, &document.path)?;
    let entry = Entry::parse(&format!("{name}.md"), &note_text)?;
    let act = crate::file_batch::FileAct::write(vec![
        crate::file_batch::Change::text(note, None, Some(&note_text)),
        crate::file_batch::Change::text(
            manifest,
            document.baseline.as_deref(),
            Some(&manifest_after),
        ),
    ])?;
    Ok(MadeRule { entry, act })
}

fn house_rule_notes(
    campaign: &Campaign,
    catalogue: &Catalogue,
    closure: &Closure,
) -> Vec<(Uuid, String)> {
    let contracts = [splat_campaign::trackers::IMPLEMENTATION];
    let rules = rules_in_use(campaign, catalogue, closure, &contracts);
    let notes = rules.filter(|(_, _, entry)| splat_campaign::trackers::is_house_rule_note(entry));
    let mut notes: Vec<_> = notes
        .map(|(id, _, entry)| (id, entry.name.clone()))
        .collect();
    notes.sort_by_key(|(_, name)| name.to_lowercase());
    notes
}

fn rules_in_use<'a>(
    campaign: &'a Campaign,
    catalogue: &'a Catalogue,
    closure: &'a Closure,
    contracts: &'a [&str],
) -> impl Iterator<Item = (Uuid, bool, &'a Entry)> {
    let named = |name: &&str| catalogue.rules.get(*name);
    let rules = contracts.iter().filter_map(named).flatten();
    rules.filter_map(move |id| {
        let e = catalogue.entries.get(id)?;
        let own = e.private && e.owner == campaign.id;
        (own || closure.direct.contains(id) || closure.required.contains_key(id))
            .then_some((*id, own, &e.entry))
    })
}

pub fn xp_budgets(
    campaign: &Campaign,
    catalogue: &Catalogue,
    closure: &Closure,
) -> Option<crate::difficulty::Budgets> {
    let tables: Vec<_> = rules_in_use(campaign, catalogue, closure, &[crate::difficulty::CONTRACT])
        .filter_map(|(_, own, entry)| {
            let rule = entry.fields.get("splat_rule")?;
            Some((own, crate::difficulty::Budgets::of_rule(rule)?))
        })
        .collect();
    let only = |own_only: bool| {
        let mut found = tables.iter().filter(|(own, _)| *own || !own_only);
        match (found.next(), found.next()) {
            (Some((_, table)), None) => Some(table.clone()),
            _ => None,
        }
    };
    only(false).or_else(|| only(true))
}

fn inspiration_rules(
    campaign: &Campaign,
    catalogue: &Catalogue,
    closure: &Closure,
) -> Vec<InspirationRule> {
    let contracts = [
        inspiration::REROLL_CONTRACT,
        inspiration::ADVANTAGE_CONTRACT,
    ];
    let mut rules: Vec<_> = rules_in_use(campaign, catalogue, closure, &contracts)
        .filter_map(|(id, _, entry)| {
            let effect = Inspiration::from_rule(entry.fields.get("splat_rule")?)?.ok()?;
            Some(InspirationRule {
                id,
                name: entry.name.clone(),
                effect,
            })
        })
        .collect();
    rules.sort_by_key(|rule| (rule.name.to_lowercase(), rule.id));
    rules
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;
    fn inspiration_note(root: &Path, name: &str, rule: &str) {
        fs::create_dir_all(root.join("Rules")).unwrap();
        let text = splat::content::formats::fixture(
            &format!("{name}.md"),
            &format!(
                "splat_id: {}\nsplat_kind: rule\nsplat_name: {name}\nsplat_rule: {rule}\n",
                Uuid::new_v4()
            ),
            &format!("\n# {name}\n"),
        )
        .unwrap();
        fs::write(root.join(format!("Rules/{name}.md")), text).unwrap();
    }

    /// The DM can write the list by hand. A switch works in each form. It stops only at a comment
    /// beside a rule that goes.
    #[test]
    fn a_house_rule_is_switched_in_every_form_of_the_list() {
        let dir = tempfile::tempdir().unwrap();
        campaign(dir.path());
        let plain = fs::read_to_string(dir.path().join("Campaign.md")).unwrap();
        let plain = plain + "\nsplat_in_play:\n- an example\n";
        let [a, b, c] = [1, 2, 3].map(Uuid::from_u128);
        let note = "# Keep until winter";
        for (list, then) in [
            (format!("\"splat_in_play\":\n- id: {a} {note}"), None),
            (format!("splat_in_play: [\n\t{{id: {a}}} {note}\n  ]"), None),
            (
                format!("splat_in_play: []{note}"),
                Some(format!("splat_in_play: {note}\n- id: {c}")),
            ),
            (
                format!("\"splat_in_play\":\n- id: {a}\n{note}\n- id: {b}"),
                Some(format!("\"splat_in_play\":\n- id: {c}\n{note}")),
            ),
            (
                format!("splat_in_play: [\n\t{{id: {a}}},\n{note}\n\t{{id: {b}}}\n  ]"),
                Some(format!("splat_in_play:\n- id: {c}\n{note}")),
            ),
        ] {
            let with = |list: &str| plain.replacen("\n---\n", &format!("\n{list}\n---\n"), 1);
            match (set_in_play("Campaign.md", &with(&list), &[c]), then) {
                (Ok(text), Some(then)) => assert_eq!(text, with(&then)),
                (Err(why), None) => {
                    let start = "Campaign.md: splat_in_play has a comment";
                    assert!(why.starts_with(start) && why.contains(note), "{why}");
                }
                (got, _) => panic!("{list}: {got:?}"),
            }
        }
        let list = format!("\"splat_in_play\":\n  - id: {a}\n");
        let text = |list: &str| {
            plain.replacen(
                "\n---\n",
                &format!("\n{list}  # My tags\ntags: [dnd]\n---\n"),
                1,
            )
        };
        let added = set_in_play("Campaign.md", &text(&list), &[a, c]).unwrap();
        assert_eq!(added, text(&format!("{list}  - id: {c}\n")));
        for (rows, has) in [
            (String::new(), vec![]),
            ("splat_in_play: []\n".into(), vec![]),
            ("splat_in_play:\n".into(), vec![]),
            (
                format!("splat_in_play:\n- id: {a}\n\n- id: '{b}'\n"),
                vec![a, b],
            ),
            (
                format!("splat_in_play:\n  - {{id: {a}}}\n  - {{id: {b}}}\n"),
                vec![a, b],
            ),
            (
                format!("splat_in_play: [{{id: {a}}}, {{id: {b}}}]\n"),
                vec![a, b],
            ),
            (
                format!("splat_in_play:\n- id: {a}\n  link: The keep\n- id: {b}\n"),
                vec![a, b],
            ),
            (
                format!("splat_in_play:\n- id: {a}\n# Until winter\n- id: {b}\n"),
                vec![a, b],
            ),
        ] {
            for after in ["", "# The end\ntags:\n- dnd\n"] {
                let text = plain.replacen("\n---\n", &format!("\n{rows}{after}---\n"), 1);
                let on = [has.clone(), vec![c]].concat();
                for want in [on, vec![b], vec![a], vec![b, a], vec![]] {
                    let adds = want.starts_with(&has);
                    let changed = set_in_play("Campaign.md", &text, &want);
                    let marks = |text: &str| text.matches("# Until winter").count();
                    assert_eq!(changed.as_deref().map(marks), Ok(marks(&text)));
                    let changed = changed.unwrap_or_else(|why| panic!("{rows}{want:?}: {why}"));
                    let entry = Entry::parse("Campaign.md", &changed).unwrap();
                    let list = entry.fields.get("splat_in_play");
                    assert_eq!(splat_campaign::trackers::read_in_play(list).unwrap(), want);
                    let linked = format!("{list:?}").contains("The keep");
                    assert_eq!(
                        linked,
                        rows.contains("link") && want.contains(&a),
                        "{changed}"
                    );
                    let kept = !adds || !rows.contains("- ") || changed.contains(&rows);
                    assert!(kept && changed.contains(after), "{changed}");
                    assert!(changed.ends_with(plain.split_once("\n---\n").unwrap().1));
                }
            }
        }
    }

    #[test]
    fn no_inspiration_rule_comes_first() {
        assert_eq!(Options::default().rules.inspiration(), None);
        let (dir, campaign) = temp_campaign(campaign);
        let load = || {
            let catalogue = Catalogue::load(&[], Some(&campaign)).unwrap();
            Options::load(&campaign, &catalogue).unwrap().rules
        };
        assert_eq!(load().inspiration(), Some(Inspiration::Reroll));
        inspiration_note(
            dir.path(),
            "Inspiration",
            "{implementation: dnd2014:inspiration, parameters: {eligible: player_character, expend: {timing: when_making_d20_test, grants: advantage, applies_to: [attack_roll, saving_throw, ability_check]}}}",
        );
        let both = load();
        assert_eq!(both.inspiration_rules.len(), 2);
        assert_eq!(both.inspiration(), None, "two rules and no choice");
        let pick = |effect| {
            both.inspiration_rules
                .iter()
                .find(|rule| rule.effect == effect)
                .unwrap()
                .id
        };
        for effect in [Inspiration::Advantage, Inspiration::Reroll] {
            let chosen = Options {
                rules: Rules {
                    inspiration_choice: Some(pick(effect)),
                    ..both.clone()
                },
                ..Options::default()
            };
            let document = CampaignDocument::load(&campaign).unwrap();
            chosen.save(&campaign, &document.text).unwrap();
            assert_eq!(load().inspiration(), Some(effect));
            assert!(!dir.path().join("Rules/Encounter Initiative.md").exists());
        }
        let document = CampaignDocument::load(&campaign).unwrap();
        Options {
            rules: Rules {
                inspiration_choice: Some(pick(Inspiration::Advantage)),
                ..both.clone()
            },
            ..Options::default()
        }
        .save(&campaign, &document.text)
        .unwrap();
        fs::remove_file(dir.path().join("Rules/Inspiration.md")).unwrap();
        let left = load();
        assert_eq!(left.inspiration_choice, None);
        assert_eq!(left.inspiration(), Some(Inspiration::Reroll));
        let catalogue = Catalogue::load(&[], Some(&campaign)).unwrap();
        let document = CampaignDocument::load(&campaign).unwrap();
        let mut entry = Entry::parse(&document.path, &document.text).unwrap();
        let mut choices = serde_yaml_ng::Mapping::new();
        let saved = |id: Uuid| {
            serde_yaml_ng::to_value(EntryRef {
                id: Some(id),
                key: None,
                link: None,
            })
            .unwrap()
        };
        choices.insert(inspiration::CHOICE.into(), saved(Uuid::new_v4()));
        entry
            .fields
            .insert("splat_rule_choices".into(), choices.into());
        let closure = catalogue.closure(&document.selections, campaign.id);
        let read = Options::read(&entry, &campaign, &catalogue, &closure)
            .expect("a choice that is gone does not stop the load")
            .rules;
        assert_eq!(read.inspiration_choice, None);
        assert_eq!(read.inspiration(), Some(Inspiration::Reroll));
        let other = *catalogue
            .entries
            .keys()
            .find(|id| left.inspiration_rules.iter().all(|rule| rule.id != **id))
            .unwrap();
        assert_eq!(
            chosen_inspiration(Some(&saved(other)), &catalogue, &left.inspiration_rules),
            None
        );
    }

    #[test]
    fn the_xp_budget_comes_from_the_rules_the_campaign_uses() {
        let (dir, campaign) = temp_campaign(campaign);
        let budgets = || {
            let catalogue = Catalogue::load(&[], Some(&campaign)).unwrap();
            let document = CampaignDocument::load(&campaign).unwrap();
            let closure = catalogue.closure(&document.selections, campaign.id);
            xp_budgets(&campaign, &catalogue, &closure)
        };
        let party = |budgets| crate::difficulty::Scale {
            budgets,
            party: crate::difficulty::party_of(&[3; 5]),
            stated: None,
        };
        let rated = |budgets| party(budgets).weigh(&[], [Some(800)]).rating.unwrap();
        let package = budgets().expect("the package has the table");
        assert_eq!(rated(Some(package.clone())).budgets, [750, 1125, 2000]);
        let house = "{implementation: dnd2024:rules_combat_encounters_step_2_determine_your_xp_budget, parameters: {per_character_xp: [{level: 3, low: 200, moderate: 300, high: 500}]}}";
        inspiration_note(dir.path(), "House budget", house);
        assert_eq!(rated(budgets()).budgets, [1000, 1500, 2500]);
        inspiration_note(dir.path(), "Second budget", house);
        assert_eq!(budgets(), None);
        fs::remove_file(dir.path().join("Rules/Second budget.md")).unwrap();
        fs::remove_file(dir.path().join("Rules/House budget.md")).unwrap();
        assert_eq!(budgets(), Some(package));
    }

    use splat_content_ui::test_support::{temp_campaign, with_document};

    fn campaign(root: &Path) -> Campaign {
        let campaign = Campaign::local(Uuid::new_v4(), "Test", root);
        with_document(campaign)
    }

    impl Options {
        fn runs_left_in(&self, old: &Self, campaign: &Campaign) -> Result<Vec<PathBuf>, String> {
            let runs = runs_left(&old.directory(campaign)?, &self.directory(campaign)?)?;
            Ok(runs.files.into_keys().collect())
        }

        fn move_runs_and_save(
            &self,
            old: &Self,
            campaign: &Campaign,
            baseline: &str,
        ) -> Result<Option<String>, String> {
            let mut review = ReviewedRuns::default();
            for path in self.runs_left_in(old, campaign)? {
                let bytes = fs::read(&path).unwrap();
                review.record(path, Some(crate::file_batch::Print::of(&bytes)));
            }
            move_runs(
                self.folder.as_str(),
                old.folder.as_str(),
                campaign,
                baseline,
                &review,
            )
        }
    }

    #[test]
    fn folder_move_keeps_every_run_and_does_not_replace_a_destination() {
        let (_dir, campaign) = temp_campaign(campaign);
        let old = Options::default();
        let next = Options {
            folder: "Moved".into(),
            ..old.clone()
        };
        let source = old.directory(&campaign).unwrap();
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("run.json"), b"saved run").unwrap();
        fs::write(source.join("broken.json"), b"unreadable save").unwrap();
        let document = CampaignDocument::load(&campaign).unwrap();
        assert_eq!(next.runs_left_in(&old, &campaign).unwrap().len(), 2);
        let destination = next.directory(&campaign).unwrap();
        fs::create_dir_all(&destination).unwrap();
        fs::write(destination.join("run.json"), b"other run").unwrap();
        assert!(
            next.move_runs_and_save(&old, &campaign, &document.text)
                .is_err()
        );
        assert_eq!(
            fs::read(destination.join("run.json")).unwrap(),
            b"other run"
        );
        assert_eq!(fs::read(source.join("run.json")).unwrap(), b"saved run");
        assert!(!destination.join("broken.json").exists());
        fs::remove_file(destination.join("run.json")).unwrap();
        // A settings conflict leaves the old runs and removes the staged copies.
        let conflict = next.move_runs_and_save(&old, &campaign, "stale manifest");
        assert!(conflict.is_err());
        assert_eq!(fs::read(source.join("run.json")).unwrap(), b"saved run");
        assert!(!destination.join("run.json").exists());
        next.move_runs_and_save(&old, &campaign, &document.text)
            .unwrap();
        assert_eq!(
            fs::read(destination.join("run.json")).unwrap(),
            b"saved run"
        );
        assert_eq!(
            fs::read(destination.join("broken.json")).unwrap(),
            b"unreadable save"
        );
        assert!(!source.join("run.json").exists());
        let catalogue = Catalogue::load(&[], Some(&campaign)).unwrap();
        let loaded = Options::load(&campaign, &catalogue).unwrap();
        assert_eq!(
            (&loaded.folder, &loaded.rules.initiative),
            (&next.folder, &next.rules.initiative)
        );
    }

    #[test]
    fn settings_roundtrip_and_external_manifest_edits_are_preserved() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Campaign::local(Uuid::new_v4(), "Sample", dir.path());
        CampaignDocument::new(&campaign).unwrap().save().unwrap();
        let document = CampaignDocument::load(&campaign).unwrap();
        let options = Options {
            folder: "Sessions/Combat".into(),
            rules: Rules {
                initiative: Initiative {
                    grouping: Grouping::BySide,
                    roster_ties: true,
                    dead_keep_turns: true,
                },
                ..Rules::default()
            },
            ..Options::default()
        };
        // Sync put another campaign in Rules before the first save.
        let campaign_md = dir.path().join("Campaign.md");
        let rule = "Rules/Encounter Initiative.md";
        let game = dir.path().join("Rules/Game.md");
        fs::create_dir_all(game.parent().unwrap()).unwrap();
        let other =
            document
                .text
                .replacen(&campaign.id.to_string(), &Uuid::new_v4().to_string(), 1);
        fs::write(&game, &other).unwrap();
        let why = options.save(&campaign, &document.text).unwrap_err();
        assert!(why.contains(rule), "{why}");
        assert!(why.contains("Rules/Game.md"), "{why}");
        assert!(!dir.path().join(rule).exists());
        assert_eq!(fs::read_to_string(&campaign_md).unwrap(), document.text);
        assert_eq!(fs::read_to_string(&game).unwrap(), other);
        // The same campaign elsewhere does not own either file.
        fs::create_dir(dir.path().join("Old")).unwrap();
        fs::rename(game, dir.path().join("Old/Game.md")).unwrap();
        options.save(&campaign, &document.text).unwrap();
        let catalogue = Catalogue::load(&[], Some(&campaign)).unwrap();
        let loaded = Options::load(&campaign, &catalogue).unwrap();
        assert_eq!(
            (&loaded.folder, &loaded.rules.initiative),
            (&options.folder, &options.rules.initiative)
        );
        assert_eq!(
            options.directory(&campaign).unwrap(),
            dir.path().join("Sessions/Combat")
        );
        let rule_path = dir.path().join(rule);
        let source = fs::read_to_string(&rule_path).unwrap();
        let rule = Entry::parse(rule, &source).unwrap();
        assert_eq!(splat::content::validate(&[rule]).warnings.len(), 0);
        let text = fs::read_to_string(&campaign_md).unwrap();
        assert!(!text.contains("splat_in_play"), "{text}");
        assert!(!text.contains("splat_weigh_for"), "{text}");
        assert!(options.save(&campaign, &document.text).is_err());
        assert_eq!(fs::read_to_string(&campaign_md).unwrap(), text);
        let annotated =
            source.replacen("---\n", "---\nseason: Winter\n", 1) + "\nI roll for guests.\n";
        fs::write(&rule_path, &annotated).unwrap();
        let stated = |count, level| Options {
            rules: Rules {
                weigh_for: Some(crate::difficulty::Stated { count, level }),
                ..loaded.rules.clone()
            },
            ..loaded.clone()
        };
        stated(4, 3).save(&campaign, &text).unwrap();
        assert_eq!(fs::read_to_string(&rule_path).unwrap(), annotated);
        let saved = fs::read_to_string(&campaign_md).unwrap();
        let reload = || {
            let catalogue = Catalogue::load(&[], Some(&campaign)).unwrap();
            Options::load(&campaign, &catalogue).unwrap()
        };
        assert_eq!(reload().rules.weigh_for, stated(4, 3).rules.weigh_for);
        // Sync left two rules with one ID. Changing the party picks neither of them.
        let copy = dir.path().join("Rules/Initiative copy.md");
        fs::write(&copy, &source).unwrap();
        let mut next = reload();
        next.rules.weigh_for = stated(4, 4).rules.weigh_for;
        next.save(&campaign, &saved).unwrap();
        assert_eq!(fs::read_to_string(&rule_path).unwrap(), annotated);
        assert_eq!(fs::read_to_string(&copy).unwrap(), source);
        let changed = fs::read_to_string(&campaign_md).unwrap();
        assert_eq!(
            changed,
            saved.replace("splat_weigh_for_level: 3", "splat_weigh_for_level: 4")
        );
        let mut next = reload();
        next.rules.initiative.grouping = Grouping::Individual;
        let why = next.save(&campaign, &changed).unwrap_err();
        assert!(
            why.contains("Encounter Initiative.md") && why.contains("Initiative copy.md"),
            "{why}"
        );
        assert_eq!(fs::read_to_string(&rule_path).unwrap(), annotated);
        assert_eq!(fs::read_to_string(&copy).unwrap(), source);
        assert_eq!(fs::read_to_string(&campaign_md).unwrap(), changed);
        fs::remove_file(copy).unwrap();
        // An empty file still occupies the path.
        fs::write(&rule_path, "").unwrap();
        let mut next = reload();
        next.rules.weigh_for = stated(4, 3).rules.weigh_for;
        assert_eq!(next.save(&campaign, &changed), Ok(()));
        assert_eq!(fs::read_to_string(&rule_path).unwrap(), "");
        assert_eq!(fs::read_to_string(&campaign_md).unwrap(), saved);
        fs::write(&campaign_md, &changed).unwrap();
        fs::write(&rule_path, &annotated).unwrap();
        let mut next = reload();
        assert_eq!(next.rules.initiative, options.rules.initiative);
        next.rules.weigh_for = stated(4, 3).rules.weigh_for;
        next.save(&campaign, &changed).unwrap();
        // Only grouping changes. The independent order, extra fields and comment stay.
        let custom = annotated
            .replace("within_group: roster", "within_group: controller")
            .replace(
                "grouping: by_side",
                "grouping: by_side # Winter party\n>   my_note: Ask Lia to roll for Finch",
            )
            .replace("> mode: replace", "> mode: replace\n> season: Winter")
            .replace(
                "- splat:manual_initiative",
                "- splat:manual_initiative\n- winter:guests",
            );
        assert!(
            custom.contains("within_group: controller")
                && custom.contains("my_note:")
                && custom.contains("> season:")
                && custom.contains("- winter:guests")
        );
        fs::write(&rule_path, &custom).unwrap();
        let mut next = reload();
        next.rules.initiative.grouping = Grouping::Individual;
        next.save(&campaign, &saved).unwrap();
        let grouped = custom.replace("grouping: by_side", "grouping: individual");
        assert_eq!(fs::read_to_string(&rule_path).unwrap(), grouped);
        assert_eq!(reload().rules.initiative, next.rules.initiative);
        // A malformed value can hold the DM's words. Changing that field waits for repair.
        let damaged = grouped.replace("tie: roster", "tie: [Ask Lia to roll for Finch]");
        assert_ne!(damaged, grouped);
        fs::write(&rule_path, &damaged).unwrap();
        let mut next = reload();
        next.rules.initiative.roster_ties = true;
        let why = next.save(&campaign, &saved).unwrap_err();
        assert!(
            why.contains("Encounter Initiative.md") && why.contains("tie"),
            "{why}"
        );
        assert_eq!(fs::read_to_string(&rule_path).unwrap(), damaged);
        assert_eq!(fs::read_to_string(&campaign_md).unwrap(), saved);
        // A present value with the wrong type is not an omitted optional parameter.
        for (key, was, wrong, value) in [
            ("tie", "roster", "[Ask Lia]", "Ask Lia"),
            ("within_group", "controller", "15", "15"),
            ("monsters_at_0_hp", "keep_turns", "later", "later"),
        ] {
            let note = grouped.replace(&format!("{key}: {was}"), &format!("{key}: {wrong}"));
            assert_ne!(note, grouped);
            fs::write(&rule_path, &note).unwrap();
            let mut next = reload();
            let why = &next
                .blocked_initiative()
                .expect("invalid selected rule")
                .reason;
            assert!(
                why.contains("Encounter Initiative.md") && why.contains(key) && why.contains(value),
                "{why}"
            );
            next.rules.weigh_for = stated(4, 5).rules.weigh_for;
            next.save(&campaign, &saved).unwrap();
            assert_eq!(fs::read_to_string(&rule_path).unwrap(), note);
            let after = saved.replace("splat_weigh_for_level: 3", "splat_weigh_for_level: 5");
            assert_eq!(fs::read_to_string(&campaign_md).unwrap(), after);
            assert_eq!(reload().rules.weigh_for, next.rules.weigh_for);
            fs::write(&campaign_md, &saved).unwrap();
        }
        fs::write(&rule_path, &grouped).unwrap();
        // Removing the choice leaves the note for later. A party edit must leave it there.
        let row = saved
            .split_inclusive('\n')
            .find(|line| line.contains("| Campaign initiative %%"))
            .unwrap();
        let without = saved.replacen(row, "", 1);
        fs::write(&campaign_md, &without).unwrap();
        let mut next = reload();
        next.rules.weigh_for = stated(4, 4).rules.weigh_for;
        next.save(&campaign, &without).unwrap();
        assert_eq!(fs::read_to_string(&rule_path).unwrap(), grouped);
        assert_eq!(
            fs::read_to_string(&campaign_md).unwrap(),
            without.replace("splat_weigh_for_level: 3", "splat_weigh_for_level: 4")
        );
        let edited = saved.replace(
            "splat_weigh_for_level: 3\n",
            "splat_weigh_for_level: 3 # Winter party\nweigh_note: Guest joins on Friday\n",
        );
        fs::write(&campaign_md, &edited).unwrap();
        stated(4, 4).save(&campaign, &edited).unwrap();
        assert_eq!(
            fs::read_to_string(&campaign_md).unwrap(),
            edited.replace(
                "splat_weigh_for_level: 3 # Winter party",
                "splat_weigh_for_level: 4 # Winter party"
            ),
            "the save changed the level's value and nothing else"
        );
        let changed = fs::read_to_string(&campaign_md).unwrap();
        let numbers = "  splat_weigh_for_characters: 4\n  splat_weigh_for_level: 3\n";
        let payload = saved
            .replace("splat_weigh_for_characters: 4\n", "")
            .replace(
                "splat_weigh_for_level: 3\n",
                &format!("splat_payload:\n{numbers}  memo: Guests # Winter\n"),
            );
        fs::write(&campaign_md, &payload).unwrap();
        let mut next = reload();
        assert_eq!(next.rules.weigh_for, stated(4, 3).rules.weigh_for);
        next.rules.weigh_for = None;
        next.save(&campaign, &payload).unwrap();
        assert_eq!(
            fs::read_to_string(&campaign_md).unwrap(),
            payload.replace(numbers, "")
        );
        assert_eq!(reload().rules.weigh_for, None);
        // Removing a number would activate its duplicate. Name the actual manifest.
        let winter = dir.path().join("Winter.md");
        fs::rename(&campaign_md, &winter).unwrap();
        for key in [WEIGH_FOR_CHARACTERS, WEIGH_FOR_LEVEL] {
            let duplicate =
                saved.replacen("---\n", &format!("---\nsplat_payload:\n  {key}: 2\n"), 1);
            fs::write(&winter, &duplicate).unwrap();
            let mut next = reload();
            assert_eq!(next.rules.weigh_for, stated(4, 3).rules.weigh_for);
            next.rules.weigh_for = None;
            let why = next.save(&campaign, &duplicate).unwrap_err();
            assert!(
                why.contains("Winter.md") && why.contains(key) && why.contains("twice"),
                "{why}"
            );
            assert_eq!(fs::read_to_string(&winter).unwrap(), duplicate);
            assert_eq!(reload().rules.weigh_for, stated(4, 3).rules.weigh_for);
        }
        fs::rename(&winter, &campaign_md).unwrap();
        let id = Uuid::new_v4();
        let with_rules = |second| {
            changed.replacen(
            "\n---\n",
            &format!(
                "\nsplat_in_play:\n- id: {id} # Keep until winter\n# Summer\n- id: {second}\n  link: 'Keep #2'\n---\n"
            ),
            1,
        )
        };
        let duplicate = with_rules(id);
        fs::write(&campaign_md, &duplicate).unwrap();
        assert!(make_house_rule_note(&campaign, None).is_err());
        assert_eq!(fs::read_to_string(&campaign_md).unwrap(), duplicate);
        fs::rename(&campaign_md, &winter).unwrap();
        let why = make_house_rule_note(&campaign, None).unwrap_err();
        assert!(why.contains("Winter.md") && why.contains("twice"), "{why}");
        assert_eq!(fs::read_to_string(&winter).unwrap(), duplicate);
        assert!(!dir.path().join("House rules.md").exists());
        let original = with_rules(Uuid::new_v4());
        // A bad ID keeps the whole list, including the good row and comments.
        let wrong = original.replacen(&format!("- id: {id}"), "- id: Renown", 1);
        assert_ne!(wrong, original);
        fs::write(&winter, &wrong).unwrap();
        let catalogue = Catalogue::load(&[], Some(&campaign)).unwrap();
        let read = Options::load(&campaign, &catalogue);
        assert!(read.is_ok(), "{read:?}");
        let mut next = read.unwrap();
        let before = next.rules.weigh_for.unwrap();
        next.rules.weigh_for = Some(crate::difficulty::Stated {
            level: 11,
            ..before
        });
        next.save(&campaign, &wrong).unwrap();
        let after = wrong.replace(
            &format!("splat_weigh_for_level: {}", before.level),
            "splat_weigh_for_level: 11",
        );
        assert_ne!(wrong, after);
        assert_eq!(fs::read_to_string(&winter).unwrap(), after);
        let why = make_house_rule_note(&campaign, None).unwrap_err();
        assert!(
            why.contains("Winter.md") && why.contains("splat_in_play"),
            "{why}"
        );
        assert_eq!(fs::read_to_string(&winter).unwrap(), after);
        assert!(!dir.path().join("House rules.md").exists());
        fs::write(&winter, &original).unwrap();
        let mut next = reload();
        next.rules.in_play.as_mut().unwrap().clear();
        let why = next.save(&campaign, &original).unwrap_err();
        assert!(
            why.contains("Winter.md") && why.contains("# Keep until winter"),
            "{why}"
        );
        assert_eq!(fs::read_to_string(&winter).unwrap(), original);
        fs::rename(&winter, &campaign_md).unwrap();
        fs::write(&campaign_md, &original).unwrap();
        let made = make_house_rule_note(&campaign, None).unwrap();
        let added = format!("- id: {}\n", made.entry.id);
        assert_eq!(
            fs::read_to_string(&campaign_md)
                .unwrap()
                .replacen(&added, "", 1),
            original
        );
        made.act.undo().unwrap();
        assert_eq!(fs::read_to_string(&campaign_md).unwrap(), original);
        fs::write(
            &campaign_md,
            changed.replace("splat_weigh_for_level: 4", "splat_weigh_for_level: four"),
        )
        .unwrap();
        let unread = reload();
        assert_eq!(
            (unread.rules.weigh_for, &unread.folder),
            (None, &options.folder)
        );
        let malformed = fs::read_to_string(&campaign_md).unwrap();
        let mut moved = unread;
        moved.folder = "Sessions/Battles".into();
        moved.save(&campaign, &malformed).unwrap();
        assert_eq!(
            fs::read_to_string(&campaign_md).unwrap(),
            malformed.replace("Sessions/Combat", "Sessions/Battles")
        );
        let reloaded = reload();
        assert_eq!(reloaded.folder, moved.folder);
        assert_eq!(reloaded.rules.weigh_for, None);
        let invalid = Options {
            folder: "../escape".into(),
            ..options
        };
        assert!(invalid.directory(&campaign).is_err());
        let kind = CombatFolder::Encounters;
        let baseline = fs::read_to_string(&campaign_md).unwrap();
        for bad in [
            "",
            "../other",
            ".hidden/A",
            "Campaign Package/Fights",
            "/outside",
            "Campaign.md",
            "Campaign.md/Fights",
        ] {
            assert!(
                save_folder(kind, bad, &campaign, &baseline).is_err(),
                "reject {bad:?}"
            );
        }
        assert_eq!(fs::read_to_string(&campaign_md).unwrap(), baseline);
        let inside = dir.path().join("Combat/Fights");
        assert_eq!(
            kind.note_directory(&campaign, "Campaign.md", inside.to_str().unwrap())
                .unwrap(),
            "Combat/Fights"
        );
    }
}
