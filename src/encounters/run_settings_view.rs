//! Campaign → Rules and runs, and the folder blocks on Link and folder.

#![warn(deprecated)]
use super::settings_drafts::FolderResult;
use super::{
    CHOOSE_CONFLICT, CHOOSE_MOVE, Encounters, FooterPress, KeptResult, Snapshot, rule_choices,
    settings_drafts,
};
use crate::campaigns::Campaigns;
use crate::design;
use crate::design::outcome::plain::PlainLine;
use crate::encounter_settings::{CombatFolder, Grouping};
use crate::persistence::Campaign;
use crate::state_context::StateContext;
use uuid::Uuid;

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
    pub grouping: Grouping,
    pub roster_ties: bool,
    pub inspiration: Option<InspirationChoices>,
    pub inspiration_unset: bool,
    pub house_rules: Vec<(Uuid, String, bool)>,
    pub weigh_for: Option<(u64, u64)>,
    pub previous_party: Option<(u64, u64)>,
    rejected: super::RejectedNumbers,
    pub has_party: bool,
    pub weigh_most: (u64, u64),
}

impl RunForm {
    pub fn rejected(&self, field: PartyNumber) -> Option<&str> {
        self.rejected.get(field.label())
    }
}

pub struct RunRow<'a> {
    pub state: design::DraftState<'a>,
    pub changed: bool,
}

impl Encounters {
    pub fn run_settings_prepare(&mut self, ctx: &StateContext, campaigns: &Campaigns) {
        self.poll(ctx, campaigns);
    }

    pub fn run_form(&self) -> Option<RunForm> {
        let options = self
            .settings
            .rules
            .over(&self.snapshot.as_ref()?.saved_options.rules);
        let rules = &options.inspiration_rules;
        let inspiration = (rules.len() > 1).then(|| InspirationChoices {
            rules: rules
                .iter()
                .map(|rule| (rule.id, format!("{}: {}", rule.name, rule.effect.effect())))
                .collect(),
            chosen: options.inspiration_choice,
        });
        Some(RunForm {
            grouping: options.initiative.grouping,
            roster_ties: options.initiative.roster_ties,
            inspiration_unset: rules.len() > 1 && options.inspiration().is_none(),
            inspiration,
            house_rules: options
                .house_rules
                .iter()
                .map(|(id, name)| (*id, name.clone(), options.in_play.contains(id)))
                .collect(),
            weigh_for: options.weigh_for.map(|stated| (stated.count, stated.level)),
            rejected: self.settings.rules.rejected.clone(),
            previous_party: self
                .settings
                .rules
                .previous_party
                .map(|party| (party.count, party.level)),
            has_party: !self.snapshot.as_ref()?.scale.party.is_empty(),
            weigh_most: crate::encounter_settings::WEIGH_FOR_MOST,
        })
    }

    fn edit_rules(
        &mut self,
        edit: impl FnOnce(&mut settings_drafts::RulesDraft, &crate::encounter_settings::Rules),
    ) {
        if let Some(snapshot) = &self.snapshot {
            edit(&mut self.settings.rules, &snapshot.saved_options.rules);
            self.settings.rules_error = None;
        }
    }

    pub fn folder(&self, kind: CombatFolder) -> Option<&str> {
        let snapshot = self.snapshot.as_ref()?;
        Some(
            self.settings
                .folder(kind)
                .draft
                .shown(kind.value(&snapshot.saved_options))
                .as_str(),
        )
    }

    pub fn want_run_folder_focus(&mut self) {
        self.run_folder_focus = true;
    }

    pub fn take_run_folder_focus(&mut self) -> bool {
        std::mem::take(&mut self.run_folder_focus)
    }

    pub fn set_folder(&mut self, kind: CombatFolder, words: &str) {
        if kind == CombatFolder::Runs
            && !self.folder_unsaved(kind)
            && let Some(active) = self.active.clone()
        {
            self.read_runs_again(&active);
        }
        if let Some(snapshot) = &self.snapshot {
            let folder = self.settings.folder_mut(kind);
            folder
                .draft
                .set(kind.value(&snapshot.saved_options), words.into());
            folder.result = FolderResult::None;
        }
    }

