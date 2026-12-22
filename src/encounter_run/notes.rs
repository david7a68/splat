//! The run page's messages, each with what the DM can do about it.
use super::{
    Arrival, Command, Fault, FaultKind, MemberFault, Phase, Run, RunGroup, arrival_name,
    roll_block_first, view::STAT_BLOCK_UNREAD,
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
    Dismiss,
    Log,
    Packages,
    EditGroup(uuid::Uuid),
    UseSheets,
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
    pub fn notes(&self) -> Vec<Note> {
        let mut notes = Vec::new();
        let disk = self.has_disk_conflict();
        if let Some(words) = &self.copy_failure {
            notes.push(Note::new(Tone::Error, words));
        }
        let problem = self.save_problem();
        let refused = [self.unend_refused(), self.undo_refused()];
        let mut refused: Vec<&str> = refused.into_iter().flatten().collect();
        if let Some(problem) = &problem {
            let act = refused.iter().position(|words| words.ends_with(problem));
            let words = act.map_or(problem.as_str(), |at| refused.remove(at));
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
        for words in refused {
            notes.push(Note::new(Tone::Warning, words).dismiss());
        }
        if let Some(rolled) = self.recharge_result() {
            notes.push(Note::new(Tone::Success, &rolled.words));
        }
        if let Some(words) = self
            .notice
            .as_ref()
            .filter(|_| self.state.phase == Phase::Running)
        {
            notes.push(
                Note::new(Tone::Info, words)
                    .choice("Log", Fix::Log)
                    .dismiss(),
            );
        }
        if self.state.phase != Phase::Setup {
            return notes;
        }
        let Some(carried) = &self.carried else {
            return notes;
        };
        if !carried.missing.is_empty() {
            let words = format!(
                "Could not read the run of {}, so that fight’s HP did not carry over.",
                carried.missing.join(", ")
            );
            notes.push(Note::new(Tone::Warning, words));
        }
        if !self.back_to_sheets().is_empty() {
            let (words, choice) = if carried.saved {
                (
                    "Party HP is full after the long rest.".into(),
                    "Use the saved HP",
                )
            } else {
                let from = &carried.from;
                (
                    format!("Party HP carries over from {from}."),
                    "Use the sheets’ HP",
                )
            };
            notes.push(Note::new(Tone::Info, words).choice(choice, Fix::UseSheets));
        }
        notes
    }

    pub fn arrival_note(&self) -> Option<Note> {
        let step = self.steps.last()?;
        let moved = step.arrival? == Arrival::Moved;
        let note = Note::new(Tone::Success, self.state.log.last()?);
        let tie = self.arrival_tie(step.state.participants.len());
        let Some((first, before)) = tie.filter(|_| !moved) else {
            return Some(note);
        };
        let rows = self.rows();
        let (arrived, name) = (arrival_name(&rows[first]), rows[before].shown_name());
        let words = format!("Move {arrived} before {name}");
        Some(note.choice(words, Fix::Move(first, before)))
    }

    fn arrival_tie(&self, start: usize) -> Option<(usize, usize)> {
        let rows = self.rows();
        rows.iter()
            .enumerate()
            .skip(start)
            .find_map(|(first, arrival)| {
                let total = Some(arrival.initiative?);
                let mut order = self.state.order.iter().copied().rev();
                let tied =
                    |i: &usize| *i < start && rows[*i].present && rows[*i].initiative == total;
                Some((first, roll_block_first(&self.state, order.find(tied)?)))
            })
    }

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

    pub fn snapshot_note(&self, index: usize) -> Option<Note> {
        let copy = &self.rows()[index].definition;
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
            Fix::SaveAsNew => {
                let _ = self.save_as_new_run();
            }
            Fix::Replace => {
                let _ = self.keep_this_run();
            }
            Fix::Dismiss => {
                self.fault
                    .take_if(|fault| matches!(fault, Fault::Failed(_)));
                (self.error, self.unend_asked, self.undo_refused) = (None, false, None);
                self.notice = None;
                self.page.return_to_side();
            }
            Fix::Log => {
                self.page.show(super::Panel::Log);
                self.page.wants_side_closed = true;
            }
            Fix::Packages => self.page.wants_packages = true,
            Fix::EditGroup(id) => {
                let mut groups = self.groups.iter().flat_map(|groups| groups.iter());
                self.page.wants_group_editor = groups
                    .find(|group| group.id == id)
                    .map(|group| group.path.clone());
            }
            Fix::UseSheets => {
                let saved = self.carried.as_ref().is_some_and(|carried| carried.saved);
                let (label, line) = if saved {
                    ("use saved HP", "Party HP set to the saved values.")
                } else {
                    ("HP from the sheets", "Party HP set from the sheets.")
                };
                self.party_hp(label, line, self.back_to_sheets());
            }
            Fix::Move(first, before) => {
                let note = self.arrival_note();
                if note.is_some_and(|note| note.choices.iter().any(|(_, now)| *now == fix)) {
                    self.run_command(Command::MoveArrivalBefore(first, before));
                }
            }
            Fix::Read(file) => self.page.wants_lookup = Some(file),
        }
    }

    pub fn setup_blocked(&self) -> Option<String> {
        let typed = || {
            self.setup_inputs.iter().find_map(|(&index, value)| {
                let row = self.rows().get(index).filter(|row| row.present)?;
                let words = format!("Enter a whole initiative total for {}.", row.shown_name());
                Self::invalid_total(value).then_some(words)
            })
        };
        let faults = !self.roster_faults.is_empty();
        faults
            .then(|| "Fix the unread row first.".to_owned())
            .or_else(typed)
            .or_else(|| self.state.not_ready())
    }

    pub fn close_note(&self, pending_forms: bool) -> &'static str {
        match self.state.phase {
            Phase::Setup if self.untouched_setup(pending_forms) => {
                "Nothing was done, so no run is kept."
            }
            Phase::Setup => "The fight stays saved, in setup.",
            Phase::Running if self.syncs.values().any(|sync| sync.enabled) => {
                "The fight stays saved. Sync stops."
            }
            Phase::Running => "The fight stays saved. Resume it from Encounters.",
            Phase::Ended { .. } => "The fight stays saved.",
        }
    }
}

pub(super) fn snapshot_words(
    copy: &Entry,
    current: Option<&Entry>,
    unreadable: bool,
) -> Option<String> {
    let kind = if super::party_member(copy) {
        "sheet"
    } else {
        "stat block"
    };
    let file = std::path::Path::new(&copy.path)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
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
        None => format!("{file} is not available in this campaign now."),
    };
    Some(format!(
        "This {kind} uses the copy from the start of the fight. {change}"
    ))
}
