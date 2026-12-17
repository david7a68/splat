//! Campaign combat folders and the selected rules.
use crate::{
    content_workspace::{CampaignDocument, Catalogue, Closure, EntryRef},
    library::note_path,
    persistence::Campaign,
};
use serde_yaml_ng::Value;
use splat::content::Entry;
use splat::content::inspiration::{self, Inspiration};
use splat_campaign::campaign::StorageFolder;
use std::{
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;

const MECHANIC: &str = "dnd2024:rules/combat_initiative";
pub use splat_campaign::encounter_run::{Grouping, Initiative};
/// The wording shared by Campaign settings and Run.
pub trait GroupingWords {
    fn label(self) -> &'static str;
    fn arrival_rule(self) -> &'static str;
}

impl GroupingWords for Grouping {
    /// Reads on from "Roll NPC initiative".
    fn label(self) -> &'static str {
        match self {
            Self::Identical => "In groups of identical NPCs (D&D default)",
            Self::Individual => "Individually",
            Self::BySide => "In one group per side",
            Self::Explicit => "In the encounter’s initiative groups",
        }
    }
    /// How an encounter group takes its initiative under this rule. A typed total is the
    /// DM's ruling, and it applies to every member under any rule.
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

/// An inspiration rule the campaign can use, from its packages or its own notes.
#[derive(Clone, Debug, PartialEq)]
pub struct InspirationRule {
    pub id: Uuid,
    pub name: String,
    pub effect: Inspiration,
}
/// Keep even a mistyped field for comparison with the next read. The editor
/// shows a blank for it, but a different mistyped value is still a conflict.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct FolderValue {
    raw: Value,
    // Check the path on read and on Save, never on a frame.
    #[serde(skip)]
    problem: Option<String>,
}

// A change to a directory on disk is not an edit of Campaign.md.
impl PartialEq for FolderValue {
    fn eq(&self, other: &Self) -> bool {
        self.raw == other.raw
    }
}

impl FolderValue {
    pub fn as_str(&self) -> &str {
        self.raw.as_str().unwrap_or_default()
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

/// Each destination on Link and folder has its own draft and writes one property.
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

    /// Only absence means the default. A mistyped setting leaves an empty field
    /// for repair and blocks creation of that kind of note only.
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
            .note_directory(campaign, raw.as_str().unwrap_or_default())
            .err();
        FolderValue { raw, problem }
    }

    /// A bad saved setting names the file. An edit refused before Save needs
    /// only the correction, beside the field.
    pub(crate) fn note_directory(self, campaign: &Campaign, words: &str) -> Result<String, String> {
        self.check_directory(campaign, words)
            .map_err(|why| format!("Campaign.md: {why}"))
    }

    /// Notes must stay in the part of the campaign the catalogue reads. Accept
    /// an absolute path inside it, but always give the note a relative path.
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

    pub(crate) fn new_note_directory(self, campaign: &Campaign) -> Result<String, String> {
        let document = CampaignDocument::load(campaign)?;
        let entry = Entry::parse(&document.path, &document.text)?;
        self.note_directory(
            campaign,
            self.note_value(&entry).as_str().unwrap_or_default(),
        )
    }
}

