//! The run settings and the combat folders of a campaign as the DM edits them. An edit keeps the
//! value the file held, so a change of the file under it shows.

use super::*;
use crate::design::Save;
use crate::encounter_run::{Phase, RunFolderFault, Standing, UnreadKind};
use crate::encounter_settings::{
    CombatFolder, Grouping, ReviewedRuns, Rules, move_runs, run_directory, runs_left, same_folder,
    save_folder,
};
use splat::content::layout::FlagKind;
use splat_campaign::history;
use splat_content::recovery::{Drafts, Kind};
use splat_content_ui::requests::Ask;

#[derive(Clone, Copy)]
pub enum PartyNumber {
    Characters,
    Level,
}

impl PartyNumber {
    pub fn label(self) -> &'static str {
        match self {
            Self::Characters => "Characters",
            Self::Level => "Level",
        }
    }
}

pub struct InspirationChoices {
    pub rules: Vec<(Uuid, String)>,
    pub chosen: Option<Uuid>,
}

pub struct RunForm {
    pub initiative_wait: Option<&'static str>,
    pub grouping: Grouping,
    pub roster_ties: bool,
    pub dead_leave: bool,
    pub inspiration: Option<InspirationChoices>,
    pub inspiration_unset: bool,
    pub house_rules: Vec<(Uuid, String, Option<bool>)>,
    pub weigh_for: Option<(u64, u64)>,
    pub previous_party: Option<(u64, u64)>,
    rejected: BTreeMap<String, String>,
    pub has_party: bool,
}

impl RunForm {
    pub fn rejected(&self, field: PartyNumber) -> Option<&str> {
        self.rejected.get(field.label()).map(String::as_str)
    }
}

