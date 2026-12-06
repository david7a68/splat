//! Campaign → Rules and runs, and the run folder's block on Campaign → Link and folder, free of
//! any toolkit, for the GPUI tabs (`src/gui/pages/campaigns/run_settings.rs`, `link.rs`). Each
//! is a draft of its own (issue #1130): the rules' footer is `run_settings_footer` and their save
//! row's rule `run_row_of`; the folder's messages are `run_folder_messages` and its save row's
//! rule `folder_row_of`.
#![warn(deprecated)]
use super::{
    CHOOSE_CONFLICT, CHOOSE_MOVE, Encounters, FooterPress, KeptResult, OptionsCommit, Snapshot,
    commit_options, rule_choices, settings_drafts,
};
use crate::campaigns::Campaigns;
use crate::design;
use crate::design::outcome::plain::PlainLine;
use crate::encounter_settings::{Grouping, GroupingWords as _};
use crate::persistence::Campaign;
use crate::state_context::StateContext;
use uuid::Uuid;

/// The rules form's values as the tab shows them.
pub struct RunForm {
    /// `Roll NPC initiative`'s choices, and the chosen one.
    pub groupings: Vec<&'static str>,
    pub grouping: usize,
    pub roster_ties: bool,
    /// Each inspiration rule's line, and the chosen one (only with more than one rule).
    pub inspiration: Option<(Vec<String>, Option<usize>)>,
    /// No rule chosen yet among several.
    pub inspiration_unset: bool,
    /// The house rule notes, each with whether it is in play.
    pub house_rules: Vec<(Uuid, String, bool)>,
    /// The party fights are weighed for while the campaign has none: how many, at which level.
    pub weigh_for: Option<(u64, u64)>,
    /// The campaign has a party, so a stated one is not used.
    pub has_party: bool,
    /// The most characters and the highest level a stated party can have.
    pub weigh_most: (u64, u64),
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
        let inspiration = (rules.len() > 1).then(|| {
            let lines = rules
                .iter()
                .map(|rule| format!("{}: {}", rule.name, rule.effect.effect()))
                .collect();
            let chosen = options
                .inspiration_choice
                .and_then(|id| rules.iter().position(|rule| rule.id == id));
            (lines, chosen)
        });
        Some(RunForm {
            groupings: Grouping::ALL.iter().map(|mode| mode.label()).collect(),
            grouping: Grouping::ALL
                .iter()
                .position(|mode| *mode == options.initiative.grouping)
                .unwrap_or(0),
            roster_ties: options.initiative.roster_ties,
            inspiration_unset: rules.len() > 1 && options.inspiration().is_none(),
            inspiration,
            house_rules: options
                .house_rules
                .iter()
                .map(|(id, name)| (*id, name.clone(), options.in_play.contains(id)))
                .collect(),
            weigh_for: options.weigh_for.map(|stated| (stated.count, stated.level)),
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

    /// The run folder draft, once the settings are read: the DM's words, else the file's.
    pub fn run_folder(&self) -> Option<&str> {
        let snapshot = self.snapshot.as_ref()?;
        Some(self.settings.folder.shown(&snapshot.saved_options.folder))
    }

    /// Choose folder: the run folder field takes the keyboard when it next draws.
    pub fn want_run_folder_focus(&mut self) {
        self.run_folder_focus = true;
    }

    /// Whether the run folder field takes the keyboard in this frame. A request lasts until the
    /// field draws once.
    pub fn take_run_folder_focus(&mut self) -> bool {
        std::mem::take(&mut self.run_folder_focus)
    }

    /// An edit of the run folder draft. It ends the last folder commit's answer.
    pub fn set_run_folder(&mut self, words: &str) {
        if let Some(snapshot) = &self.snapshot {
            self.settings
                .folder
                .set(&snapshot.saved_options.folder, words);
            self.settings.folder_error = None;
        }
    }

    pub fn set_grouping(&mut self, at: usize) {
        if let Some(mode) = Grouping::ALL.get(at) {
            self.edit_rules(|draft, file| draft.set_grouping(file, *mode));
        }
    }

    pub fn set_roster_ties(&mut self, on: bool) {
        self.edit_rules(|draft, file| draft.set_roster_ties(file, on));
    }

    pub fn set_inspiration(&mut self, at: usize) {
        self.edit_rules(|draft, file| {
            if let Some(rule) = file.inspiration_rules.get(at) {
                draft.set_inspiration(file, Some(rule.id));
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

    /// Why the run settings cannot change now: the one answer for both Saves, the folder
    /// warning's choices and `Make a house rule note` (`settings_wait`).
    fn change_waits(&self) -> Option<&'static str> {
        settings_wait(self.has_run(), self.draft_dirty())
    }

    /// Why `Make a house rule note` waits: the run settings cannot change now, or the form has
    /// changes of its own, which a later Save would write over the note's switch.
    pub fn make_house_rule_blocked(&self) -> Option<&'static str> {
        match &self.snapshot {
            None => Some("Wait for the campaign’s settings to be read."),
            Some(_) if self.change_waits().is_some() => self.change_waits(),
            Some(_) if !self.settings.rules.is_empty() => {
                Some("Save or discard the changes in Rules and runs first.")
            }
            Some(_) => None,
        }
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
        let open = (self.has_run(), self.draft_dirty());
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

    /// The run folder's save row, by the same rule, with the commit rule of ruling M4.
    pub fn folder_row<'a>(&mut self, active: &Campaign) -> Option<RunRow<'a>> {
        let open = (self.has_run(), self.draft_dirty());
        let left = self.runs_left_now(active)?.as_ref().map(|left| left.files);
        let left = left.map_err(drop);
        let snapshot = self.snapshot.as_ref()?;
        Some(folder_row_of(
            snapshot,
            &self.settings.folder,
            active,
            open,
            left,
            &mut self.folder_saved,
            &mut self.discarded_folder,
        ))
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

    /// The run folder's `Discard`: the file's folder comes back, with an Undo under it.
    pub fn discard_run_folder(&mut self) {
        self.discarded_folder = Some(std::mem::take(&mut self.settings.folder));
        self.settings.folder_error = None;
        Self::record_kept(
            &mut self.kept,
            self.active.as_ref(),
            KeptResult::FolderDiscarded,
        );
    }

    /// One commit of a run settings draft, while the run settings can change.
    fn commit(&mut self, active: &Campaign, commit: OptionsCommit) {
        let Some(snapshot) = self
            .snapshot
            .as_ref()
            .filter(|_| self.change_waits().is_none())
        else {
            return;
        };
        let (written, result) = commit_options(snapshot, &self.settings, active, commit);
        self.options_committed(active, commit.draft(), written, result);
    }

    /// `Save run settings` (or Ctrl+S on Rules and runs).
    pub fn save_run_settings(&mut self, active: &Campaign) {
        self.commit(active, OptionsCommit::Rules);
    }

    /// `Save run folder` (or Ctrl+S on Link and folder while it owns the key).
    pub fn save_run_folder(&mut self, active: &Campaign) {
        self.commit(active, OptionsCommit::Folder);
    }

    /// Rules and runs' footer lines (`run_settings_footer`).
    pub fn run_settings_lines(&mut self, active: &Campaign) -> Vec<PlainLine<FooterPress>> {
        let frame = design::outcome::PaneFrame::new();
        let mut messages = design::outcome::Messages::new();
        self.run_settings_footer(&frame, &mut messages, active);
        messages.into_plain()
    }

    /// The run folder's message lines (`run_folder_messages`).
    pub fn run_folder_lines(&mut self, active: &Campaign) -> Vec<PlainLine<FooterPress>> {
        let open = (self.has_run(), self.draft_dirty());
        let frame = design::outcome::PaneFrame::new();
        let mut messages = design::outcome::Messages::new();
        self.run_folder_messages(&frame, &mut messages, active, open);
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
    ) {
        match press.id {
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
    }

    /// A press in the run folder's messages: the discard's Undo, the folder warning's choices,
    /// or Keep my changes over the file's.
    pub fn run_folder_press(
        &mut self,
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
            FooterPress::MoveRuns => self.commit(active, OptionsCommit::MoveRuns),
            FooterPress::SaveWithoutMoving => self.commit(active, OptionsCommit::WithoutMoving),
            FooterPress::KeepMine => {
                if let Some(snapshot) = &self.snapshot {
                    self.settings
                        .folder
                        .keep_mine(&snapshot.saved_options.folder);
                }
            }
            _ => {}
        }
    }
}

/// Why the run settings cannot change now: an open encounter draft (its Save writes the same
/// settings), or an open run (it reads them). The one answer every change of them asks.
pub(super) fn settings_wait(run_open: bool, draft_open: bool) -> Option<&'static str> {
    if draft_open {
        Some("Save or discard the open encounter first.")
    } else if run_open {
        Some("Close the open run to save run settings.")
    } else {
        None
    }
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
    (run_open, draft_open): (bool, bool),
    rules_saved: &mut Option<(Uuid, crate::encounter_settings::Rules)>,
    discarded_rules: &mut Option<settings_drafts::RulesDraft>,
) -> RunRow<'a> {
    // The unread rule choices' lines, for the save row's state. Their warnings are the
    // footer's.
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
    if let Some(wait) = settings_wait(run_open, draft_open) {
        state = state.waits(wait);
    } else if draft.conflict(file) {
        state = state.waits(CHOOSE_CONFLICT);
    }
    if changed {
        *discarded_rules = None;
    }
    RunRow { state, changed }
}

/// The save row's rule of the run folder (`folder_row`), as `run_row_of`'s, and the commit rule
/// of ruling M4: `Save run folder` holds its place in every state; while the folder change
/// leaves saved runs it waits there, and the folder warning's two choices commit. `left`: how
/// many run files the change leaves (`runs_left_now`), or that they could not be read.
pub(super) fn folder_row_of<'a>(
    snapshot: &Snapshot,
    draft: &settings_drafts::FolderDraft,
    active: &Campaign,
    (run_open, draft_open): (bool, bool),
    left: Result<usize, ()>,
    folder_saved: &mut Option<(Uuid, String)>,
    discarded_folder: &mut Option<settings_drafts::FolderDraft>,
) -> RunRow<'a> {
    let file = &snapshot.saved_options.folder;
    let changed = !draft.is_empty();
    if changed
        || folder_saved
            .as_ref()
            .is_some_and(|(campaign, saved)| *campaign != active.id || saved != file)
    {
        *folder_saved = None;
    }
    let folder_changed = crate::encounter_settings::run_directory(draft.shown(file), active).ok()
        != crate::encounter_settings::run_directory(file, active).ok();
    // M4: while the folder change leaves saved runs, Save waits in its place, and the folder
    // warning's two choices commit, so a second press where Save was never moves runs.
    let choose_move = left.is_ok_and(|files| files > 0) && !run_open;
    let mut state = draft_state(changed, folder_saved.is_some());
    if let Some(wait) = settings_wait(run_open, draft_open) {
        state = state.waits(wait);
    } else if draft.conflict(file) {
        state = state.waits(CHOOSE_CONFLICT);
    } else if folder_changed && left.is_err() {
        state = state.waits("Could not read saved runs. Check the old run folder before saving.");
    } else if choose_move {
        state = state.commits_elsewhere(CHOOSE_MOVE);
    }
    if changed {
        *discarded_folder = None;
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
