//! The run page's messages, each with what the DM can do about it.
use super::{
    Command, Draft, Fault, FaultKind, Field, MemberFault, Participant, Phase, Run, RunGroup,
    SINCE_SAVED, hp_line, hp_words,
};
use crate::content::{Entry, Reference};
use crate::design::Tone;
use splat_content_ui::requests::Ask;

pub use splat_combat::encounter_run::SetupBlock;

pub struct Note {
    pub tone: Tone,
    pub words: String,
    pub choices: Vec<(String, Fix)>,
    pub link: Option<Link>,
}

/// Open a place without changing the fight or the targets in Amount.
pub enum Link {
    ReviewSave {
        key: String,
        name: String,
        number: u64,
    },
    Folder(std::path::PathBuf),
}

pub(crate) enum ContinueRefusal {
    Message(Tone, String),
    Copies(String),
}

impl ContinueRefusal {
    /// The short reason also appears in the header and in Undo away from Run.
    pub fn reason(&self) -> &str {
        match self {
            Self::Message(_, why) => why,
            Self::Copies(_) => splat_session_records::encounter_run::KEEP_ONE_SAVE,
        }
    }

    pub fn words(&self) -> String {
        match self {
            Self::Message(_, why) => why.clone(),
            Self::Copies(detail) => format!("{} {detail}", self.reason()),
        }
    }
}

/// The file named by the warning and by its confirmation menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedFile {
    pub name: String,
    pub(super) seen: splat_campaign::file_batch::Print,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fix {
    SaveAsNew,
    Replace(ChangedFile),
    Dismiss,
    Show(Draft),
    Unapplied(bool),
    Untargeted,
    Log,
    Packages,
    EditGroup(uuid::Uuid),
    UseSheets,
    LowerTempHp,
    Read(crate::lookup::EntryFile),
}

impl Note {
    fn new(tone: Tone, words: impl Into<String>) -> Self {
        Self {
            tone,
            words: words.into(),
            choices: Vec::new(),
            link: None,
        }
    }

    fn choice(mut self, words: impl Into<String>, fix: Fix) -> Self {
        self.choices.push((words.into(), fix));
        self
    }

    fn dismiss(self) -> Self {
        self.choice("Dismiss", Fix::Dismiss)
    }

    fn review_save(mut self, (number, row): (u64, &Participant)) -> Self {
        self.link = Some(Link::ReviewSave {
            number,
            key: row.key.clone(),
            name: row.shown_name(),
        });
        self
    }
}

impl Run {
    fn file_note(&self, tone: Tone, words: String) -> Note {
        let mut note = Note::new(tone, words);
        note.link = self
            .path()
            .and_then(|path| path.parent())
            .map(|dir| Link::Folder(dir.to_owned()));
        note
    }

    /// Undo of the ending can still work when Redo of Continue has to wait.
    pub fn show_continue_reason(&self) -> bool {
        !self.undo_continues() || self.continue_redo().is_some()
    }

