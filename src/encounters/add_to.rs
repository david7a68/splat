//! Add a creature to an encounter from any page that shows the creature.
use super::doc::counts_up;
use super::edit::half_typed;
use super::*;

/// The length of the short list.
const PLACES: usize = 6;
const GONE: &str = "This encounter is no longer in the campaign. Choose another one.";
const CHANGED: &str = "The encounter changed since. Nothing was undone.";

/// An encounter in the short list, and why it is there.
pub struct AddPlace {
    pub id: Uuid,
    pub name: String,
    pub detail: String,
    pub summary: Option<String>,
}

impl Encounters {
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
        let editor = to.and_then(|id| self.editor(id).or_else(|| self.clean_history.get(&id)));
        let copy = editor.and_then(|editor| editor.copying_row().map(str::to_owned));
        let title = to
            .map(|id| self.listed_name(&Listed::Note(id)).ok_or(GONE))
            .transpose()?;
        let mut fresh = None;
        let draft = match to {
            None => fresh.insert(Encounter::for_party(snapshot)),
            Some(id) if self.open_encounter() == Some(id) => {
                self.open.draft.as_mut().ok_or(GONE)?
            }
            Some(id) if self.clean_history.contains_key(&id) => self
                .clean_history
                .get_mut(&id)
                .and_then(|open| open.draft.as_mut())
                .ok_or(GONE)?,
            Some(id) if self.waiting.contains_key(&id) => self
                .waiting
                .get_mut(&id)
                .and_then(|open| open.draft.as_mut())
                .ok_or(GONE)?,
            Some(id) => {
                let file = snapshot.templates.first_with_id(id).ok_or(GONE)?;
                let active = self.active.as_ref().ok_or(STILL_READING)?;
                let draft = fresh.insert(Encounter::open(&active.path, &file.path)?);
                if draft.id != id || draft.name != file.name {
                    return Err(format!(
                        "{} changed on disk. Reload the encounters.",
                        file.path
                    ));
                }
                draft
            }
        };
        let (id, opening) = (draft.id, draft.key);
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
        let (rows, typed) = draft.doc.table();
        let waits = |key: &str| copy.as_deref() == Some(key) || half_typed(typed, key);
        let was = counts_up(rows, &made, &snapshot.catalogue, waits).cloned();
        if let Some(was) = &was {
            made = Row {
                count: RowCount::new(was.number() + count),
                ..was.clone()
            };
            rows.pop();
        }
        rows.push(made.clone());
        draft.include_sides(&Sides::default());
        if let Some(open) = self.clean_history.remove(&id) {
            self.park(id, open);
        }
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
        let label = format!("Undo add {name}");
        let how_many = times(count);
        let mut words = format!("Added {how_many}“{name}” to the draft of “{title}”.");
        let object = format!("{opening}:{}", made.key);
        if was.is_some() {
            // The editor's own result of this row has an older count.
            let open = self.waiting.get_mut(&id).unwrap_or(&mut self.open);
            open.row_acts.changed(&object);
            words += &format!(" Count is now {}.", made.number());
        }
        self.acts.checked(object, words, label, move |page| {
            page.take_back(id, opening, &made, was.as_ref())
        });
        self.acts.owned_by(format!("roster:{opening}"));
        let result = self.acts.newest_first().next().expect("this add").id;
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

    /// `was`: the row before the add counted it up.
    fn take_back(
        &mut self,
        id: Uuid,
        opening: Uuid,
        made: &Row,
        was: Option<&Row>,
    ) -> Result<(), String> {
        let open = self.waiting.get_mut(&id).unwrap_or(&mut self.open);
        let draft = open
            .draft
            .as_mut()
            .filter(|d| d.id == id && d.key == opening)
            .ok_or(CHANGED)?;
        let (rows, typed) = draft.doc.table();
        let at = edit::untouched(rows, typed, made).ok_or(CHANGED)?;
        if let Some(was) = was {
            rows[at] = was.clone();
        } else {
            rows.remove(at);
            open.expanded.take_if(|open| *open == made.key);
        }
        if !open.kept()
            && let Some(removed) = self.take_parked(id)
        {
            self.set_aside(id, removed);
        }
        self.ledger.forget();
        Ok(())
    }
}