    pub fn set_grouping(&mut self, mode: Grouping) {
        self.edit_rules(|draft, file| draft.set_grouping(file, mode));
    }

    pub fn set_roster_ties(&mut self, on: bool) {
        self.edit_rules(|draft, file| draft.set_roster_ties(file, on));
    }

    pub fn set_inspiration(&mut self, id: Uuid) {
        self.edit_rules(|draft, file| {
            if file.inspiration_rules.iter().any(|rule| rule.id == id) {
                draft.set_inspiration(file, Some(id));
            }
        });
    }

    pub fn set_weigh_for(&mut self, stated: Option<(u64, u64)>) {
        let (most, highest) = crate::encounter_settings::WEIGH_FOR_MOST;
        let stated = stated.map(|(count, level)| crate::difficulty::Stated {
            count: count.clamp(1, most),
            level: level.clamp(1, highest),
        });
        self.edit_rules(|draft, file| draft.set_weigh_for(file, stated));
    }

    pub fn review_party(&mut self, field: PartyNumber, input: &Result<i64, String>) {
        self.edit_rules(|draft, file| draft.review_party(file, field, input));
    }

    pub fn house_rule_notes(&self) -> Option<usize> {
        Some(
            self.snapshot
                .as_ref()?
                .saved_options
                .rules
                .house_rules
                .len(),
        )
    }