/// The saved combat folders and rules. A settings form writes only its own changes.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub folder: FolderValue,
    pub encounter_folder: FolderValue,
    pub group_folder: FolderValue,
    pub rules: Rules,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            folder: CombatFolder::Runs.default_name().into(),
            encounter_folder: CombatFolder::Encounters.default_name().into(),
            group_folder: CombatFolder::Groups.default_name().into(),
            rules: Rules::default(),
        }
    }
}
/// How the campaign runs a fight: the rules in its run settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rules {
    pub initiative: Initiative,
    /// The inspiration rules in the campaign's packages and notes. No ruleset comes first.
    pub inspiration_rules: Vec<InspirationRule>,
    /// The chosen rule, when there are several. With one, it is that one.
    pub inspiration_choice: Option<Uuid>,
    /// The campaign's house rule notes, by name: each has a switch for "in play".
    pub house_rules: Vec<(Uuid, String)>,
    /// The house rule notes in play (`splat_in_play`), in the manifest's order.
    pub in_play: Vec<Uuid>,
    /// The party that fights are weighed for while the campaign has none yet
    /// (`WEIGH_FOR_KEYS`, `difficulty::Scale::weighed_party`).
    pub weigh_for: Option<crate::difficulty::Stated>,
}
/// The most characters and the highest level a stated party can have.
pub const WEIGH_FOR_MOST: (u64, u64) = (10, 20);
/// The stated party's two keys in `Campaign.md`: `splat_weigh_for_characters: 4` and
/// `splat_weigh_for_level: 3`. Each is a scalar of its own, so a save changes only the value it
/// owns, and a comment on its line stays.
const WEIGH_FOR_KEYS: (&str, &str) = ("splat_weigh_for_characters", "splat_weigh_for_level");
/// The stated party in `fields`: both keys, each a whole number in its range. Any other value is
/// no stated party: the rest of the settings load, and the form shows none to state again.
fn read_weigh_for(fields: &splat::content::Fields) -> Option<crate::difficulty::Stated> {
    let number = |key: &str, most: u64| {
        fields
            .get(key)
            .and_then(Value::as_u64)
            .filter(|n| (1..=most).contains(n))
    };
    Some(crate::difficulty::Stated {
        count: number(WEIGH_FOR_KEYS.0, WEIGH_FOR_MOST.0)?,
        level: number(WEIGH_FOR_KEYS.1, WEIGH_FOR_MOST.1)?,
    })
}
impl Rules {
    /// What inspiration does in this campaign's runs: its only rule, or the chosen one of
    /// several. `None` when its packages have no inspiration rule or none is chosen.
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
        splat::content::list_formats::resolve(&mut entry, catalogue.links(), &document.text);
        Self::read(&entry, campaign, catalogue, closure)
    }

    /// The options in the campaign's entry, once its links are resolved. A saved choice that
    /// names no rule the campaign has is not an error here.
    fn read(
        entry: &Entry,
        campaign: &Campaign,
        catalogue: &Catalogue,
        closure: &Closure,
    ) -> Result<Self, String> {
        let raw = entry
            .fields
            .get("splat_run_storage")
            .and_then(|v| v.get("directory"))
            .cloned()
            .unwrap_or_else(|| CombatFolder::Runs.default_name().into());
        let problem = run_directory(raw.as_str().unwrap_or_default(), campaign)
            .err()
            .map(|why| format!("Campaign.md: {why}"));
        let folder = FolderValue { raw, problem };
        let mut result = Self {
            folder,
            encounter_folder: CombatFolder::Encounters.read_note(entry, campaign),
            group_folder: CombatFolder::Groups.read_note(entry, campaign),
            ..Default::default()
        };
        if let Some(reference) = entry
            .fields
            .get("splat_rule_choices")
            .and_then(|v| v.get(MECHANIC))
        {
            let reference: EntryRef =
                serde_yaml_ng::from_value(reference.clone()).map_err(|e| e.to_string())?;
            let rule = &catalogue.entries[&catalogue.resolve_ref(&reference)?].entry;
            let params = rule
                .fields
                .get("splat_rule")
                .and_then(|v| v.get("parameters"))
                .ok_or("Selected initiative rule has no parameters.")?;
            result.rules.initiative.grouping = match params.get("grouping").and_then(Value::as_str)
            {
                Some("identical") => Grouping::Identical,
                Some("individual") => Grouping::Individual,
                Some("by_side") => Grouping::BySide,
                Some("explicit") => Grouping::Explicit,
                None if params
                    .get("identical_monster_group")
                    .and_then(Value::as_str)
                    == Some("one_shared_roll") =>
                {
                    Grouping::Identical
                }
                _ => {
                    return Err(
                        "The selected initiative grouping is not supported by the DM runner."
                            .into(),
                    );
                }
            };
            result.rules.initiative.roster_ties = match params.get("tie").and_then(Value::as_str) {
                None | Some("core_rule") => false,
                Some("roster") => true,
                _ => return Err("The selected initiative tie rule is not supported.".into()),
            };
            if let Some(value) = params.get("within_group").and_then(Value::as_str)
                && !["roster", "controller"].contains(&value)
            {
                return Err("Unsupported initiative group order.".into());
            }
        }
        result.rules.inspiration_rules = inspiration_rules(campaign, catalogue, closure);
        result.rules.house_rules = house_rule_notes(campaign, catalogue, closure);
        result.rules.in_play =
            splat_campaign::trackers::read_in_play(entry.fields.get("splat_in_play"))?;
        result.rules.weigh_for = read_weigh_for(&entry.fields);
        // A note in play that is gone keeps its row, so that the DM can switch it off.
        for id in &result.rules.in_play {
            if !result.rules.house_rules.iter().any(|(note, _)| note == id) {
                result
                    .rules
                    .house_rules
                    .push((*id, format!("{id} (not found)")));
            }
        }
        result.rules.inspiration_choice = chosen_inspiration(
            entry
                .fields
                .get("splat_rule_choices")
                .and_then(|v| v.get(inspiration::CHOICE)),
            catalogue,
            &result.rules.inspiration_rules,
        );
        Ok(result)
    }
    pub fn directory(&self, campaign: &Campaign) -> Result<PathBuf, String> {
        run_directory(self.folder.as_str(), campaign)
    }
    /// Writes the folder and the rules: the rules draft's commit, with the folder as the file
    /// holds it. A sync warning travels with the committed settings.
    pub fn save(&self, campaign: &Campaign, baseline: &str) -> Result<Option<String>, String> {
        let document = document_at(campaign, baseline)?;
        let entry = Entry::parse(&document.path, &document.text)?;
        let relative = "Rules/Encounter Initiative.md";
        let rule_path = note_path(&campaign.path, relative)?;
        let previous = match fs::read_to_string(&rule_path) {
            Ok(t) => Some(t),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(splat_content::file_fault::on_read(&rule_path)(e)),
        };
        let rule_id = if let Some(t) = &previous {
            let rule = Entry::parse(relative, t)?;
            if rule
                .fields
                .get("splat_run_settings")
                .and_then(Value::as_bool)
                != Some(true)
            {
                return Err("Rules/Encounter Initiative.md already contains another note. Move it before saving initiative settings.".into());
            }
            rule.id
        } else {
            Uuid::new_v4()
        };
        let grouping = match self.rules.initiative.grouping {
            Grouping::Identical => "identical",
            Grouping::Individual => "individual",
            Grouping::BySide => "by_side",
            Grouping::Explicit => "explicit",
        };
        let value: Value = serde_yaml_ng::from_str(&format!("mechanic: {MECHANIC}\nmode: replace\nimplementation: splat:manual_initiative\nparameters:\n  grouping: {grouping}\n  within_group: {}\n  tie: {}\n  group_bonus: first_npc_in_roster\n", if self.rules.initiative.roster_ties {"roster"}else{"controller"}, if self.rules.initiative.roster_ties {"roster"}else{"core_rule"})).map_err(|e|e.to_string())?;
        let source = previous.clone().unwrap_or_else(|| format!("---\nsplat_schema: 2\nsplat_id: {rule_id}\nsplat_kind: rule\nsplat_name: Campaign initiative\nsplat_run_settings: true\nsplat_rule: {{}}\n---\n\nNPC group rolls use the first NPC in roster order as the group's initiative bonus and roll mode. Player initiative is entered separately.\n"));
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
        let mut choices = entry
            .fields
            .get("splat_rule_choices")
            .and_then(Value::as_mapping)
            .cloned()
            .unwrap_or_default();
        choices.insert(
            MECHANIC.into(),
            serde_yaml_ng::to_value(EntryRef {
                id: Some(rule_id),
                key: None,
                link: Some("Campaign initiative".into()),
            })
            .map_err(|e| e.to_string())?,
        );
        // A choice is kept only while there is something to choose between.
        match self
            .rules
            .inspiration_choice
            .filter(|_| self.rules.inspiration_rules.len() > 1)
            .and_then(|id| {
                self.rules
                    .inspiration_rules
                    .iter()
                    .find(|rule| rule.id == id)
            }) {
            Some(rule) => {
                choices.insert(
                    inspiration::CHOICE.into(),
                    serde_yaml_ng::to_value(EntryRef {
                        id: Some(rule.id),
                        key: None,
                        link: Some(rule.name.clone()),
                    })
                    .map_err(|e| e.to_string())?,
                );
            }
            None => {
                choices.remove(inspiration::CHOICE);
            }
        }
        let mut fields = vec![("splat_rule_choices", Some(choices.into()))];
        // A rule edit must not rewrite a bad folder field, including a non-text value.
        if self.folder.problem().is_none() {
            self.directory(campaign)?;
            fields.push((
                "splat_run_storage",
                Some(run_storage(self.folder.as_str())?),
            ));
        }
        // The in-play list changes only when a switch changed, so a campaign with no house rule
        // note gains no key.
        if splat_campaign::trackers::read_in_play(entry.fields.get("splat_in_play"))?
            != self.rules.in_play
        {
            fields.push((
                "splat_in_play",
                (!self.rules.in_play.is_empty())
                    .then(|| {
                        serde_yaml_ng::to_value(
                            self.rules
                                .in_play
                                .iter()
                                .map(|id| serde_json::json!({ "id": id }))
                                .collect::<Vec<_>>(),
                        )
                    })
                    .transpose()
                    .map_err(|e| e.to_string())?,
            ));
        }
        // The stated party: each key changes only when its own value changed, so a campaign that
        // states none gains no key, and a value the form did not change keeps its line whole.
        let was = read_weigh_for(&entry.fields);
        if was != self.rules.weigh_for {
            let now = self.rules.weigh_for;
            for (key, before, after) in [
                (
                    WEIGH_FOR_KEYS.0,
                    was.map(|stated| stated.count),
                    now.map(|stated| stated.count),
                ),
                (
                    WEIGH_FOR_KEYS.1,
                    was.map(|stated| stated.level),
                    now.map(|stated| stated.level),
                ),
            ] {
                if before != after || after.is_none() {
                    fields.push((key, after.map(Value::from)));
                }
            }
        }
        let text = splat::content::formats::patch_model(&document.text, &fields)?;
        let folder = rule_path.parent().ok_or("Invalid rules folder")?;
        fs::create_dir_all(folder).map_err(splat_content::file_fault::on_make_folder(folder))?;
        crate::file_batch::apply(&[
            crate::file_batch::Change::text(rule_path, previous.as_deref(), Some(&rule)),
            crate::file_batch::Change::text(
                note_path(&campaign.path, &document.path)?,
                document.baseline.as_deref(),
                Some(&text),
            ),
        ])
        .done()
    }
}

