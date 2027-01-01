//! A read-only review uses the same recovery key and value as the live field.
use super::{Field, NoteDraft, Participant, Phase, Run, ad_hoc::AdHoc, draft_row};
use splat_content::recovery::{Drafts, Editor, key};

/// A suggestion comes from the Log. An edit belongs to the DM.
/// Both need a checkpoint while the fight has changes waiting to save.
#[derive(Default)]
pub enum OutcomeInput {
    #[default]
    Empty,
    Offered(String),
    Edited(String),
}

impl From<&str> for OutcomeInput {
    fn from(words: &str) -> Self {
        if words.is_empty() {
            Self::Empty
        } else {
            Self::Edited(words.to_owned())
        }
    }
}

impl OutcomeInput {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Offered(words) | Self::Edited(words) => words,
            Self::Empty => "",
        }
    }

    pub(super) fn draft(&self, phase: &Phase) -> Option<&str> {
        let Self::Edited(words) = self else {
            return None;
        };
        match phase {
            Phase::Ended { outcome } if outcome == words => None,
            _ => Some(words),
        }
    }

    pub(super) fn resume(&mut self, previous: &Phase, keep_outcome: bool) {
        if let Phase::Ended { outcome } = previous
            && self.draft(previous).is_none()
        {
            *self = if keep_outcome {
                outcome.as_str().into()
            } else {
                Self::Offered(outcome.clone())
            };
        }
    }
}

#[derive(Clone)]
pub struct FightDraft {
    key: String,
    saved: Saved,
}

// Undo puts back the original value in the format that the live field reads.
#[derive(Clone, serde::Serialize)]
#[serde(untagged)]
enum Saved {
    Note(NoteDraft),
    Effect(String),
    Outcome(String),
    Arrival(Box<AdHoc>),
}

impl AdHoc {
    fn draft_name(&self) -> String {
        self.picked
            .as_ref()
            .map_or_else(|| self.query.clone(), |it| it.choice_name())
    }

    pub(super) fn draft_label(&self) -> String {
        creature_label(&self.draft_name())
    }

    fn draft_words(&self) -> String {
        let mut lines = vec![self.draft_name()];
        for (label, value) in [
            ("Count", &self.count),
            ("HP", &self.hp),
            ("AC", &self.ac),
            ("Initiative", &self.total),
        ] {
            if !value.is_empty() {
                lines.push(format!("{label}: {value}"));
            }
        }
        let side = crate::design::reader::human_label(self.side());
        lines.push(format!("Side: {side}"));
        lines.join("\n")
    }
}

fn creature_label(name: &str) -> String {
    if name.is_empty() {
        return "new creature".to_owned();
    }
    format!("new creature “{name}”")
}

// The rail needs only the name, even when the saved creature carries a long stat block.
fn pending_creature(drafts: &Drafts, key: &str) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct Form {
        query: String,
        picked: Option<Picked>,
    }
    #[derive(serde::Deserialize)]
    struct Picked {
        entry: Name,
        file: Option<String>,
    }
    #[derive(serde::Deserialize)]
    struct Name {
        name: String,
    }
    let form = drafts.pending::<Form>(key)?;
    let name = match form.picked {
        Some(it) => crate::library::presentation::list_subtitle(&it.entry.name, it.file.as_deref()),
        None => form.query,
    };
    Some(creature_label(&name))
}

impl FightDraft {
    pub fn pending_label(drafts: &Drafts, key: &str) -> Option<String> {
        let (field, words) = match key.rsplit_once('/')?.1 {
            "note" => ("note", drafts.pending::<(&str, &str)>(key)?.1),
            "effect" => ("effect", drafts.pending::<&str>(key)?),
            "outcome" => ("outcome", drafts.pending::<&str>(key)?),
            "arrival" => return pending_creature(drafts, key),
            _ => return None,
        };
        let title = crate::design::start_of(words, 40);
        Some(format!("{field} “{title}”"))
    }

    pub fn review(run: Option<&Run>, drafts: Option<&Drafts>, key: &str) -> Option<Self> {
        let saved = Self::read(run, drafts, key)?;
        Some(Self {
            key: key.to_owned(),
            saved,
        })
    }

    fn read(run: Option<&Run>, drafts: Option<&Drafts>, key: &str) -> Option<Saved> {
        if let Some(run) = run.filter(|run| run.owns_draft(key)) {
            if key == run.outcome_key() {
                if run.can_edit_outcome() {
                    return None;
                }
                return Some(Saved::Outcome(
                    run.outcome.draft(&run.state.phase)?.to_owned(),
                ));
            }
            if !run.ended() {
                return None;
            }
            if key == run.arrival_key() {
                return run
                    .ad_hoc
                    .has_input()
                    .then(|| Saved::Arrival(Box::new(run.ad_hoc.clone())));
            }
            let (p, field) = run.draft_owner(key)?;
            let words = run
                .typed(&p.key, field)
                .filter(|s| !s.is_empty())?
                .to_owned();
            return Some(match field {
                Field::Note => Saved::Note((p.notes.clone(), words)),
                _ => Saved::Effect(words),
            });
        }
        let drafts = drafts?;
        match key.rsplit_once('/')?.1 {
            "note" => Some(Saved::Note(drafts.pending(key)?)),
            "effect" => Some(Saved::Effect(drafts.pending(key)?)),
            "outcome" => Some(Saved::Outcome(drafts.pending(key)?)),
            "arrival" => Some(Saved::Arrival(drafts.pending(key)?)),
            _ => None,
        }
    }