    pub fn make_house_rule_blocked(&self) -> Option<&'static str> {
        if self.snapshot.is_none() {
            return Some("Wait for the campaign’s settings to be read.");
        }
        settings_wait(self.run(), self.draft_dirty(), SettingsChange::MakeNote).or_else(|| {
            (!self.settings.rules.is_empty())
                .then_some("Save or discard the changes in Rules and runs first.")
        })
    }

    pub fn make_house_rule_note(
        &mut self,
        active: &Campaign,
    ) -> Result<crate::encounter_settings::MadeRule, String> {
        if let Some(reason) = self.make_house_rule_blocked() {
            return Err(reason.to_owned());
        }
        let made = crate::encounter_settings::make_house_rule_note(active)?;
        self.reload(active.clone());
        self.house_rule_made(made.clone());
        Ok(made)
    }

    pub fn say_settings_error(&mut self, error: String) {
        self.settings.rules_error = Some(error);
    }

    pub fn set_in_play(&mut self, id: Uuid, on: bool) {
        self.edit_rules(|draft, file| draft.set_in_play(file, id, on));
    }

    pub fn run_row<'a>(&mut self, active: &Campaign) -> Option<RunRow<'a>> {
        let open = settings_wait(self.run(), self.draft_dirty(), SettingsChange::Save);
        let snapshot = self.snapshot.as_ref()?;
        Some(run_row_of(
            snapshot,
            &self.settings.rules,
            active,
            open,
            &mut self.rules_saved,
            &mut self.discarded_rules,
        ))
    }

    pub fn folder_locked(&self, kind: CombatFolder) -> bool {
        kind == CombatFolder::Runs && self.draft_dirty()
    }

    pub fn folder_row<'a>(&mut self, kind: CombatFolder, active: &Campaign) -> Option<RunRow<'a>> {
        let wait = settings_wait(self.run(), self.folder_locked(kind), SettingsChange::Save);
        let left = if kind == CombatFolder::Runs {
            self.runs_left_now(active)
        } else {
            None
        };
        let file = kind.value(&self.snapshot.as_ref()?.saved_options);
        let folder = self.settings.folder(kind);
        let changed = !folder.draft.is_empty();
        let mut state = draft_state(changed, matches!(folder.result, FolderResult::Saved(..)));
        if !changed && file.problem().is_some() {
            state = state.check(design::save_row::Diagnosis::unreadable());
        } else if matches!(folder.result, FolderResult::Failed(_)) {
            state = state.not_saved();
        }
        if let Some(wait) = wait {
            state = state.waits(wait);
        } else if folder.draft.conflict(file) {
            state = state.waits(CHOOSE_CONFLICT);
        } else if matches!(left, Some(Err(_))) {
            state = state.waits("Check the run folder below.");
        } else if let Some(Ok(review)) = left
            && review.has_files()
        {
            state = state.commits_elsewhere(if review.duplicate || review.files == 0 {
                "Choose below to leave these files in place."
            } else {
                CHOOSE_MOVE
            });
        }
        Some(RunRow { state, changed })
    }

    pub fn discard_run_settings(&mut self) {
        self.discarded_rules = Some(std::mem::take(&mut self.settings.rules));
        self.settings.rules_error = None;
        Self::record_kept(
            &mut self.kept,
            self.active.as_ref(),
            KeptResult::RulesDiscarded,
        );
    }

    pub fn discard_folder(&mut self, kind: CombatFolder) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let folder = self.settings.folder_mut(kind);
        folder.result = FolderResult::Discarded(
            kind.value(&snapshot.saved_options).clone(),
            std::mem::take(&mut folder.draft),
        );
        Self::record_kept(
            &mut self.kept,
            self.active.as_ref(),
            KeptResult::FolderDiscarded(kind),
        );
    }

    pub fn save_run_settings(&mut self, active: &Campaign) {
        if !self.run_row(active).is_some_and(|row| row.state.can_save()) {
            return;
        }
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let mut written = snapshot.saved_options.clone();
        written.rules = self.settings.rules.over(&written.rules);
        match written.save(active, &snapshot.campaign_text) {
            Ok(()) => {
                self.rules_saved = Some((active.id, written.rules));
                self.settings.rules = Default::default();
                self.settings.rules_error = None;
                self.saved = true;
                self.reload(active.clone());
            }
            Err(error) => self.settings.rules_error = Some(error),
        }
    }

    pub fn save_folder(&mut self, kind: CombatFolder, active: &Campaign) {
        self.commit_folder(kind, active, Runs::Check);
    }

    fn commit_folder(&mut self, kind: CombatFolder, active: &Campaign, runs: Runs) {
        if settings_wait(self.run(), self.folder_locked(kind), SettingsChange::Save).is_some() {
            return;
        }
        let Some(snapshot) = &mut self.snapshot else {
            return;
        };
        let state = self.settings.folder_mut(kind);
        let file = kind.value(&snapshot.saved_options);
        if state.draft.is_empty() || state.draft.conflict(file) {
            return;
        }
        let words = state.draft.shown(file).as_str().trim().to_owned();
        let result = write_folder(
            kind,
            &words,
            active,
            snapshot,
            runs,
            self.runs_left.as_ref(),
        );
        match result {
            Ok(warning) => {
                state.result = FolderResult::Saved(words.as_str().into(), warning);
                state.draft = Default::default();
                self.saved = true;
                if kind == CombatFolder::Runs {
                    self.reload(active.clone());
                } else {
                    self.want_refresh();
                }
            }
            Err(error) => {
                state.result = FolderResult::Failed(error);
                if kind == CombatFolder::Runs {
                    self.read_runs_again(active);
                }
            }
        }
    }

    pub fn rule_warnings(&self, active: &Campaign) -> Vec<PlainLine<FooterPress>> {
        let snapshot = self.snapshot.as_ref();
        let mut messages = design::outcome::Messages::new();
        let rule_words: Vec<String> = snapshot
            .map(|snapshot| rule_choices(snapshot, active.id))
            .unwrap_or_default()
            .into_iter()
            .map(|(_, words)| words)
            .collect();
        if let Some((last, before)) = rule_words.split_last() {
            for words in before {
                messages.outcome(design::outcome::FaultMessage::new(
                    &super::EncounterFault::FileWarning(words.clone()),
                ));
            }
            messages.outcome(
                design::outcome::FaultMessage::new(&super::EncounterFault::FileWarning(
                    last.clone(),
                ))
                .file(
                    design::outcome::FileLine::new(&active.path, "Campaign.md")
                        .edit()
                        .show(),
                ),
            );
        }
        messages.into_plain()
    }

    pub fn made_rule_lines(&mut self, active: &Campaign) -> Vec<PlainLine<FooterPress>> {
        let frame = design::outcome::PaneFrame::new();
        let mut messages = design::outcome::Messages::new();
        self.made_rule_line(&frame, &mut messages, active);
        messages.into_plain()
    }

    pub fn has_made_rule(&self) -> bool {
        self.made_rule.is_some()
    }

    pub fn run_settings_lines(&mut self, active: &Campaign) -> Vec<PlainLine<FooterPress>> {
        let frame = design::outcome::PaneFrame::new();
        let mut messages = design::outcome::Messages::new();
        self.run_settings_footer(&frame, &mut messages, active);
        messages.into_plain()
    }

    pub fn folder_lines(
        &mut self,
        kind: CombatFolder,
        active: &Campaign,
    ) -> Vec<PlainLine<FooterPress>> {
        let open = (self.has_run(), self.draft_dirty());
        let frame = design::outcome::PaneFrame::new();
        let mut messages = design::outcome::Messages::new();
        self.folder_messages(kind, &frame, &mut messages, active, open);
        messages.into_plain()
    }

    pub fn run_settings_press(
        &mut self,
        ctx: &StateContext,
        active: &Campaign,
        campaigns: &Campaigns,
        press: design::outcome::Press<FooterPress>,
    ) -> Option<uuid::Uuid> {
        match press.id {
            FooterPress::EditHouseRule => {
                let shown = self.kept.get_by(press.ticket.as_ref()?)?;
                if shown.value().0
                    == (super::KeptOwner {
                        root: active.path.clone(),
                        kind: super::KeptResult::HouseRuleMade,
                    })
                {
                    return Some(self.made_rule.as_ref()?.entry.id);
                }
            }
            FooterPress::Undo => {
                if let Some(ticket) = press.ticket {
                    let made = self.made_rule.is_some();
                    self.undo_by_ticket(ticket, Some((active, campaigns.modules())));
                    if made && self.made_rule.is_none() {
                        super::note_identity_changed(ctx);
                    }
                }
            }
            FooterPress::KeepMine => {
                if let Some(snapshot) = &self.snapshot {
                    self.settings.rules.keep_mine(&snapshot.saved_options.rules);
                }
            }
            _ => {}
        }
        None
    }

    pub fn folder_press(
        &mut self,
        kind: CombatFolder,
        active: &Campaign,
        campaigns: &Campaigns,
        press: design::outcome::Press<FooterPress>,
    ) {
        match press.id {
            FooterPress::Undo => {
                if let Some(ticket) = press.ticket {
                    self.undo_by_ticket(ticket, Some((active, campaigns.modules())));
                }
            }
            FooterPress::MoveRuns(rev) => {
                self.commit_folder(CombatFolder::Runs, active, Runs::Move(rev))
            }
            FooterPress::SaveWithoutMoving(rev) => {
                self.commit_folder(CombatFolder::Runs, active, Runs::Leave(rev))
            }
            FooterPress::KeepMine => {
                if let Some(snapshot) = &self.snapshot {
                    self.settings
                        .folder_mut(kind)
                        .draft
                        .keep_mine(kind.value(&snapshot.saved_options));
                }
            }
            _ => {}
        }
    }
}

