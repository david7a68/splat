//! What the run's header reads (the GPUI header is `gui::pages::run::header`): the current
//! turn's reminders, and the shorter forms of a sheet's summary.
use super::{Phase, Run};

impl Run {
    /// The current turn's reminders, from the effects with a time: all of them whole, their
    /// count, and the whole words for the hover and the accessible name.
    pub fn turn_reminders(&self) -> Option<(String, String, String)> {
        if self.fight.state.phase != Phase::Running {
            return None;
        }
        let p = self.fight.state.participants.get(self.current()?)?;
        let mut reminders: Vec<String> = p
            .conditions
            .iter()
            .filter_map(super::Condition::reminder)
            .collect();
        // A count that this turn moves on another participant, such as the caster's spell on
        // its target: `Ogre: Hold Person 3`.
        for other in self
            .fight
            .state
            .participants
            .iter()
            .filter(|o| o.key != p.key)
        {
            reminders.extend(
                other
                    .conditions
                    .iter()
                    .filter(|c| c.clock().and_then(|clock| clock.by.as_deref()) == Some(&p.key))
                    .filter_map(super::Condition::reminder)
                    .map(|words| format!("{}: {words}", other.shown_name())),
            );
        }
        if reminders.is_empty() {
            return None;
        }
        let whole = reminders.join(" · ");
        let full = format!("Reminders for {}: {whole}", p.shown_name());
        Some((whole, reminders.len().to_string(), full))
    }
}

/// The sheet-change notice's forms on the notice line, longest first: the whole summary,
/// then its first changed value with the name (`Brannoch Vale: HP 58 → 54`). A count of
/// removed Undo steps stays in both (FJ1, X47): with no room for it, the notice goes below
/// the roster, where it keeps the count too.
pub fn header_sheet_forms(summary: &str) -> [String; 2] {
    let (changes, removed) = summary
        .rsplit_once(" · ")
        .filter(|(_, removed)| removed.ends_with(" removed"))
        .map_or((summary, String::new()), |(changes, removed)| {
            (changes, format!(" · {removed}"))
        });
    let compact = changes
        .split(", ")
        .next()
        .unwrap_or(changes)
        .replace(&format!("{} ", super::SHEET_CHANGED), ": ");
    [summary.to_owned(), format!("{compact}{removed}")]
}

/// The sheet-change notice's forms under the roster, longest first (`sheet_notice_words`):
/// the values from the last back to the first, then `<name>: <value>` with and without the
/// other sheets, then the name alone. The character's name and a count of removed Undo steps
/// stay in every form (FJ1); the first that fits keeps the notice on one line (FJ4).
pub fn roster_sheet_forms(summary: &str) -> Vec<String> {
    let (summary, removed) = summary
        .rsplit_once(" · ")
        .filter(|(_, removed)| removed.ends_with(" removed"))
        .map_or((summary, String::new()), |(summary, removed)| {
            (summary, format!(" · {removed}"))
        });
    let (first, more) = summary
        .rsplit_once(" and ")
        .filter(|(_, more)| more.ends_with("sheet") || more.ends_with("sheets"))
        .map_or((summary, String::new()), |(first, more)| {
            (first, format!(" and {more}"))
        });
    let values: Vec<&str> = first.split(", ").collect();
    let compact = values[0].replace(super::SHEET_CHANGED, ":");
    let name = values[0]
        .split_once(super::SHEET_CHANGED)
        .map_or(values[0], |(name, _)| name);
    let mut forms: Vec<String> = (1..=values.len())
        .rev()
        .map(|n| format!("{}{more}{removed}", values[..n].join(", ")))
        .collect();
    forms.push(format!("{compact}{more}{removed}"));
    forms.push(format!("{compact}{removed}"));
    if !removed.is_empty() {
        forms.push(format!("{name}{removed}"));
    }
    forms
}
