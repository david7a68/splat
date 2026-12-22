//! What the run says to the DM below its lists, with what the DM can do about it.
use super::{
    Arrival, Command, FaultKind, Fight, MemberFault, Phase, Run, RunGroup, SavedHp,
    view::STAT_BLOCK_UNREAD,
};
use crate::content::{Entry, Reference};
use crate::design::Tone;

pub struct Note {
    pub tone: Tone,
    pub words: String,
    pub choices: Vec<(String, Fix)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fix {
    SaveAsNew,
    Replace,
    /// End every message that is not about the file on disk.
    Dismiss,
    Packages,
    EditGroup(uuid::Uuid),
    UseSavedHp,
    UseSheets,
    /// Settle a tie: the arrival's first row, and the row it moves before.
    Move(usize, usize),
    Read(crate::lookup::EntryFile),
}

impl Note {
    fn new(tone: Tone, words: impl Into<String>) -> Self {
        Self {
            tone,
            words: words.into(),
            choices: Vec::new(),
        }
    }

    fn choice(mut self, words: impl Into<String>, fix: Fix) -> Self {
        self.choices.push((words.into(), fix));
        self
    }

    fn dismiss(self) -> Self {
        self.choice("Dismiss", Fix::Dismiss)
    }
}

impl Run {
    /// The messages under the roster, Setup's rows or the results.
    pub fn notes(&self) -> Vec<Note> {
        let mut notes = Vec::new();
        let disk = self.has_disk_conflict();
        if let Some(words) = &self.copy_failure {
            notes.push(Note::new(Tone::Error, words));
        }
        let problem = self.save_problem();
        if let Some(words) = &problem {
            let note = Note::new(Tone::Error, words);
            notes.push(if disk {
                note.choice("Save as a new file", Fix::SaveAsNew)
                    .choice("Replace the file with this fight", Fix::Replace)
            } else {
                note.dismiss()
            });
        }
        if let Some(error) = self.error.as_ref().filter(|_| !disk) {
            let mut note = Note::new(Tone::Error, error);
            if error.contains(STAT_BLOCK_UNREAD) {
                note = note.choice("Open Campaign packages", Fix::Packages);
            }
            notes.push(note.dismiss());
        }
        let refused = [
            self.unend_refused.as_ref().map(|(_, _, refusal)| refusal),
            self.undo_refused(),
        ];
        for refusal in refused.into_iter().flatten() {
            if problem.as_ref() != Some(&refusal.reason().to_string()) {
                notes.push(Note::new(Tone::Warning, refusal.words().to_string()).dismiss());
            }
        }
        if let Some(rolled) = self.recharge_result() {
            notes.push(Note::new(Tone::Success, &rolled.words));
        }
        if self.fight.state().phase != Phase::Setup {
            return notes;
        }
        if let Some(words) = self.carry_missing() {
            notes.push(Note::new(Tone::Warning, words));
        }
        match self.saved_hp() {
            SavedHp::Offered => notes.push(
                Note::new(Tone::Info, "Party HP is full after the long rest.")
                    .choice("Use the saved HP", Fix::UseSavedHp),
            ),
            SavedHp::Used => notes.push(Note::new(
                Tone::Success,
                "Party HP set to the saved values.",
            )),
            SavedHp::None => {
                if let Some((from, _)) = self.back_to_sheets() {
                    notes.push(
                        Note::new(Tone::Info, format!("Party HP carries over from {from}."))
                            .choice("Use the sheets’ HP", Fix::UseSheets),
                    );
                }
            }
        }
        notes
    }

    /// Who the newest arrival brought and its total, with the move that settles a tie.
    pub fn arrival_note(&self) -> Option<Note> {
        let arrival = self.arrival_now()?;
        let state = self.fight.state();
        let said = |words: &str| Note::new(Tone::Success, words);
        let line = state.log.last()?;
        if arrival == Arrival::Moved {
            return Some(said(line));
        }
        let start = self.fight.history().last()?.before.participants.len();
        let group = self.group_arrival_notice(start);
        let line = group.as_ref().unwrap_or(line);
        let Some((first, before)) = self.fight.arrival_tie(start) else {
            return Some(said(line));
        };
        let name = Fight::roll_block_name(state, &self.fight.rows()[before]);
        let arrived = Fight::arrival_parts(state, first, &name).whole();
        let mut words = line.clone();
        if group.is_some()
            && let Some(total) = self.fight.rows()[first].initiative
        {
            words.push_str(&format!(" Tied with {name} at {total}, placed after."));
        }
        let place = state.order.iter().position(|i| *i == before);
        if state.phase == Phase::Running && place.is_some_and(|at| at <= state.cursor) {
            words.push_str(&format!(
                " If you move {arrived} ahead of {name}, it acts next round."
            ));
        }
        Some(said(&words).choice(
            format!("Move {arrived} before {name}"),
            Fix::Move(first, before),
        ))
    }

    fn group_arrival_notice(&self, start: usize) -> Option<String> {
        let added = self.fight.rows().get(start..)?;
        let origin = added.first()?.added_from.as_ref()?;
        let who = if origin.group.is_empty() {
            let names: Vec<_> = added.iter().map(|p| p.name.as_str()).collect();
            splat_campaign::and_list(&names)
        } else {
            origin.group.clone()
        };
        let totals: std::collections::BTreeSet<_> =
            added.iter().filter_map(|p| p.initiative).collect();
        let totals: Vec<_> = totals.iter().map(i64::to_string).collect();
        Some(format!("{who} joined at\u{a0}{}.", totals.join(", ")))
    }