/// The folder a run folder setting names: inside the campaign folder, unless the path is
/// absolute.
pub fn run_directory(folder: &str, campaign: &Campaign) -> Result<PathBuf, String> {
    campaign.storage_folder(folder, StorageFolder::Runs)
}

/// The run files in `from` that a change to `to` would hide, including unreadable saves.
pub(crate) fn runs_left(from: &Path, to: &Path) -> Result<Vec<PathBuf>, String> {
    if from == to
        || !from
            .try_exists()
            .map_err(splat_content::file_fault::on_read(from))?
    {
        return Ok(Vec::new());
    }
    if same_folder(from, to) {
        return Ok(Vec::new());
    }
    fs::read_dir(from)
        .map_err(splat_content::file_fault::on_read(from))?
        .map(|file| {
            let file = file.map_err(splat_content::file_fault::on_read(from))?;
            Ok((file
                .file_type()
                .map_err(splat_content::file_fault::on_read(from))?
                .is_file()
                && file
                    .path()
                    .extension()
                    .is_some_and(|extension| extension == "json"))
            .then(|| file.path()))
        })
        .collect::<Result<Vec<_>, String>>()
        .map(|files| files.into_iter().flatten().collect())
}

pub(crate) fn same_folder(from: &Path, to: &Path) -> bool {
    from == to
        || fs::canonicalize(to)
            .is_ok_and(|target| fs::canonicalize(from).is_ok_and(|old| old == target))
}