    pub fn notes(&self) -> Vec<Note> {
        let mut notes = Vec::new();
        let problem = self.save_problem();
        // The dialog shows a failed copy itself. On the roster, give the
        // folder link to the choice so all three actions share one line.
        let copy_error = self
            .copy_failure
            .as_ref()
            .filter(|_| !self.closing() || problem.is_none());
        if let Some(words) = copy_error {
            let message = format!("{} · {words}", self.name);
            notes.push(if problem.is_some() {
                Note::new(Tone::Error, message)
            } else {
                self.file_note(Tone::Error, message)
            });
        }
        if self.ended()
            && self.show_continue_reason()
            && let Some(detail) = &self.listed_copies
        {
            notes.push(self.file_note(Tone::Warning, detail.clone()));
        }
        if let Some(problem) = &self.continue_refusal {
            let note = match problem {
                ContinueRefusal::Message(tone, why) => Note::new(*tone, why),
                ContinueRefusal::Copies(_) => self.file_note(Tone::Warning, problem.words()),
            };
            notes.push(note.dismiss());
        }
        // A refused act ends with the reason: one note says both.
        let says = |error: &&String| problem.as_ref().is_some_and(|it| error.ends_with(it));
        let refused = self.error.as_ref().filter(says);
        if let Some(problem) = &problem {
            let words = refused.unwrap_or(problem);
            let keep = |tone| {
                let note = if copy_error.is_some() {
                    self.file_note(tone, words.clone())
                } else {
                    Note::new(tone, words)
                };
                note.choice(self.save_fix(), Fix::SaveAsNew)
            };
            notes.push(match &self.fault {
                Some(Fault::Changed { file, .. }) => keep(Tone::Warning).choice(
                    "Replace the file with this fight",
                    Fix::Replace(file.clone()),
                ),
                Some(Fault::Gone) => keep(Tone::Error),
                _ => {
                    let name = &self.name;
                    let words = format!(
                        "Splat could not save {name}. {words} Splat will try to save again."
                    );
                    self.file_note(Tone::Error, words)
                }
            });
        }
        if let Some(error) = self.error.as_ref().filter(|_| refused.is_none()) {
            let file_retry = [false, true].into_iter().any(|redo| {
                self.next_step(redo).and_then(|step| step.refused.as_ref()) == Some(error)
            });
            let mut note = if file_retry {
                self.file_note(Tone::Error, format!("{} · {error}", self.name))
            } else {
                Note::new(Tone::Error, error)
            };
            if error == super::dock::SAVE_FIRST
                && let Some(p) = self.blocking_save()
            {
                note = note.review_save(p);
            }
            // `Save or clear the note for Guard 2 first.` has the way to that note, while it waits.
            let named = |(words, _): &(String, Draft)| error.ends_with(&format!("{words} first."));
            if let Some((words, draft)) = self.drafts().into_iter().find(named) {
                let what = words.split(' ').next().unwrap_or_default();
                note = note.choice(format!("Show the {what}"), Fix::Show(draft));
            }
            notes.push(note.dismiss());
        }
        if let Some(row) = self.reviewed_save() {
            notes.push(
                Note::new(Tone::Info, "Corrected the amount. Review the save.")
                    .review_save(row)
                    .dismiss(),
            );
        }
        if let Some(words) = self.unapplied_note() {
            let mut note = Note::new(Tone::Warning, words);
            let pending = || self.waits().filter(|it| !self.left_with_its_row(it));
            use super::dock::Wait;
            if pending().any(|it| matches!(it.waiting_for(), Wait::Ready | Wait::Save)) {
                note = note.choice("Apply", Fix::Unapplied(true));
            }
            if let Some(number) = self.untargeted() {
                let number = super::dock::amount_words(&number.words);
                note = note.choice(format!("Put {number} in Amount"), Fix::Untargeted);
            }
            let drop = match pending().count() {
                1 => "Drop amount…".to_owned(),
                count => format!("Drop all {count} amounts…"),
            };
            notes.push(note.choice(drop, Fix::Unapplied(false)));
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
        if let Some((rows, amount)) = &self.kept_temp {
            let name = |row: &usize| {
                let p = &self.rows()[*row];
                format!("{} on {}", p.temporary_hp, p.shown_name())
            };
            let kept = rows.iter().map(name).collect::<Vec<_>>().join(", ");
            let words = format!("Kept the higher temporary HP: {kept}.");
            let note = Note::new(Tone::Info, words);
            let note = note.choice(format!("Use {amount}"), Fix::LowerTempHp);
            notes.push(note.dismiss());
        }
        if self.state.phase != Phase::Setup {
            return notes;
        }
        let carried = &self.carried;
        if !carried.missing.is_empty() {
            let words = format!(
                "Could not read the run of {}, so that fight’s HP did not carry over.",
                carried.missing.join(", ")
            );
            notes.push(Note::new(Tone::Warning, words));
        }
        let back = self.back_to_sheets();
        if !back.is_empty() {
            let values = hp_words(&back);
            let values = splat_campaign::name_list(&values);
            let from = self.hp_source(&back);
            let words = if carried.saved {
                format!("{SINCE_SAVED} {from}. Saved: {values}.")
            } else {
                format!("{from}. Starting values: {values}.")
            };
            let choice = format!("Use the {} HP", carried.back_word());
            notes.push(Note::new(Tone::Info, words).choice(choice, Fix::UseSheets));
        }
        notes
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
            Fix::Replace(shown) => {
                if self.changed_file() == Some(&shown)
                    && self.keep_this_run().is_ok()
                    && self.state.phase == Phase::Running
                {
                    self.follow_with_keyboard();
                }
            }
            Fix::Dismiss => {
                self.continue_refusal = None;
                self.reviewed_save = None;
                (self.error, self.notice, self.kept_temp) = (None, None, None);
                self.page.give_keyboard_back();
            }
            Fix::Show(place) => self.review(&place),
            Fix::Unapplied(apply) => self.request_unapplied(None, apply),
            Fix::Untargeted => self.take_untargeted(),
            Fix::Log => {
                self.page.show(super::Panel::Log);
                self.page.wants_side_closed = true;
            }
            Fix::Packages => self.page.asks.push(Ask::Packages),
            Fix::EditGroup(id) => {
                let mut groups = self.groups.iter().flat_map(|groups| groups.iter());
                let group = groups.find(|group| group.id == id);
                let ask = group.map(|group| Ask::RunGroup(group.path.clone()));
                self.page.asks.extend(ask);
            }
            Fix::UseSheets => {
                let (word, rows) = (self.carried.back_word(), self.back_to_sheets());
                let line = format!("Party HP set to the {word} values: {}.", hp_line(&rows));
                self.party_hp(format!("use {word} HP"), line, rows);
            }
            Fix::LowerTempHp => {
                if let Some((rows, amount)) = self.kept_temp.take() {
                    let rows = rows.into_iter();
                    let lower = rows.map(|row| Command::TempHp(row, amount));
                    self.run_command(Command::Several(lower.collect()));
                }
                self.follow_with_keyboard();
            }
            Fix::Read(file) => self.page.asks.push(Ask::File(file)),
        }
    }

    pub fn setup_blocked(&self) -> Option<String> {
        self.setup_block().map(|reason| reason.to_string())
    }

    pub fn setup_block(&self) -> Option<SetupBlock> {
        let typed = || {
            let mut rows = self.rows().iter().filter(|p| p.present);
            let bad = |p: &&Participant| {
                let words = self.typed(&p.key, Field::Total);
                words.is_some_and(Self::invalid_total)
            };
            let name = rows.find(bad)?.shown_name();
            Some(SetupBlock::Message(format!(
                "Enter a whole initiative total for {name}."
            )))
        };
        if !self.roster_faults.is_empty() {
            return Some(SetupBlock::Message("Fix the unread row first.".to_owned()));
        }
        let mut people = super::ad_hoc::Npcs::fight([]);
        for (_, row) in self.state.here() {
            if let Some(id) = crate::world::run_npc_id(&row.definition)
                && let Err(why) = people.add(id, &row.name, 1)
            {
                return Some(SetupBlock::Message(why));
            }
        }
        typed().or_else(|| self.state.not_ready(&self.initiative))
    }

    pub fn close_note(&self, pending_forms: bool) -> &'static str {
        if self.untouched_setup(pending_forms) {
            "Nothing was done, so no run is kept."
        } else if self.syncs.values().any(|sync| sync.enabled) {
            "The fight stays saved. Sync stops."
        } else {
            "The fight stays saved."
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