    /// Why a group cannot join, each reason with its repair.
    pub fn group_faults(&self, group: &RunGroup) -> Vec<Note> {
        let own = group
            .own_problems()
            .into_iter()
            .map(|line| MemberFault::new(FaultKind::CannotJoin, line.into()));
        let edit =
            |note: Note| note.choice(crate::encounters::EDIT_GROUP, Fix::EditGroup(group.id));
        group
            .warnings
            .iter()
            .cloned()
            .chain(own)
            .map(|fault| {
                let note = Note::new(Tone::Warning, &fault.text);
                if fault.kind == FaultKind::NotInPackages {
                    edit(note.choice(crate::encounters::PACKAGES_LINK, Fix::Packages))
                } else {
                    edit(note)
                }
            })
            .collect()
    }

    /// The stat block's file is no longer the copy that this fight took.
    pub fn snapshot_note(&self, index: usize) -> Option<Note> {
        let copy = &self.fight.rows()[index].definition;
        let content = self.content.as_ref()?;
        let at = content.position_of(&Reference::Id(copy.id));
        let current = at.map(|at| &content.items[at].entry);
        let unreadable = content
            .errors
            .iter()
            .any(|error| error.contains(&copy.path));
        let words = snapshot_words(copy, current, unreadable)?;
        let tone = if unreadable {
            Tone::Error
        } else {
            Tone::Warning
        };
        let note = Note::new(tone, words);
        Some(match at.and_then(|at| content.entry_file(at)) {
            Some(file) => note.choice("Read the new version", Fix::Read(file)),
            None => note,
        })
    }

    pub fn fix(&mut self, fix: Fix) {
        match fix {
            Fix::SaveAsNew => drop(self.save_as_new_run()),
            Fix::Replace => drop(self.keep_this_run()),
            Fix::Dismiss => {
                self.fight.save_step(super::SaveMove::Dismiss);
                self.error = None;
                self.unend_refused = None;
                self.fight.set_undo_refusal(None);
            }
            Fix::Packages => self.page.wants_packages = true,
            Fix::EditGroup(id) => {
                let mut groups = self.groups.iter().flat_map(|groups| groups.iter());
                self.page.wants_group_editor = groups
                    .find(|group| group.id == id)
                    .map(|group| group.path.clone());
            }
            Fix::UseSavedHp => {
                if let Err(error) = self.use_saved_hp() {
                    self.error = Some(error);
                }
            }
            Fix::UseSheets => {
                if let Some((_, back)) = self.back_to_sheets() {
                    self.run_command(back);
                }
            }
            // The message can be older than the newest step by one press.
            Fix::Move(..)
                if self
                    .arrival_note()
                    .is_none_or(|note| !note.choices.iter().any(|(_, now)| *now == fix)) => {}
            Fix::Move(first, before) => {
                self.run_command(Command::MoveArrivalBefore(first, before));
            }
            Fix::Read(file) => self.page.wants_lookup = Some(file),
        }
    }

    /// What Start round 1 waits for.
    pub fn setup_blocked(&self) -> Option<String> {
        let typed = || {
            self.setup_inputs.iter().find_map(|(&index, value)| {
                let row = self.fight.rows().get(index)?;
                (row.present && Self::invalid_total(value))
                    .then(|| format!("Enter a whole initiative total for {}.", row.shown_name()))
            })
        };
        self.roster_blocked()
            .map(str::to_owned)
            .or_else(typed)
            .or_else(|| self.fight.state().not_ready())
    }

    /// What stays saved after a close.
    pub fn close_note(&self, pending_forms: bool) -> &'static str {
        match self.fight.state().phase {
            Phase::Setup if self.untouched_setup(pending_forms) => {
                "Nothing was done, so no run is kept."
            }
            Phase::Setup => "The fight stays saved, in setup.",
            Phase::Running if self.fight.syncs().values().any(|sync| sync.enabled) => {
                "The fight stays saved. Sync stops."
            }
            Phase::Running => "The fight stays saved. Resume it from Encounters.",
            Phase::Ended { .. } => "The fight stays saved.",
        }
    }
}

fn snapshot_words(copy: &Entry, current: Option<&Entry>, unreadable: bool) -> Option<String> {
    let kind = if super::party_member(copy) {
        "sheet"
    } else {
        "stat block"
    };
    let file = std::path::Path::new(&copy.path)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let source = |key: &str| copy.fields.get(key).and_then(|value| value.as_str());
    let source_path = source("splat_run_source_path");
    let change = match current {
        Some(now) => {
            let fields = |entry: &Entry| {
                let own = |key: &serde_yaml_ng::Value| {
                    key.as_str()
                        .is_none_or(|key| key != "splat_schema" && !key.starts_with("splat_run_"))
                };
                let kept = entry.fields.iter().filter(|(key, _)| own(key));
                kept.map(|(key, value)| (key.clone(), value.clone()))
                    .collect::<serde_yaml_ng::Mapping>()
            };
            let body = splat::content::stat_blocks::comparison_body;
            let other_body =
                (copy.body != now.body || copy.kind != now.kind) && body(copy) != body(now);
            if fields(copy) == fields(now) && !other_body {
                return None;
            }
            format!("{file} has changed.")
        }
        None if unreadable => format!("{file} cannot be read now."),
        None if source_path.is_some_and(|path| std::path::Path::new(path).is_file()) => {
            let owner = source("splat_run_source_owner").unwrap_or("This package");
            format!("{owner} is not used in this campaign now.")
        }
        None if source_path.is_some() => format!("{file} was deleted."),
        None => format!("{file} is not available in this campaign now."),
    };
    Some(format!(
        "This {kind} uses the copy from the start of the fight. {change}"
    ))
}