    pub fn contents(&self) -> (&'static str, String) {
        match &self.saved {
            Saved::Note((_, words)) => (
                "The note was not added. You can copy it without continuing the fight.",
                words.clone(),
            ),
            Saved::Effect(words) => (
                "The effect was not added. You can copy it without continuing the fight.",
                words.clone(),
            ),
            Saved::Outcome(words) => (
                "You can copy this outcome without changing the fight.",
                words.clone(),
            ),
            Saved::Arrival(form) => (
                "The creature did not join. You can copy its details without continuing the fight.",
                form.draft_words(),
            ),
        }
    }

    pub fn discard(&self, run: Option<&mut Run>, drafts: &mut Drafts) -> Option<()> {
        let key = self.key.as_str();
        let current = Self::read(run.as_deref(), Some(drafts), key)?;
        // A picked creature can have the same name and different saved details.
        if serde_json::to_value(&self.saved).ok()? != serde_json::to_value(current).ok()? {
            return None;
        }
        if let Some(run) = run.filter(|run| run.owns_draft(key)) {
            if let Saved::Outcome(_) = &self.saved {
                run.outcome = OutcomeInput::Empty;
            } else if let Some((p, field)) = run.draft_owner(key) {
                let row = p.key.clone();
                run.take_typed(&row, field)?;
            } else {
                run.discard_creature(Some(drafts));
                return Some(());
            }
            // End its checkpoint even while the end of the fight is saving.
            if let Some(claim) = drafts.open(&run.draft_editor, key.to_owned()) {
                claim.resolved(drafts);
            }
        } else {
            let editor = Editor::default();
            let (claim, _) = drafts.claim::<serde_json::Value>(&editor, key.to_owned());
            claim.resolved(drafts);
        }
        Some(())
    }

    pub fn restore(&self, run: Option<&mut Run>, drafts: &mut Drafts) -> bool {
        let key = self.key.as_str();
        if drafts.is_open(key) || drafts.is_pending(key) {
            return false;
        }
        if let Some(run) = run.filter(|run| run.owns_draft(key)) {
            if let Saved::Outcome(words) = &self.saved {
                if run.outcome.draft(&run.state.phase).is_some() {
                    return false;
                }
                run.outcome = words.as_str().into();
            } else if let Some((p, field)) = run.draft_owner(key) {
                let words = match &self.saved {
                    Saved::Note((before, words)) if p.notes == *before => words,
                    Saved::Effect(words) => words,
                    _ => return false,
                };
                if run.typed(&p.key, field).is_some_and(|s| !s.is_empty()) {
                    return false;
                }
                let row = p.key.clone();
                run.type_in(&row, field, words);
            } else if let Saved::Arrival(form) = &self.saved
                && !run.ad_hoc.has_input()
            {
                run.ad_hoc.clone_from(form);
            } else {
                return false;
            }
        } else {
            let editor = Editor::default();
            let (claim, _) = drafts.claim::<serde_json::Value>(&editor, key.to_owned());
            claim.update(drafts, &self.saved);
        }
        true
    }
}

impl Run {
    pub(super) fn outcome_key(&self) -> String {
        key::run(&format!("run/{}", self.id), "outcome")
    }

    pub(super) fn recover_outcome(&mut self, drafts: &mut Drafts) {
        let (claim, saved) = drafts.claim::<String>(&self.draft_editor, self.outcome_key());
        if let Some(words) = saved
            && !matches!(self.outcome, OutcomeInput::Edited(_))
            && self.outcome.as_str() != words
        {
            self.outcome = words.as_str().into();
        }
        // Sync can replace a saved ending before Continue writes the new Log.
        let words = self.outcome.as_str();
        if (self.unsaved && !words.is_empty()) || self.outcome.draft(&self.state.phase).is_some() {
            return claim.update(drafts, words);
        }
        if matches!(self.outcome, OutcomeInput::Edited(_)) {
            self.outcome = OutcomeInput::Empty;
        }
        claim.resolved(drafts);
    }

    pub(super) fn arrival_key(&self) -> String {
        key::run(&format!("run/{}", self.id), "arrival")
    }

    /// A deliberate discard ends this draft even while an unrelated step is saving.
    pub fn discard_creature(&mut self, drafts: Option<&mut Drafts>) {
        self.ad_hoc = AdHoc::default();
        if let Some(drafts) = drafts
            && let Some(claim) = drafts.open(&self.draft_editor, self.arrival_key())
        {
            claim.resolved(drafts);
        }
    }

    fn owns_draft(&self, key: &str) -> bool {
        key == self.outcome_key() || key == self.arrival_key() || self.draft_owner(key).is_some()
    }

    fn draft_owner(&self, key: &str) -> Option<(&Participant, Field)> {
        let owner = format!("run/{}", self.id);
        let (row, field) = key.rsplit_once('/')?;
        let field = match field {
            "note" => Field::Note,
            "effect" => Field::Effect,
            _ => return None,
        };
        let p = self.rows().iter().find(|p| draft_row(&owner, p) == row)?;
        Some((p, field))
    }
}
