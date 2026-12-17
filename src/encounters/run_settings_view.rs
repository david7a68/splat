//! Campaign → Rules and runs, and the folder blocks on Campaign → Link and folder, free of
//! any toolkit, for the GPUI tabs (`src/gui/pages/campaigns/run_settings.rs`, `link.rs`). Each
//! is a draft of its own (issue #1130): the rules' footer is `run_settings_footer` and their save
//! row's rule `run_row_of`; the folder's messages are `folder_messages` and its save row's
//! rule `folder_row`.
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

/// The rules form's values as the tab shows them.
pub struct RunForm {
    /// `Roll NPC initiative`'s choices, and the chosen one.
    pub grouping: Grouping,
    pub roster_ties: bool,
    /// Each inspiration rule's line, and the chosen one (only with more than one rule).
    pub inspiration: Option<InspirationChoices>,
    /// No rule chosen yet among several.
    pub inspiration_unset: bool,
    /// The house rule notes, each with whether it is in play.
    pub house_rules: Vec<(Uuid, String, bool)>,
    /// The party fights are weighed for while the campaign has none: how many, at which level.
    pub weigh_for: Option<(u64, u64)>,
    pub previous_party: Option<(u64, u64)>,
    rejected: super::RejectedNumbers,
    /// The campaign has a party, so a stated one is not used.
    pub has_party: bool,
    /// The most characters and the highest level a stated party can have.
    pub weigh_most: (u64, u64),
}

impl RunForm {
    pub fn rejected(&self, field: PartyNumber) -> Option<&str> {
        self.rejected.get(field.label())
    }
}

/// A save row's state, and whether its form changed.
pub struct RunRow<'a> {
    pub state: design::DraftState<'a>,
    pub changed: bool,
}

impl Encounters {
    /// The tab's work before it draws: the campaign's encounters and settings are read.
    pub fn run_settings_prepare(&mut self, ctx: &StateContext, campaigns: &Campaigns) {
        self.poll(ctx, campaigns);
    }

    /// The rules form, once the settings are read: the file's rules with the draft's edits.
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

    /// An edit of the rules draft, over the file's rules. It ends the rules commit's answer.
    fn edit_rules(
        &mut self,
        edit: impl FnOnce(&mut settings_drafts::RulesDraft, &crate::encounter_settings::Rules),
    ) {
        if let Some(snapshot) = &self.snapshot {
            edit(&mut self.settings.rules, &snapshot.saved_options.rules);
            self.settings.rules_error = None;
        }
    }

    /// The folder draft, once the settings are read: the DM's words, else the file's.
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

    /// Edit run folder: the run folder field takes the keyboard when it next draws.
    pub fn want_run_folder_focus(&mut self) {
        self.run_folder_focus = true;
    }

    /// Whether the run folder field takes the keyboard in this frame. A request lasts until the
    /// field draws once.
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

    /// The party fights are weighed for while the campaign has none: on with how many at
    /// which level, or off.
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

    /// How many house rule notes the campaign can put in play, once its settings are read: the
    /// input of the one next step toward a tracker (`trackers::view::house_rule_step`).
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