enum Runs {
    Check,
    Move(design::memo::Revision),
    Leave(design::memo::Revision),
}

fn write_folder(
    kind: CombatFolder,
    words: &str,
    active: &Campaign,
    snapshot: &mut Snapshot,
    runs: Runs,
    preview: Option<&super::Preview>,
) -> Result<Option<String>, String> {
    use crate::encounter_settings::{move_runs, run_directory, runs_left, save_folder};

    let baseline = &snapshot.campaign_text;
    let options = &mut snapshot.saved_options;
    if kind == CombatFolder::Runs {
        let old = options.folder.as_str();
        let target = run_directory(words, active)?;
        if target.is_file() {
            return Err("Choose a folder for saved runs, not a file.".into());
        }
        if let Ok(source) = run_directory(old, active) {
            match runs {
                Runs::Check => {
                    if !runs_left(&source, &target)?.is_empty() {
                        return Err(CHOOSE_MOVE.into());
                    }
                }
                Runs::Move(rev) | Runs::Leave(rev) => {
                    let Some(((shown, generation), shown_preview)) = preview else {
                        return Err(CHOOSE_MOVE.into());
                    };
                    let Ok(review) = &**shown_preview else {
                        return Err(CHOOSE_MOVE.into());
                    };
                    if rev != shown_preview.revision()
                        || *generation != snapshot.runs_read.revision()
                        || shown.trim() != words
                    {
                        return Err("The run folder changed. Review its files again.".into());
                    }
                    if matches!(runs, Runs::Move(_)) {
                        if review.duplicate || review.files == 0 {
                            return Err(CHOOSE_MOVE.into());
                        }
                        return move_runs(words, old, active, baseline, &review.reviewed);
                    }
                    review.reviewed.check(&source, &target)?;
                }
            }
        } else if !matches!(runs, Runs::Check) {
            return Err(CHOOSE_MOVE.into());
        }
    }
    let (text, _) = save_folder(kind, words, active, baseline)?;
    match kind {
        CombatFolder::Encounters => options.encounter_folder = words.into(),
        CombatFolder::Groups => options.group_folder = words.into(),
        CombatFolder::Runs => return Ok(None),
    }
    snapshot.campaign_text = text;
    Ok(None)
}

