//! Add a creature to an encounter from any page that shows the creature.
use super::*;

/// The length of the short list.
const PLACES: usize = 6;
const GONE: &str = "This encounter is no longer in the campaign. Choose another one.";

/// An encounter in the short list, and why it is there.
pub struct AddPlace {
    pub id: Uuid,
    pub name: String,
    pub detail: String,
    pub summary: Option<String>,
}

impl Encounters {
    /// The reader can keep a checked Add after Save, while the saved opening
    /// remains on screen. A refresh can also replace an otherwise clean roster.
    pub(super) fn reader_rows(&self) -> Vec<(design::ResultOrder, Row)> {
        let Some(draft) = &self.open.draft else {
            return Vec::new();
        };
        let prefix = format!("{}:", draft.key);
        self.acts
            .newest_first()
            .filter_map(|act| {
                let key = act.object.strip_prefix(&prefix)?;
                Some((act.id, draft.row(key)?.clone()))
            })
            .collect()
    }

    pub(super) fn check_reader_rows(&mut self, rows: Vec<(design::ResultOrder, Row)>) {
        let Some(draft) = &self.open.draft else {
            return;
        };
        for (id, row) in rows {
            if draft.row(&row.key) != Some(&row) {
                self.acts.forget(id);
            }
        }
    }

    /// The encounter in the editor, with its name.
    pub fn open_place(&self) -> Option<(Uuid, String)> {
        let draft = self.open.draft.as_ref()?;
        Some((draft.id, self.editor_label(&self.open)?))
    }

    /// Put the open editor first, then planned encounters, then drafts and other ready encounters.
    /// A planned encounter keeps its place when it has a draft.
    pub fn add_places(&mut self, story: &Story<'_>) -> Vec<AddPlace> {
        let mut places = Vec::new();
        if let Some((id, title)) = self.open_place() {
            places.push(AddPlace {
                id,
                name: title,
                detail: "Open in Encounters".into(),
                summary: self.draft_summary(id),
            });
        }
        let Body::Ledger(ledger) = self.list_body(story) else {
            return places;
        };
        let names = self.plan_kept().names;
        let templates = self.snapshot.as_ref().map(|all| &all.templates);
        let plan_of = |id| {
            let file = templates?.first_with_id(id)?;
            let links = story.planned.links_of(id, &file.name, &file.path, &names);
            links.0
        };
        let rows = ledger.rows.iter().filter_map(|row| match &row.kind {
            RowKind::Draft {
                id, group: false, ..
            } => {
                let draft = self.waiting.get(id)?.draft.as_ref()?;
                let numbered = draft.baseline.is_none() && row.name != shown_name(&draft.name);
                Some((row, *id, plan_of(*id), if numbered { "" } else { "Draft" }))
            }
            RowKind::Ready { note, planned, .. } => Some((row, note.id, planned.clone(), "")),
            _ => None,
        });
        let rows: Vec<_> = rows.collect();
        for planned_first in [true, false] {
            let group = rows.iter();
            for (row, id, plan, state) in group.filter(|row| row.2.is_some() == planned_first) {
                if places.len() == PLACES {
                    return places;
                }
                let id = *id;
                let detail = match plan {
                    Some(plan) if state.is_empty() => plan.clone(),
                    Some(plan) => format!("{plan} · {state}"),
                    None => (*state).to_owned(),
                };
                if !places.iter().any(|place| place.id == id) {
                    places.push(AddPlace {
                        id,
                        name: row.name.clone(),
                        detail,
                        summary: match &row.kind {
                            RowKind::Draft { summary, .. } => Some(summary.clone()),
                            _ => None,
                        },
                    });
                }
            }
        }
        places
    }

    /// Why no encounter can take this creature.
    pub fn cannot_join(&self, creature: Uuid) -> Option<String> {
        let read = self
            .snapshot
            .as_ref()
            .and_then(|all| all.creature(creature));
        match read {
            Some(creature) => creature.unavailable.clone(),
            None => Some(STILL_READING.into()),
        }
    }

    /// Whether an encounter can have more than one of this creature.
    pub fn joins_many(&self, creature: Uuid) -> bool {
        let read = self
            .snapshot
            .as_ref()
            .and_then(|all| all.creature(creature));
        read.is_some_and(|creature| creature.can_repeat())
    }

    /// Add to a draft by the rule of the editor's search. The reader never writes an encounter file.
    pub fn add_to_encounter(
        &mut self,
        to: Option<Uuid>,
        creature: Uuid,
        count: u64,
    ) -> Result<design::ResultOrder, String> {
        let snapshot = self.snapshot.as_ref().ok_or(STILL_READING)?;
        let creature = snapshot
            .creature(creature)
            .ok_or("This creature is no longer available.")?;
        if let Some(why) = &creature.unavailable {
            return Err(why.clone());
        }
        if !(1..=content::encounter_group::MAX_COUNT).contains(&count)
            || count > 1 && !creature.can_repeat()
        {
            return Err("Check the number of creatures.".into());
        }
        let title = to
            .map(|id| self.listed_name(&Listed::Note(id)).ok_or(GONE))
            .transpose()?;
        let mut fresh = None;
        let editor = to.and_then(|id| self.editor(id).or_else(|| self.clean_history.get(&id)));
        let draft = match (to, editor) {
            (None, _) => &*fresh.insert(Encounter::for_party(snapshot)),
            (_, Some(open)) => open.draft.as_ref().ok_or(GONE)?,
            (Some(id), None) => {
                let file = snapshot.templates.first_with_id(id).ok_or(GONE)?;
                let active = self.active.as_ref().ok_or(STILL_READING)?;
                let draft = fresh.insert(Encounter::open(&active.path, &file.path)?);
                if draft.id != id || draft.name != file.name {
                    return Err(format!(
                        "{} changed on disk. Reload the encounters.",
                        file.path
                    ));
                }
                &*draft
            }
        };
        let id = draft.id;
        let name = creature.choice_name();
        if snapshot
            .person_rows(&draft.rows, creature.id)
            .next()
            .is_some()
        {
            let title = title.as_deref().unwrap_or(&draft.name);
            return Err(format!("“{name}” is already in “{title}”."));
        }
        let mut made = creature.new_row(Table::Roster);
        made.count = RowCount::new(count);
        if let Some(draft) = fresh {
            if to.is_none() {
                self.create(draft.into(), open::Destination::Page);
                self.asks.push(Ask::Encounters);
            } else {
                self.park(id, draft.into());
            }
        }
        // Only the editor that stays open knows which draft number it received.
        let title = title.unwrap_or_else(|| self.editor_label(&self.open).expect("new encounter"));
        let result = self
            .with_editor(id, |page| page.put_in_draft(made, &name, &title))
            .ok_or(GONE)?;
        self.ledger.forget();
        Ok(result)
    }

    /// `Open encounter` on the result of the last add. An open encounter stays as it is, with its
    /// link to a plan.
    pub fn offer_visit(&mut self, id: Uuid) {
        self.acts.offer("Open encounter", move |page| {
            let shown = match page.open_encounter() == Some(id) {
                true => Ok(()),
                false => page.visit(id, open::Destination::Page, None),
            };
            match shown {
                Ok(()) => page.asks.push(Ask::Encounters),
                Err(why) => page.fail(why),
            }
        });
    }
}