/// A line over a settings form: what is wrong, and the choices it leaves.
pub struct Note {
    pub words: String,
    pub tone: Tone,
    pub choices: Vec<(&'static str, NoteAct)>,
    pub file: Option<PathBuf>,
}

#[derive(Clone, Copy)]
pub enum NoteAct {
    MoveRuns,
    LeaveRuns,
    /// Of a folder, or of the rules.
    KeepMine(Option<CombatFolder>),
}

fn problem(words: impl Into<String>) -> Note {
    Note {
        words: words.into(),
        tone: Tone::Error,
        choices: Vec::new(),
        file: None,
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Edit {
    was: Value,
    now: Value,
}

/// The edited fields by name.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
struct Edits(BTreeMap<String, Edit>);

impl Edits {
    fn set(&mut self, field: &str, file: Value, now: Value) {
        if now == file {
            self.0.remove(field);
        } else {
            let edit = self.0.entry(field.into());
            edit.or_insert(Edit {
                was: file,
                now: Value::Null,
            })
            .now = now;
        }
    }

    fn clashes(&self, file: impl Fn(&str) -> Option<Value>) -> impl Iterator<Item = &str> {
        self.0.iter().filter_map(move |(field, edit)| {
            let value = file(field)?;
            (edit.was != value && edit.now != value).then_some(field.as_str())
        })
    }

    fn settle(&mut self, file: impl Fn(&str) -> Option<Value>) {
        self.0
            .retain(|field, edit| file(field).is_none_or(|value| edit.now != value));
    }

    fn keep(&mut self, file: impl Fn(&str) -> Option<Value>) {
        for (field, edit) in &mut self.0 {
            if let Some(value) = file(field) {
                edit.was = value;
            }
        }
    }
}

const GROUPING: &str = "grouping";
const TIES: &str = "roster_ties";
const DEAD: &str = "dead_keep_turns";
const INSPIRATION: &str = "inspiration";
const PARTY: &str = "party";
const INITIATIVE_FIELDS: [&str; 3] = [GROUPING, TIES, DEAD];

/// A missing value cannot settle or conflict with an edit.
fn saved_rules(file: &crate::encounter_settings::Options) -> impl Fn(&str) -> Option<Value> {
    let unread = file.unread_initiative();
    move |field| {
        if unread && INITIATIVE_FIELDS.contains(&field) {
            return None;
        }
        rule(&file.rules, field)
    }
}

/// The value before edits. A field with another name is a house rule in play.
fn rule(rules: &Rules, field: &str) -> Option<Value> {
    let value = match field {
        GROUPING => serde_yaml_ng::to_value(rules.initiative.grouping),
        TIES => Ok(rules.initiative.roster_ties.into()),
        DEAD => Ok(rules.initiative.dead_keep_turns.into()),
        INSPIRATION => serde_yaml_ng::to_value(rules.inspiration_choice),
        PARTY => serde_yaml_ng::to_value(rules.weigh_for),
        id => Ok(rules.switched_on(Uuid::parse_str(id).ok()?)?.into()),
    };
    value.ok()
}

fn put<T: serde::de::DeserializeOwned>(to: &mut T, value: &Value) {
    if let Ok(value) = serde_yaml_ng::from_value(value.clone()) {
        *to = value;
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct RulesDraft {
    edits: Edits,
    /// Party numbers that are not in range yet.
    typed: BTreeMap<String, String>,
    party_before: Option<crate::difficulty::Stated>,
}

impl RulesDraft {
    fn edits_initiative(&self) -> bool {
        INITIATIVE_FIELDS
            .iter()
            .any(|&field| self.edits.0.contains_key(field))
    }

    fn edits_house_rules(&self) -> bool {
        self.edits
            .0
            .keys()
            .any(|field| Uuid::parse_str(field).is_ok())
    }

    /// The locked controls and Save explain the same pending edit.
    fn selected_rule_wait(
        &self,
        file: &crate::encounter_settings::Options,
    ) -> Option<&'static str> {
        let fault = file.initiative().err()?;
        Some(if self.edits_initiative() {
            "Fix the selected initiative rule before saving."
        } else {
            fault.repair
        })
    }

    fn over(&self, file: &Rules) -> Rules {
        let mut rules = file.clone();
        for (field, edit) in &self.edits.0 {
            match field.as_str() {
                GROUPING => put(&mut rules.initiative.grouping, &edit.now),
                TIES => put(&mut rules.initiative.roster_ties, &edit.now),
                DEAD => put(&mut rules.initiative.dead_keep_turns, &edit.now),
                INSPIRATION => put(&mut rules.inspiration_choice, &edit.now),
                PARTY => put(&mut rules.weigh_for, &edit.now),
                id => {
                    let (Ok(list), Ok(id)) = (&mut rules.in_play, Uuid::parse_str(id)) else {
                        continue;
                    };
                    list.retain(|on| *on != id);
                    if edit.now == Value::Bool(true) {
                        list.push(id);
                    }
                }
            }
        }
        rules
    }

    fn is_empty(&self) -> bool {
        self.edits.0.is_empty() && self.typed.is_empty()
    }
}

#[derive(Default)]
pub(super) struct Settings {
    rules: RulesDraft,
    folders: Edits,
    /// The form that the last save wrote: a folder's label, or `RULES`.
    saved: Option<&'static str>,
    failed: BTreeMap<&'static str, String>,
    left: Memo<Revision, Arc<RunsLeft>>,
    pub acts: Acts<Encounters>,
}

const RULES: &str = "Run settings";
const HOUSE_RULE: &str = "house rule";
const FIX_LIST_TO_SAVE: &str = "Fix the house rule list before saving.";
const CHOOSE_CONFLICT: &str = "Keep your changes below, or discard them.";
const CHOOSE_MOVE: &str = "Choose below to move the fights or not.";

impl Settings {
    /// Meet the file as it is after a read.
    pub fn read(&mut self, file: &crate::encounter_settings::Options) {
        self.rules.edits.settle(saved_rules(file));
        self.folders.settle(|label| Some(folder_value(file, label)));
    }

    /// The form was edited: what was said about it ends.
    fn edited(&mut self, form: &'static str) {
        self.acts.changed(form);
        self.failed.remove(form);
        self.saved.take_if(|saved| *saved == form);
    }
}

fn folder_value(file: &crate::encounter_settings::Options, label: &str) -> Value {
    let kind = CombatFolder::ALL
        .into_iter()
        .find(|kind| kind.label() == label);
    kind.map_or(Value::Null, |kind| kind.value(file).raw().clone())
}

/// What stays in the old run folder.
#[derive(Default)]
struct RunsLeft {
    files: usize,
    unfinished: usize,
    unread: usize,
    foreign: usize,
    duplicate: bool,
    single: Option<String>,
    links: Option<String>,
    reviewed: ReviewedRuns,
}

impl RunsLeft {
    fn movable(&self) -> bool {
        self.files > 0 && !self.duplicate
    }

    fn review(runs: &snapshot::Runs) -> Self {
        let mut left = Self::default();
        for row in runs.rows.iter() {
            let print = runs
                .rows
                .observed_file(&row.path)
                .and_then(|file| file.print);
            left.reviewed.record(row.path.clone(), print);
            if print.is_none() {
                left.unread += 1;
                continue;
            }
            left.files += 1;
            left.unfinished += usize::from(row.standing == Standing::Unfinished);
            if runs.rows.len() == 1 && runs.unread_files.is_empty() {
                let state = row.label.split(" · Last: ").next().unwrap_or(&row.label);
                left.single = Some(format!("{} ({state}).", row.encounter));
            }
            let twin = row
                .id
                .is_some_and(|id| runs.rows.with_id(id).nth(1).is_some());
            left.duplicate |= twin;
        }
        for file in runs.unread_files.values() {
            match file.kind {
                UnreadKind::Other => continue,
                UnreadKind::Link => {
                    left.reviewed.record_link(file.path.to_path_buf());
                    continue;
                }
                UnreadKind::Foreign => left.foreign += 1,
                UnreadKind::File => left.unread += 1,
            }
            left.reviewed.record(file.path.to_path_buf(), None);
        }
        let links = left.reviewed.links();
        if let Some(first) = links.first() {
            let name = splat_content::file_fault::shown(first);
            let count = design::count(links.len(), "symbolic link", "symbolic links");
            left.links = Some(format!(" Splat leaves {count} here, including {name}."));
        }
        left
    }

    fn words(&self, saved: &str) -> String {
        let mut words = self.single.clone().unwrap_or_else(|| {
            if self.files == 0 {
                return format!("Splat found no readable fights for this campaign in {saved}.");
            }
            let fights = design::count(self.files, "saved fight", "saved fights");
            let are = if self.unfinished == 1 { "is" } else { "are" };
            format!("{fights} in {saved}. {} {are} unfinished.", self.unfinished)
        });
        if self.unread > 0 {
            let they = if self.unread == 1 {
                "it is"
            } else {
                "they are"
            };
            let n = self.unread;
            words += &format!(" Splat cannot read {n}, so whether {they} unfinished is unknown.");
        }
        if self.foreign > 0 {
            let files = design::count(self.foreign, "file", "files");
            words += &format!(" Other campaigns own {files}.");
        }
        if self.foreign + self.unread > 0 {
            words += " These files stay here.";
        }
        if let Some(links) = &self.links {
            words += links;
        }
        if self.duplicate {
            words += " Resolve duplicate fight IDs before moving fights.";
        } else if self.files > 0 {
            words +=
                " Move fights and save transfers this campaign’s fights. You cannot undo a move.";
        }
        words
            + &format!(
                " Save without moving leaves all files in {saved}. Splat will no longer list them."
            )
    }
}

fn repairable_choices(snapshot: &Snapshot, campaign: Uuid) -> impl Iterator<Item = &str> {
    let note = snapshot.catalogue.entries.get(&campaign);
    note.into_iter()
        .flat_map(|note| &note.entry.flags)
        .filter(move |flag| {
            flag.kind == FlagKind::RuleChoice && snapshot.options.can_repair_choice(flag.line)
        })
        .map(|flag| flag.message.as_str())
}

impl Encounters {
    pub fn recover_settings(&mut self, drafts: &mut Drafts) {
        if self.active.as_ref().map(|active| active.id) != drafts.campaign() {
            return;
        }
        let (draft, kept) = drafts.claim::<RulesDraft>(&self.draft_editor, Kind::RUN_SETTINGS);
        if let Some(kept) = kept {
            self.settings.rules = kept;
            if let Some(snapshot) = &self.snapshot {
                self.settings.read(&snapshot.options);
            }
        }
        draft.changes(drafts, self.settings_unsaved(), || &self.settings.rules);
    }

    pub fn settings_acts(&mut self) -> &mut Acts<Self> {
        &mut self.settings.acts
    }

    /// The results of the run settings, or of one folder.
    pub fn settings_results(
        &self,
        folder: Option<CombatFolder>,
    ) -> impl Iterator<Item = &design::acts::Act<Self>> {
        let folder = folder.map(CombatFolder::label);
        self.settings.acts.shown(move |form| match folder {
            Some(folder) => form == folder,
            None => Self::rules_form(form),
        })
    }

    pub fn rules_form(form: &str) -> bool {
        [RULES, HOUSE_RULE].contains(&form)
    }

    pub fn settings_unsaved(&self) -> bool {
        !self.settings.rules.is_empty()
    }

    pub fn folder_unsaved(&self, kind: CombatFolder) -> bool {
        self.settings.folders.0.contains_key(kind.label())
    }

    pub fn edited_folder(&self) -> Option<CombatFolder> {
        CombatFolder::ALL
            .into_iter()
            .find(|&kind| self.folder_unsaved(kind))
    }

    pub(crate) fn settings_draft_waits(&self) -> Option<&'static str> {
        if self.settings_unsaved() {
            Some("Save or discard the changes in Campaign, Rules and runs first.")
        } else if self.edited_folder().is_some() {
            Some("Save or discard the folder changes in Campaign, Link and folder first.")
        } else {
            None
        }
    }

    pub fn run_form(&self) -> Option<RunForm> {
        let snapshot = self.snapshot.as_ref()?;
        let draft = &self.settings.rules;
        let now = draft.over(&snapshot.options.rules);
        let rules = &now.inspiration_rules;
        let named = rules
            .iter()
            .map(|rule| (rule.id, format!("{}: {}", rule.name, rule.effect.effect())));
        let numbers = |party: crate::difficulty::Stated| (party.count, party.level);
        let house = now.house_rules.iter();
        Some(RunForm {
            initiative_wait: draft.selected_rule_wait(&snapshot.options),
            grouping: now.initiative.grouping,
            roster_ties: now.initiative.roster_ties,
            dead_leave: !now.initiative.dead_keep_turns,
            inspiration_unset: rules.len() > 1 && now.inspiration().is_none(),
            inspiration: (rules.len() > 1).then(|| InspirationChoices {
                rules: named.collect(),
                chosen: now.inspiration_choice,
            }),
            house_rules: house
                .map(|(id, name)| (*id, name.clone(), now.switched_on(*id)))
                .collect(),
            weigh_for: now.weigh_for.map(numbers),
            rejected: draft.typed.clone(),
            previous_party: draft.party_before.map(numbers),
            has_party: !snapshot.scale.party.is_empty(),
        })
    }

    fn set_rule(&mut self, field: &str, value: impl Serialize) {
        if let (Some(snapshot), Ok(value)) = (&self.snapshot, serde_yaml_ng::to_value(value))
            && (!INITIATIVE_FIELDS.contains(&field) || snapshot.options.initiative().is_ok())
            && let Some(file) = rule(&snapshot.options.rules, field)
        {
            self.settings.rules.edits.set(field, file, value);
            self.settings.edited(RULES);
        }
    }

    pub fn set_grouping(&mut self, mode: Grouping) {
        self.set_rule(GROUPING, mode);
    }

    pub fn set_roster_ties(&mut self, on: bool) {
        self.set_rule(TIES, on);
    }

    pub fn set_dead_leave(&mut self, on: bool) {
        self.set_rule(DEAD, !on);
    }

    pub fn set_inspiration(&mut self, id: Uuid) {
        self.set_rule(INSPIRATION, id);
    }

    pub fn set_in_play(&mut self, id: Uuid, on: bool) {
        self.set_rule(&id.to_string(), on);
    }

    pub fn set_weigh_for(&mut self, stated: Option<(u64, u64)>) {
        let (most, highest) = crate::encounter_settings::WEIGH_FOR_MOST;
        let stated = stated.map(|(count, level)| crate::difficulty::Stated {
            count: count.clamp(1, most),
            level: level.clamp(1, highest),
        });
        let form = self.run_form().filter(|_| stated.is_none());
        self.settings.rules.party_before = form
            .and_then(|form| form.weigh_for)
            .map(|(count, level)| crate::difficulty::Stated { count, level });
        if stated.is_none() {
            self.settings.rules.typed.clear();
        }
        self.set_rule(PARTY, stated);
    }

    pub fn review_party(&mut self, field: PartyNumber, input: &Result<i64, String>) {
        let form = self.run_form();
        let Some((mut count, mut level)) = form.and_then(|form| form.weigh_for) else {
            return;
        };
        let typed = &mut self.settings.rules.typed;
        match input {
            Ok(number) => {
                typed.remove(field.label());
                let number = u64::try_from(*number).unwrap_or(1);
                match field {
                    PartyNumber::Characters => count = number,
                    PartyNumber::Level => level = number,
                }
            }
            Err(words) => {
                typed.insert(field.label().into(), words.clone());
            }
        }
        self.set_weigh_for(Some((count, level)));
    }

    /// Why the settings cannot be written now.
    fn settings_wait(&self, save: bool) -> Option<&'static str> {
        let running = matches!(self.run.as_ref()?.state().phase, Phase::Running);
        Some(match (running, save) {
            (true, true) => "Pause the fight to save run settings.",
            (false, true) => "Close the fight to save run settings.",
            (true, false) => "Pause the fight first. Making a note also puts its rule in play.",
            (false, false) => "Close the fight first. Making a note also puts its rule in play.",
        })
    }

    /// What the save row of `form` shows. An unchanged form does not say why Save waits.
    fn form_save(
        &self,
        form: &'static str,
        changed: bool,
        waits: Option<&'static str>,
    ) -> Save<'static> {
        Save {
            changed,
            waits: waits.filter(|_| changed).map(Into::into),
            failed: self.settings.failed.contains_key(form),
            saved: self.settings.saved == Some(form),
            ..Default::default()
        }
    }

    /// Save can repair an unread choice with no other change.
    pub fn run_save(&self, active: &Campaign) -> Option<Save<'static>> {
        let snapshot = self.snapshot.as_ref()?;
        let draft = &self.settings.rules;
        let changed = self.settings_unsaved();
        let repairs = repairable_choices(snapshot, active.id).next().is_some();
        let waits = if let Some(wait) = self.settings_wait(true) {
            Some(wait)
        } else if let Some(fault) = snapshot.options.blocked_initiative()
            && draft.edits_initiative()
        {
            Some(
                draft
                    .selected_rule_wait(&snapshot.options)
                    .unwrap_or(fault.repair),
            )
        } else if snapshot.options.rules.in_play.is_err() && draft.edits_house_rules() {
            Some(FIX_LIST_TO_SAVE)
        } else if draft
            .edits
            .clashes(saved_rules(&snapshot.options))
            .next()
            .is_some()
        {
            Some(CHOOSE_CONFLICT)
        } else {
            (!draft.typed.is_empty()).then_some("Correct the fallback party numbers first.")
        };
        Some(Save {
            changed,
            repair: repairs.then(|| "Save replaces the unread choice".into()),
            ..self.form_save(RULES, changed || repairs, waits)
        })
    }