    /// Why `Make a house rule note` waits: the run settings cannot change now, or the form has
    /// changes of its own, which a later Save would write over the note's switch.
    pub fn make_house_rule_blocked(&self) -> Option<&'static str> {
        if self.snapshot.is_none() {
            return Some("Wait for the campaign’s settings to be read.");
        }
        settings_wait(self.run(), self.draft_dirty(), SettingsChange::MakeNote).or_else(|| {
            (!self.settings.rules.is_empty())
                .then_some("Save or discard the changes in Rules and runs first.")
        })
    }

    /// `Make a house rule note`: a new note with an example tracker, put in play
    /// (`encounter_settings::make_house_rule_note`, which writes nothing else). The settings
    /// are read again. What it made, for its Undo; else why not.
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

    /// Why an act of Rules and runs that the shell made failed: its footer says it.
    pub fn say_settings_error(&mut self, error: String) {
        self.settings.rules_error = Some(error);
    }

    /// A house rule note's switch.
    pub fn set_in_play(&mut self, id: Uuid, on: bool) {
        self.edit_rules(|draft, file| draft.set_in_play(file, id, on));
    }

    /// The rules' save row: the word, the repair of an unread choice, Save's weight and why it
    /// waits. It ends the last Save's `Saved` and the discard's draft at the form's first edit.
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

    /// An unsaved encounter can need a folder repair before its first Save.
    /// Only changing the run folder requires closing that editor.
    pub fn folder_locked(&self, kind: CombatFolder) -> bool {
        kind == CombatFolder::Runs && self.draft_dirty()
    }

    /// Only changing the run folder can leave saved runs behind.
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

    /// The rules' `Discard`: the file's rules come back, with an Undo in the footer.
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

    /// Save only the rules draft, keeping the folders the file names.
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
            Ok(warning) => {
                self.rules_saved = Some((active.id, written.rules));
                self.settings.rules = Default::default();
                self.settings.rules_error = warning;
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

    /// Show the warnings with the rule controls that replace the unread choices.
    pub fn rule_warnings(&self, active: &Campaign) -> Vec<PlainLine<FooterPress>> {
        let snapshot = self.snapshot.as_ref();
        let mut messages = design::outcome::Messages::new();
        // Each unread choice's warning names its line; the file's path and links follow
        // the last one.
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

    /// The house rule note made from Trackers uses the same result as Rules and runs.
    pub fn made_rule_lines(&mut self, active: &Campaign) -> Vec<PlainLine<FooterPress>> {
        let frame = design::outcome::PaneFrame::new();
        let mut messages = design::outcome::Messages::new();
        self.made_rule_line(&frame, &mut messages, active);
        messages.into_plain()
    }

    pub fn has_made_rule(&self) -> bool {
        self.made_rule.is_some()
    }

    /// Rules and runs' footer lines (`run_settings_footer`).
    pub fn run_settings_lines(&mut self, active: &Campaign) -> Vec<PlainLine<FooterPress>> {
        let frame = design::outcome::PaneFrame::new();
        let mut messages = design::outcome::Messages::new();
        self.run_settings_footer(&frame, &mut messages, active);
        messages.into_plain()
    }

    /// The folder's message lines (`folder_messages`).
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

    /// A press in Rules and runs' footer: an Undo (the discard's, or the made note's), or Keep
    /// my changes over the file's.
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
                        // The note left the campaign: the other pages read it again.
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

    /// A press in a folder's messages: the discard's Undo, the folder warning's choices,
    /// or Keep my changes over the file's.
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

/// The run warning replaces Save when the old folder has files.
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
    let (text, warning) = save_folder(kind, words, active, baseline)?;
    // A note destination changes no existing note. Update the baseline for the next
    // Save without closing editors or clearing unrelated Undo results.
    match kind {
        CombatFolder::Encounters => options.encounter_folder = words.into(),
        CombatFolder::Groups => options.group_folder = words.into(),
        CombatFolder::Runs => return Ok(warning),
    }
    snapshot.campaign_text = text;
    Ok(warning)
}

enum SettingsChange {
    Save,
    MakeNote,
}

/// Why the run settings cannot change now: an open encounter draft (its Save writes the same
/// settings), or an open run (it reads them). The one answer every change of them asks.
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

/// The save row's rule of Rules and runs (`run_row`): the word (`Unsaved`, `Saved` while the
/// last Save's rules hold, `No changes`), the repair of an unread choice, Save's weight and why
/// it waits (a conflict with the file among them), Discard and the campaign lock. It ends the
/// last Save's `Saved` at the form's first edit, at another campaign and when the file's rules
/// changed outside Splat, and the discard's result at the next edit. `open`: a run is open, and
/// an encounter draft is open.
pub(super) fn run_row_of<'a>(
    snapshot: &Snapshot,
    draft: &settings_drafts::RulesDraft,
    active: &Campaign,
    wait: Option<&'static str>,
    rules_saved: &mut Option<(Uuid, crate::encounter_settings::Rules)>,
    discarded_rules: &mut Option<settings_drafts::RulesDraft>,
) -> RunRow<'a> {
    // The unread rule choices' lines, for the save row's state. The controls carry the warnings.
    let rule_lines: Vec<String> = rule_choices(snapshot, active.id)
        .into_iter()
        .map(|(line, _)| line)
        .collect();
    let file = &snapshot.saved_options.rules;
    let changed = !draft.is_empty();
    // SD7: the last Save's `Saved` ends at the form's first edit (as the discard's result
    // does), at another campaign, and when the file's rules changed outside Splat.
    if changed
        || rules_saved
            .as_ref()
            .is_some_and(|(campaign, saved)| *campaign != active.id || saved != file)
    {
        *rules_saved = None;
    }
    let repair = (!rule_lines.is_empty()).then(|| {
        // Save is the repair here: it writes the shown settings over the unread choice.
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

/// A run settings draft's state: saved in the file, changed or not, `Saved` after its last
/// Save, and the campaign lock.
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