enum SettingsChange {
    Save,
    MakeNote,
}

fn settings_wait(
    run: Option<&crate::encounter_run::Run>,
    draft_open: bool,
    change: SettingsChange,
) -> Option<&'static str> {
    if draft_open {
        return Some("Save or discard the open encounter first.");
    }
    let playing = matches!(run?.state().phase, crate::encounter_run::Phase::Running);
    Some(match (playing, change) {
        (true, SettingsChange::Save) => "Pause the fight to save run settings.",
        (false, SettingsChange::Save) => "Close the fight to save run settings.",
        (true, SettingsChange::MakeNote) => {
            "Pause the fight first. Making a note also puts its rule in play."
        }
        (false, SettingsChange::MakeNote) => {
            "Close the fight first. Making a note also puts its rule in play."
        }
    })
}

pub(super) fn run_row_of<'a>(
    snapshot: &Snapshot,
    draft: &settings_drafts::RulesDraft,
    active: &Campaign,
    wait: Option<&'static str>,
    rules_saved: &mut Option<(Uuid, crate::encounter_settings::Rules)>,
    discarded_rules: &mut Option<settings_drafts::RulesDraft>,
) -> RunRow<'a> {
    let rule_lines: Vec<String> = rule_choices(snapshot, active.id)
        .into_iter()
        .map(|(line, _)| line)
        .collect();
    let file = &snapshot.saved_options.rules;
    let changed = !draft.is_empty();
    if changed
        || rules_saved
            .as_ref()
            .is_some_and(|(campaign, saved)| *campaign != active.id || saved != file)
    {
        *rules_saved = None;
    }
    let repair = (!rule_lines.is_empty()).then(|| {
        let lines = match rule_lines.split_last() {
            Some((last, [])) => format!("line {last}"),
            Some((last, before)) => format!("lines {} and {last}", before.join(", ")),
            None => String::new(),
        };
        format!("Save replaces the unread choice on {lines} with these settings")
    });
    let mut state = draft_state(changed, rules_saved.is_some());
    if let Some(write) = repair {
        state = state.repairs(write);
    }
    if let Some(wait) = wait {
        state = state.waits(wait);
    } else if draft.conflict(file) {
        state = state.waits(CHOOSE_CONFLICT);
    } else if draft.party_incomplete(file) {
        state = state.waits("Correct the fallback party numbers first.");
    }
    if changed {
        *discarded_rules = None;
    }
    RunRow { state, changed }
}

fn draft_state<'a>(changed: bool, just_saved: bool) -> design::DraftState<'a> {
    let state = design::DraftState::new(
        design::save_row::DraftOrigin::Saved,
        if changed {
            design::save_row::Changed::Yes
        } else {
            design::save_row::Changed::No
        },
        design::save_row::Primary::Draft,
    )
    .locks_campaign();
    if just_saved {
        state.just_saved()
    } else {
        state
    }
}