    pub fn save_run_settings(&mut self, active: &Campaign) {
        if !self.run_save(active).is_some_and(|save| save.can_save()) {
            return;
        }
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let mut options = snapshot.options.clone();
        options.rules = self.settings.rules.over(&options.rules);
        let wrote = options.save(active, &snapshot.campaign_text);
        self.settings.edited(RULES);
        match wrote {
            Ok(()) => {
                self.settings.rules = RulesDraft::default();
                self.settings.saved = Some(RULES);
                self.read_after_write();
            }
            Err(error) => {
                self.settings.failed.insert(RULES, error);
            }
        }
    }

    pub fn discard_run_settings(&mut self) {
        let draft = std::mem::take(&mut self.settings.rules);
        self.settings.edited(RULES);
        let words = "Discarded the run settings draft.";
        let undo = "Undo discard of Run settings";
        self.settings.acts.done(RULES, words, undo, move |world| {
            world.settings.rules = draft.clone();
            Ok(())
        });
    }

    pub fn say_settings_error(&mut self, error: String) {
        self.settings.failed.insert(RULES, error);
    }

    pub fn settings_file(&self) -> Option<&str> {
        Some(&self.snapshot.as_ref()?.campaign_path)
    }

    /// What is wrong with the rules in the campaign file.
    pub fn rule_warnings(&self, active: &Campaign) -> Vec<Note> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let mut notes: Vec<_> = repairable_choices(snapshot, active.id)
            .map(|words| Note {
                tone: Tone::Warning,
                ..problem(words)
            })
            .collect();
        if let Some(last) = notes.last_mut() {
            last.words += " Save replaces it with the settings here.";
        }
        if let Err(why) = &snapshot.options.rules.in_play {
            notes.push(problem(why));
        }
        if let Some(last) = notes.last_mut() {
            last.file = Some(active.path.join(&snapshot.campaign_path));
        }
        let edited = self.settings.rules.edits_initiative();
        if let Some(fault) = snapshot.options.blocked_initiative()
            && (edited || snapshot.options.unread_initiative())
        {
            let mut words = fault.reason.clone();
            if fault.unread_line.is_some() {
                words += " Splat uses the default initiative.";
            }
            if !edited {
                words.push(' ');
                words += fault.repair;
            }
            notes.push(Note {
                tone: fault.tone,
                ..problem(words)
            });
        }
        notes
    }

    pub fn run_settings_notes(&self) -> Vec<Note> {
        let mut notes = Vec::new();
        // Choosing a different rule can change initiative without editing either rule note.
        // Name the current sources of the conflicting values, each once.
        let mut sources = Vec::new();
        if let Some(snapshot) = &self.snapshot {
            let options = &snapshot.options;
            for field in self.settings.rules.edits.clashes(saved_rules(options)) {
                let source = if INITIATIVE_FIELDS.contains(&field) {
                    options
                        .initiative_source()
                        .unwrap_or("the default initiative rule")
                } else {
                    &snapshot.campaign_path
                };
                if !sources.contains(&source) {
                    sources.push(source);
                }
            }
        }
        if !sources.is_empty() {
            notes.push(Note {
                tone: Tone::Warning,
                choices: vec![("Keep my changes", NoteAct::KeepMine(None))],
                ..problem(format!(
                    "Your changes conflict with the settings in {}.",
                    splat_campaign::and_list(&sources)
                ))
            });
        }
        notes.extend(self.settings.failed.get(RULES).map(problem));
        notes
    }

    // House rules.

    pub fn pending_house_rules(&self) -> Option<String> {
        let edits = &self.settings.rules.edits.0;
        if edits.is_empty() {
            return None;
        }
        let rules = &self.snapshot.as_ref()?.options.rules;
        let switches = rules
            .house_rules
            .iter()
            .filter_map(|(id, name)| {
                let edit = edits.get(&id.to_string())?;
                let change = if edit.now == Value::Bool(true) {
                    "on"
                } else {
                    "off"
                };
                Some(format!("“{name}” is switched {change} but not saved."))
            })
            .collect::<Vec<_>>();
        (!switches.is_empty()).then(|| {
            let next = if rules.in_play.is_err() {
                FIX_LIST_TO_SAVE
            } else {
                "Choose Save run settings to apply the changes."
            };
            format!("{} {next}", switches.join(" "))
        })
    }

    pub fn house_rule_notes(&self) -> Option<usize> {
        Some(self.snapshot.as_ref()?.options.rules.house_rules.len())
    }

    pub fn make_house_rule_blocked(&self) -> Option<&'static str> {
        let Some(snapshot) = &self.snapshot else {
            return Some("Wait for the campaign’s settings to be read.");
        };
        if snapshot.options.rules.in_play.is_err() {
            return Some("Fix the house rule list before making a note.");
        }
        let rules = self.settings_unsaved();
        let rules = rules.then_some("Save or discard the changes in Rules and runs first.");
        self.settings_wait(false).or(rules)
    }

    pub fn make_house_rule_note(&mut self, active: &Campaign) -> Result<(), String> {
        if let Some(reason) = self.make_house_rule_blocked() {
            return Err(reason.to_owned());
        }
        let made = crate::encounter_settings::make_house_rule_note(active, None)?;
        let words = format!("Made {} and put it in play.", made.entry.name);
        let (act, id) = (made.act, made.entry.id);
        let undo = "Undo add house rule note";
        self.settings
            .acts
            .done(HOUSE_RULE, words, undo, move |world| {
                act.undo()?;
                world.read_after_write();
                Ok(())
            });
        let edit = move |world: &mut Self| world.asks.push(Ask::Rule(id));
        self.settings.acts.offer("Edit rule", edit);
        self.read_after_write();
        Ok(())
    }

    pub fn made_rule(&self) -> Option<&design::acts::Act<Self>> {
        self.settings.acts.of(HOUSE_RULE)
    }

    // Folders.

    pub fn folder(&self, kind: CombatFolder) -> Option<&str> {
        let file = kind.value(&self.snapshot.as_ref()?.options).as_str();
        let edit = self.settings.folders.0.get(kind.label());
        Some(edit.and_then(|edit| edit.now.as_str()).unwrap_or(file))
    }

    pub fn set_folder(&mut self, kind: CombatFolder, words: &str) {
        if kind == CombatFolder::Runs
            && !self.folder_unsaved(kind)
            && let Some(active) = self.active.clone()
        {
            self.read_runs_again(&active);
        }
        if let Some(snapshot) = &self.snapshot {
            let file = folder_value(&snapshot.options, kind.label());
            self.settings.folders.set(kind.label(), file, words.into());
            self.settings.edited(kind.label());
        }
    }

    fn folder_clash(&self, kind: CombatFolder) -> bool {
        let edit = self.settings.folders.0.get(kind.label());
        let file = self.snapshot.as_ref();
        let file = file.map(|snapshot| folder_value(&snapshot.options, kind.label()));
        edit.zip(file)
            .is_some_and(|(edit, file)| edit.was != file && edit.now != file)
    }

    /// What a change of the run folder leaves behind; nothing when there is no change.
    fn runs_left_now(&mut self, active: &Campaign) -> Result<Option<Arc<RunsLeft>>, String> {
        let words = self.folder(CombatFolder::Runs).unwrap_or_default();
        let Some(snapshot) = self.snapshot.as_ref() else {
            return Ok(None);
        };
        if !self.folder_unsaved(CombatFolder::Runs) {
            return Ok(None);
        }
        let target = run_directory(words, active)?;
        if target.is_file() {
            return Err("Choose a folder for saved fights, not a file.".into());
        }
        let source = snapshot.runs_directory(active);
        if source.map_or(true, |source| same_folder(&source, &target)) {
            return Ok(None);
        }
        match &snapshot.runs.unread {
            None | Some(RunFolderFault::Missing(_)) => {}
            Some(fault) => return Err(fault.message()),
        }
        let left = self
            .settings
            .left
            .get_or(snapshot.runs.read.revision(), || {
                Arc::new(RunsLeft::review(&snapshot.runs))
            });
        Ok((!left.reviewed.is_empty()).then(|| Arc::clone(left)))
    }

    pub fn folder_save(&mut self, kind: CombatFolder, active: &Campaign) -> Option<Save<'static>> {
        self.snapshot.as_ref()?;
        let left = match kind {
            CombatFolder::Runs => self.runs_left_now(active),
            _ => Ok(None),
        };
        let waits = if let Some(wait) = self.settings_wait(true) {
            Some(wait)
        } else if self.folder_clash(kind) {
            Some(CHOOSE_CONFLICT)
        } else {
            match left {
                Err(_) => Some("Check the run folder below."),
                Ok(Some(left)) if left.movable() => Some(CHOOSE_MOVE),
                Ok(Some(_)) => Some("Choose below to leave these files in place."),
                Ok(None) => None,
            }
        };
        Some(self.form_save(kind.label(), self.folder_unsaved(kind), waits))
    }

    pub fn save_folder(&mut self, kind: CombatFolder, active: &Campaign) {
        self.commit_folder(kind, active, None);
    }

    /// `runs`: the DM chose to move the runs, or to leave them.
    fn commit_folder(&mut self, kind: CombatFolder, active: &Campaign, runs: Option<bool>) {
        let held = self.settings_wait(true).is_some();
        if held || !self.folder_unsaved(kind) || self.folder_clash(kind) {
            return;
        }
        let words = self.folder(kind).unwrap_or_default().trim().to_owned();
        let wrote = self.write_folder(kind, &words, active, runs);
        self.settings.edited(kind.label());
        match wrote {
            Ok(warning) => {
                self.settings.folders.0.remove(kind.label());
                self.settings.saved = Some(kind.label());
                self.settings
                    .failed
                    .extend(warning.map(|words| (kind.label(), words)));
                self.read_after_write();
            }
            Err(error) => {
                self.settings.failed.insert(kind.label(), error);
                if kind == CombatFolder::Runs {
                    self.read_runs_again(active);
                }
            }
        }
    }

    fn write_folder(
        &mut self,
        kind: CombatFolder,
        words: &str,
        active: &Campaign,
        runs: Option<bool>,
    ) -> Result<Option<String>, String> {
        let left = match kind {
            CombatFolder::Runs => self.runs_left_now(active)?,
            _ => None,
        };
        let snapshot = self.snapshot.as_ref().ok_or(STILL_READING)?;
        let baseline = &snapshot.campaign_text;
        if kind == CombatFolder::Runs
            && let Ok(source) = snapshot.runs_directory(active)
        {
            let target = run_directory(words, active)?;
            match (left, runs) {
                (None, _) if runs_left(&source, &target)?.is_empty() => {}
                (Some(left), Some(true)) if left.movable() => {
                    let old = snapshot.options.folder.as_str();
                    return move_runs(words, old, active, baseline, &left.reviewed);
                }
                (Some(left), Some(false)) => left.reviewed.check(&source, &target)?,
                _ => return Err(CHOOSE_MOVE.into()),
            }
        }
        save_folder(kind, words, active, baseline).map(|_| None)
    }

    pub fn discard_folder(&mut self, kind: CombatFolder) {
        let label = kind.label();
        let Some(edit) = self.settings.folders.0.remove(label) else {
            return;
        };
        self.settings.edited(label);
        let words = design::discarded_draft(label);
        let undo = format!("Undo discard of {}", label.to_lowercase());
        self.settings.acts.done(label, words, undo, move |world| {
            world.settings.folders.0.insert(label.into(), edit.clone());
            Ok(())
        });
    }

    pub fn folder_notes(&mut self, kind: CombatFolder, active: &Campaign) -> Vec<Note> {
        let left = match kind {
            CombatFolder::Runs => self.runs_left_now(active),
            _ => Ok(None),
        };
        let clash = self.folder_clash(kind);
        let held = self.has_run() || clash;
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let file = kind.value(&snapshot.options);
        let saved = file.as_str();
        let mut notes = Vec::new();
        match left {
            Err(error) => notes.push(problem(error)),
            Ok(Some(left)) => {
                let mut choices = vec![("Save without moving", NoteAct::LeaveRuns)];
                if left.movable() {
                    choices.insert(0, ("Move fights and save", NoteAct::MoveRuns));
                }
                notes.push(Note {
                    tone: Tone::Warning,
                    choices: if held { Vec::new() } else { choices },
                    ..problem(left.words(saved))
                });
            }
            Ok(None) => {}
        }
        if !self.folder_unsaved(kind) {
            notes.extend(file.problem().map(problem));
        }
        if clash {
            let now = match saved.trim() {
                "" => "The file has no valid folder name.".to_owned(),
                saved => format!("The file now names {saved}."),
            };
            let label = kind.label();
            notes.push(Note {
                tone: Tone::Warning,
                choices: vec![("Keep my changes", NoteAct::KeepMine(Some(kind)))],
                ..problem(format!(
                    "{label} changed in {} after your edit. {now}",
                    snapshot.campaign_path
                ))
            });
        }
        notes.extend(self.settings.failed.get(kind.label()).map(problem));
        notes
    }

    pub fn note_act(&mut self, act: NoteAct) {
        let (Some(active), Some(snapshot)) = (self.active.clone(), &self.snapshot) else {
            return;
        };
        let options = &snapshot.options;
        if let NoteAct::KeepMine(kind) = act {
            let rule = options.initiative_source().filter(|_| kind.is_none());
            for file in [Some(&*snapshot.campaign_path), rule].into_iter().flatten() {
                if let Err(why) = history::keep_first(&active.path.join(file)) {
                    let form = kind.map_or(RULES, CombatFolder::label);
                    self.settings.failed.insert(form, why);
                    return;
                }
            }
        }
        match act {
            NoteAct::MoveRuns => self.commit_folder(CombatFolder::Runs, &active, Some(true)),
            NoteAct::LeaveRuns => self.commit_folder(CombatFolder::Runs, &active, Some(false)),
            NoteAct::KeepMine(None) => self.settings.rules.edits.keep(saved_rules(options)),
            NoteAct::KeepMine(Some(kind)) => {
                if let Some(edit) = self.settings.folders.0.get_mut(kind.label()) {
                    edit.was = folder_value(options, kind.label());
                }
            }
        }
    }
}