/// Every regular JSON file seen at review. Only verified saves have a print.
/// The others, including files owned by another campaign, stay where they are.
#[derive(Default)]
pub(crate) struct ReviewedRuns(
    std::collections::BTreeMap<PathBuf, Option<crate::file_batch::BytesPrint>>,
);

impl ReviewedRuns {
    pub(crate) fn record(&mut self, path: PathBuf, print: Option<crate::file_batch::BytesPrint>) {
        self.0.insert(path, print);
    }

    pub(crate) fn check(&self, from: &Path, target: &Path) -> Result<(), String> {
        let files = runs_left(from, target)?;
        if files.len() != self.0.len() || files.iter().any(|file| !self.0.contains_key(file)) {
            return Err("The run folder changed. Review its files before moving runs.".into());
        }
        Ok(())
    }
}

/// Stage the reviewed saves without replacing a file, then change the folder.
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
    let mut copy_warning = None;
    let result = (|| {
        for (source, print) in &review.0 {
            let Some(print) = print else {
                // A sync can put a second claimant under an excluded name.
                if splat_campaign::encounter_run::read_saved(source, campaign.id).is_ok() {
                    return Err(format!(
                        "{} is now a save of this campaign. Review the run folder again.",
                        source.display()
                    ));
                }
                continue;
            };
            let destination = target.join(source.file_name().ok_or("Invalid run file name")?);
            let bytes = splat_campaign::encounter_run::read_saved_bytes(source)?;
            if crate::file_batch::BytesPrint::of(&bytes) != *print {
                return Err(format!(
                    "{} changed. Review the run folder again.",
                    source.display()
                ));
            }
            // The one write path: a first creation, refused where a file has the path.
            match crate::file_batch::write(&destination, None, &bytes) {
                crate::file_batch::Written::Done(()) => {}
                crate::file_batch::Written::Unsynced((), error) => {
                    // One folder sync fault can affect every copy in the same folder.
                    copy_warning.get_or_insert_with(|| {
                        crate::file_batch::unsynced_words(&destination, &error)
                    });
                }
                outcome => {
                    return Err(format!(
                        "Could not move runs. No existing file was replaced: {}",
                        outcome.words(&destination).unwrap_or_default()
                    ));
                }
            }
            copied.push((source.clone(), destination, bytes));
        }
        review.check(&source_folder, &target)?;
        save_folder(CombatFolder::Runs, folder, campaign, baseline).map(|(_, warning)| warning)
    })();
    // Each copy and each source goes only while it holds the bytes this move read
    // (`file_batch::write`, the one conditional write).
    use crate::file_batch::{Action, OwnFile, Written, remove_read};
    let manifest_warning = match result {
        Ok(warning) => warning,
        Err(error) => {
            let mut words = vec![error];
            for (_, destination, bytes) in &copied {
                // A copy that changed since this move made it stays, with its words.
                match remove_read(destination, bytes).forget_own(OwnFile::RolledBack) {
                    Written::Done(()) | Written::Refused(_) => {}
                    outcome => words.extend(outcome.words(destination)),
                }
            }
            return Err(words.join(" "));
        }
    };
    if copied.is_empty() {
        return Ok(manifest_warning);
    }
    // The manifest names the copies now. Keep both sets if a crash could still lose
    // either the copies or the manifest change.
    let mut warnings: Vec<_> = copy_warning.into_iter().chain(manifest_warning).collect();
    if !warnings.is_empty() {
        return Ok(Some(format!(
            "Splat copied the runs and kept the originals in the old folder. {}",
            warnings.join(" ")
        )));
    }
    for (source, destination, bytes) in copied {
        // `OwnFile::Moved` is true only while the copy holds these bytes: a sync or the DM
        // may have taken it away or changed it since.
        if fs::read(&destination).ok().as_deref() != Some(bytes.as_slice()) {
            warnings.push(format!(
                "{} stays in the old folder: its copy in the new folder is gone or changed.",
                source.display()
            ));
            continue;
        }
        match remove_read(&source, &bytes).forget_own(OwnFile::Moved) {
            Written::Done(()) => {}
            Written::Refused(reason) => warnings.push(reason.explain(&source, Action::Move)),
            outcome @ (Written::Unsynced(..) | Written::NotRestored { .. }) => {
                warnings.extend(outcome.words(&source));
            }
        }
    }
    Ok((!warnings.is_empty())
        .then(|| format!("Settings saved and runs copied. {}", warnings.join(" "))))
}

/// The folder's field as the file holds it: the folder without its outer spaces.
fn run_storage(folder: &str) -> Result<Value, String> {
    serde_yaml_ng::to_value(serde_json::json!({ "directory": folder.trim() }))
        .map_err(|e| e.to_string())
}

/// The manifest, while it still holds `baseline`.
fn document_at(campaign: &Campaign, baseline: &str) -> Result<CampaignDocument, String> {
    let document = CampaignDocument::load(campaign)?;
    if document.text != baseline {
        return Err("Campaign settings changed on disk. Reload before saving.".into());
    }
    Ok(document)
}

/// Write only this folder's property. The rules, their note and every other field keep the bytes they have.
/// Return the new baseline and any sync warning. A failed sync is still a committed write.
pub fn save_folder(
    kind: CombatFolder,
    folder: &str,
    campaign: &Campaign,
    baseline: &str,
) -> Result<(String, Option<String>), String> {
    let change = match kind {
        CombatFolder::Runs => {
            run_directory(folder, campaign)?;
            ("splat_run_storage", Some(run_storage(folder)?))
        }
        CombatFolder::Encounters | CombatFolder::Groups => {
            kind.check_directory(campaign, folder)?;
            (kind.key(), Some(Value::String(folder.trim().to_owned())))
        }
    };
    let document = document_at(campaign, baseline)?;
    let text = splat::content::formats::patch_model(&document.text, &[change])?;
    let warning = crate::file_batch::apply(&[crate::file_batch::Change::text(
        note_path(&campaign.path, &document.path)?,
        document.baseline.as_deref(),
        Some(&text),
    )])
    .done()?;
    Ok((text, warning))
}

/// The campaign's saved choice of inspiration rule, if it still names one of its rules. A
/// choice that is gone, such as a deleted note, is no choice: the rest of the settings still
/// load, and the DM chooses again where there are several.
fn chosen_inspiration(
    saved: Option<&Value>,
    catalogue: &Catalogue,
    rules: &[InspirationRule],
) -> Option<Uuid> {
    let reference = serde_yaml_ng::from_value::<EntryRef>(saved?.clone()).ok()?;
    let id = catalogue.resolve_ref(&reference).ok()?;
    rules.iter().any(|rule| rule.id == id).then_some(id)
}

/// The name of a house rule note that Splat makes (`make_house_rule_note`); a second one is
/// `House rules 2`, and so on.
pub const HOUSE_RULE_NOTE: &str = "House rules";

/// A new house rule note's text: its fields, a line that says what it is for, and one example
/// tracker with two quick actions, which the DM renames or replaces.
pub fn house_rule_note_text(id: Uuid, name: &str) -> String {
    format!(
        "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: rule\nsplat_name: {name}\n---\n\n\
# {name}\n\n\
Trackers for this campaign. Renown is an example: rename it, change its actions or add more.\n\n\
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

/// A house rule note that `make_house_rule_note` made and put in play: what its Undo takes
/// back, by these exact bytes.
#[derive(Clone, Debug)]
pub struct MadeRule {
    pub entry: Entry,
    pub(crate) act: crate::file_batch::FileAct,
}

impl MadeRule {
    /// The note's file name at the campaign folder's top: `House rules.md`.
    pub fn file_name(&self) -> String {
        format!("{}.md", self.entry.name)
    }
}

/// Make a house rule note at the campaign folder's top, `House rules.md` or the first
/// `House rules N.md` that is free, and put it in play: one write of the new file and of
/// `splat_in_play` in `Campaign.md`, and nothing else. The write never replaces a file, and
/// refuses when `Campaign.md` changed since it was read.
pub fn make_house_rule_note(campaign: &Campaign) -> Result<MadeRule, String> {
    let id = crate::hermetic::new_uuid();
    let Some((name, note)) = (1..=99)
        .map(|n| {
            if n == 1 {
                HOUSE_RULE_NOTE.to_owned()
            } else {
                format!("{HOUSE_RULE_NOTE} {n}")
            }
        })
        .map(|name| {
            let path = note_path(&campaign.path, &format!("{name}.md"));
            (name, path)
        })
        .find(|(_, path)| path.as_ref().map_or(true, |path| !path.exists()))
    else {
        return Err("Splat could not find a free name for a house rule note. Rename one of the House rules notes, then try again.".to_owned());
    };
    let note = note?;
    let note_text = house_rule_note_text(id, &name);
    let document = CampaignDocument::load(campaign)?;
    let entry = Entry::parse(&document.path, &document.text)?;
    let mut in_play = splat_campaign::trackers::read_in_play(entry.fields.get("splat_in_play"))?;
    in_play.push(id);
    let in_play = serde_yaml_ng::to_value(
        in_play
            .iter()
            .map(|id| serde_json::json!({ "id": id }))
            .collect::<Vec<_>>(),
    )
    .map_err(|e| e.to_string())?;
    let manifest_after =
        splat::content::formats::patch_model(&document.text, &[("splat_in_play", Some(in_play))])?;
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

/// The house rule notes a campaign can put in play: its own notes, and its packages' entries.
fn house_rule_notes(
    campaign: &Campaign,
    catalogue: &Catalogue,
    closure: &Closure,
) -> Vec<(Uuid, String)> {
    let mut notes: Vec<_> = rules_in_use(
        campaign,
        catalogue,
        closure,
        splat_campaign::trackers::is_house_rule_note,
    )
    .map(|(id, _, entry)| (id, entry.name.clone()))
    .collect();
    notes.sort_by_key(|(_, name)| name.to_lowercase());
    notes
}

/// The rule entries the campaign uses, its own notes and its packages': each with its ID,
/// whether it is the campaign's own note, and the entry.
fn rules_in_use<'a>(
    campaign: &'a Campaign,
    catalogue: &'a Catalogue,
    closure: &'a Closure,
    matches: impl Fn(&Entry) -> bool + 'a,
) -> impl Iterator<Item = (Uuid, bool, &'a Entry)> {
    catalogue.entries.iter().filter_map(move |(id, e)| {
        // Only a matching rule needs a lookup in the campaign's selections.
        if !matches(&e.entry) {
            return None;
        }
        let own = e.private && e.owner == campaign.id;
        (own || closure.direct.contains(id) || closure.required.contains_key(id))
            .then_some((*id, own, &e.entry))
    })
}

/// The rules in use whose implementation is one of `contracts`, each with its `splat_rule` value.
/// The implementation is read first, so a packed rule of another contract stays packed.
fn contract_rules<'a>(
    campaign: &'a Campaign,
    catalogue: &'a Catalogue,
    closure: &'a Closure,
    contracts: &'a [&str],
) -> impl Iterator<Item = (Uuid, bool, &'a Entry, &'a Value)> {
    rules_in_use(campaign, catalogue, closure, move |entry| {
        entry
            .fields
            .rule_implementation()
            .is_some_and(|name| contracts.contains(&name.trim()))
    })
    .filter_map(|(id, own, entry)| Some((id, own, entry, entry.fields.get("splat_rule")?)))
}

/// The XP budget per character from the rules the campaign uses: its only table or, of several,
/// the only one in the campaign's own notes. `None` when no one table is that.
pub fn xp_budgets(
    campaign: &Campaign,
    catalogue: &Catalogue,
    closure: &Closure,
) -> Option<crate::difficulty::Budgets> {
    let tables: Vec<_> =
        contract_rules(campaign, catalogue, closure, &[crate::difficulty::CONTRACT])
            .filter_map(|(_, own, _, rule)| Some((own, crate::difficulty::Budgets::of_rule(rule)?)))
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

/// The inspiration rules a campaign can use: its own notes, and its packages' entries.
fn inspiration_rules(
    campaign: &Campaign,
    catalogue: &Catalogue,
    closure: &Closure,
) -> Vec<InspirationRule> {
    let contracts = [
        inspiration::REROLL_CONTRACT,
        inspiration::ADVANTAGE_CONTRACT,
    ];
    let mut rules: Vec<_> = contract_rules(campaign, catalogue, closure, &contracts)
        .filter_map(|(id, _, entry, rule)| {
            let effect = Inspiration::from_rule(rule)?.ok()?;
            Some(InspirationRule {
                id,
                name: entry.name.clone(),
                effect,
            })
        })
        .collect();
    rules.sort_by_key(|rule| rule.name.to_lowercase());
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

    #[test]
    fn no_inspiration_rule_comes_first() {
        // Without a rule in the campaign's packages or notes, there is no inspiration.
        assert_eq!(Options::default().rules.inspiration(), None);
        let (dir, campaign) = temp_campaign(campaign);
        let load = || {
            let catalogue = Catalogue::load(&[], Some(&campaign)).unwrap();
            Options::load(&campaign, &catalogue).unwrap().rules
        };
        // A new campaign uses the SRD 5.2.1 package, and so its rule.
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
        }
        // The chosen note is deleted: the settings still load, and the one rule left applies.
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
        // The same through the loader, with a choice that reaches it unresolved: it names an
        // entry by an ID that no entry has. The load must not stop on it.
        let catalogue = Catalogue::load(&[], Some(&campaign)).unwrap();
        let document = CampaignDocument::load(&campaign).unwrap();
        let mut entry = Entry::parse(&document.path, &document.text).unwrap();
        let mut choices = serde_yaml_ng::Mapping::new();
        choices.insert(
            inspiration::CHOICE.into(),
            serde_yaml_ng::to_value(EntryRef {
                id: Some(Uuid::new_v4()),
                key: None,
                link: None,
            })
            .unwrap(),
        );
        entry
            .fields
            .insert("splat_rule_choices".into(), choices.into());
        let closure = catalogue.closure(&document.selections, campaign.id);
        let read = Options::read(&entry, &campaign, &catalogue, &closure)
            .expect("a choice that is gone does not stop the load")
            .rules;
        assert_eq!(read.inspiration_choice, None);
        assert_eq!(read.inspiration(), Some(Inspiration::Reroll));
        // And at the choice's own boundary: one that is gone, and one that is not an
        // inspiration rule, are each no choice.
        let saved = |id: Uuid| {
            serde_yaml_ng::to_value(EntryRef {
                id: Some(id),
                key: None,
                link: None,
            })
            .unwrap()
        };
        let gone = saved(Uuid::new_v4());
        assert!(
            catalogue
                .resolve_ref(&serde_yaml_ng::from_value(gone.clone()).unwrap())
                .is_err(),
            "this choice does not resolve, which once stopped the load"
        );
        assert_eq!(
            chosen_inspiration(Some(&gone), &catalogue, &left.inspiration_rules),
            None
        );
        let other = *catalogue
            .entries
            .keys()
            .find(|id| left.inspiration_rules.iter().all(|rule| rule.id != **id))
            .unwrap();
        assert_eq!(
            chosen_inspiration(Some(&saved(other)), &catalogue, &left.inspiration_rules),
            None
        );
        let kept = left.inspiration_rules[0].id;
        assert_eq!(
            chosen_inspiration(Some(&saved(kept)), &catalogue, &left.inspiration_rules),
            Some(kept)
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
        // A new campaign uses the SRD 5.2.1 package's table: 5 at level 3 have Low 750.
        let package = budgets().expect("the package has the table");
        assert_eq!(rated(Some(package.clone())).budgets, [750, 1125, 2000]);
        // A house rule in the campaign's own notes takes the place of the package's.
        let house = "{implementation: dnd2024:rules_combat_encounters_step_2_determine_your_xp_budget, parameters: {per_character_xp: [{level: 3, low: 200, moderate: 300, high: 500}]}}";
        inspiration_note(dir.path(), "House budget", house);
        assert_eq!(rated(budgets()).budgets, [1000, 1500, 2500]);
        // Two house tables and no way to tell which: no table, so no word.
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

    // These staging tests select the exact bytes to exercise rollback independently
    // of the run parser. The page supplies only rows from the verified index.
    impl Options {
        fn runs_left_in(&self, old: &Self, campaign: &Campaign) -> Result<Vec<PathBuf>, String> {
            runs_left(&old.directory(campaign)?, &self.directory(campaign)?)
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
                review.record(path, Some(crate::file_batch::BytesPrint::of(&bytes)));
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
    fn a_settings_conflict_leaves_the_old_runs_and_removes_staged_copies() {
        let (dir, campaign) = temp_campaign(campaign);
        let old = Options::default();
        let next = Options {
            folder: "Moved".into(),
            ..old.clone()
        };
        let source = old.directory(&campaign).unwrap();
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("run.json"), b"saved run").unwrap();
        assert!(
            next.move_runs_and_save(&old, &campaign, "stale manifest")
                .is_err()
        );
        assert_eq!(fs::read(source.join("run.json")).unwrap(), b"saved run");
        assert!(!next.directory(&campaign).unwrap().join("run.json").exists());

        // A failed folder sync comes after the manifest change. The saved folder must
        // contain the run, and the original stays until the copy is safe.
        let document = CampaignDocument::load(&campaign).unwrap();
        crate::file_batch::fail_folder_sync(true);
        let moved = next.move_runs_and_save(&old, &campaign, &document.text);
        crate::file_batch::fail_folder_sync(false);
        let catalogue = Catalogue::load(&[], Some(&campaign)).unwrap();
        let saved = Options::load(&campaign, &catalogue).unwrap();
        assert_eq!(saved.folder, next.folder);
        assert_eq!(
            fs::read(saved.directory(&campaign).unwrap().join("run.json")).ok(),
            Some(b"saved run".to_vec()),
            "a committed move keeps the run in the folder named by Campaign.md"
        );
        assert_eq!(fs::read(source.join("run.json")).unwrap(), b"saved run");
        let warning = moved.expect("the move wrote").expect("the sync failed");
        let manifest_folder = splat_content::file_fault::shown(dir.path());
        assert!(
            warning.contains("run.json") && warning.contains(manifest_folder.as_str()),
            "{warning}"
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
                },
                ..Rules::default()
            },
            ..Options::default()
        };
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
        let rule = "Rules/Encounter Initiative.md";
        let source = fs::read_to_string(dir.path().join(rule)).unwrap();
        let rule = Entry::parse(rule, &source).unwrap();
        assert_eq!(splat::content::validate(&[rule]).warnings.len(), 0);
        let text = fs::read_to_string(dir.path().join("Campaign.md")).unwrap();
        // A campaign with no house rule note gains no in-play key (F4), and one that states
        // no party no weigh-for key.
        assert!(!text.contains("splat_in_play"), "{text}");
        assert!(!text.contains("splat_weigh_for"), "{text}");
        assert!(options.save(&campaign, &document.text).is_err());
        assert_eq!(
            fs::read_to_string(dir.path().join("Campaign.md")).unwrap(),
            text
        );
        // Row 10: a stated party saves in its two keys and reads back.
        let campaign_md = dir.path().join("Campaign.md");
        let stated = |count, level| Options {
            rules: Rules {
                weigh_for: Some(crate::difficulty::Stated { count, level }),
                ..loaded.rules.clone()
            },
            ..loaded.clone()
        };
        stated(4, 3).save(&campaign, &text).unwrap();
        let saved = fs::read_to_string(&campaign_md).unwrap();
        let reload = || {
            let catalogue = Catalogue::load(&[], Some(&campaign)).unwrap();
            Options::load(&campaign, &catalogue).unwrap()
        };
        assert_eq!(reload().rules.weigh_for, stated(4, 3).rules.weigh_for);
        // Splat keeps words it did not write: a comment on the level's line and a key of the
        // DM's own beside it stay, byte for byte, when the level changes.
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
        // A value that does not read is no stated party; the rest of the settings load.
        let changed = fs::read_to_string(&campaign_md).unwrap();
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
            kind.note_directory(&campaign, inside.to_str().unwrap())
                .unwrap(),
            "Combat/Fights"
        );
    }
}
