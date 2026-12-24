//! The travel checks of a journey and the plan: a fight that a check gave goes into the plan
//! with a mark, and starts at its place on the road.
use super::{
    Plan, Sessions,
    plan::{Files, Reveal, Rows, Targets, Words},
};
use crate::{
    saved_runs::SavedRuns,
    sessions::{ActFault, NotShown, insert_in_plan, inserted_in, plan_section, said_of_plan},
    timeline::{self, Book, checks},
};
use std::sync::Arc;
use uuid::Uuid;

/// The checks block of the open journey.
#[derive(Default)]
pub struct Travel {
    pub block: checks::State,
    pub focus_length: bool,
}

/// The fight that starts, and the campaign's files at that moment.
pub struct RoadFight {
    pub source: Option<Uuid>,
    pub targets: Arc<Targets>,
    pub runs: SavedRuns,
}

/// The object of the result, for `Acts`.
pub fn road_key(journey: &str) -> String {
    format!("road:{journey}")
}

fn read(body: &str, session: Uuid, events: &[timeline::Event], files: Files<'_>) -> Rows {
    let words = Words {
        session: Some(session),
        path: None,
        headings: &crate::sessions::headings(body),
        linked: &[],
    };
    Rows::read(&words, events, &timeline::clock(events), files, None)
}

/// The link of the planned fight, with a mark of the journey and the check it is for.
fn plan_line(book: &Book, journey: &str, chosen: &checks::Planned) -> String {
    let event = book.position(journey).map(|at| &book.events()[at]);
    let check = event.and_then(|event| event.checks.iter().find(|check| **check == chosen.check));
    let mark = check.and_then(|check| checks::RoadMark::new(journey, check));
    let mark = mark.map_or_else(String::new, |mark| format!(" {}", mark.comment()));
    format!("- [[{}]]{mark}", chosen.name)
}

/// The words with `line` before the first fight still to come, else at the end of the plan.
fn plan_first(body: &str, line: &str, rows: &Rows) -> Result<String, NotShown> {
    let mut words = body.to_owned();
    let Some(first) = rows.fight_line(None) else {
        insert_in_plan(&mut words, line)?;
        return Ok(words);
    };
    let at = first.line.start;
    words.insert_str(at, &format!("{line}\n"));
    inserted_in(&words, plan_section, at..at + line.len())?;
    Ok(words)
}

impl Sessions {
    pub fn travel(&mut self) -> &mut Travel {
        &mut self.travel
    }

    /// The mark of the next plan line of this encounter, as the file is now.
    pub fn road_mark(
        &self,
        session: Option<Uuid>,
        fight: &RoadFight,
        events: &[timeline::Event],
    ) -> Option<checks::RoadMark> {
        let session = session?;
        let note = self.notes.iter().find(|note| note.id == session)?;
        let text = std::fs::read_to_string(&note.path).ok()?;
        let at = fight.targets.run_fight(fight.source?)?;
        let files = Files {
            targets: &fight.targets,
            runs: &fight.runs,
            read: [None; 2],
        };
        let rows = read(&text, session, events, files);
        checks::marked(&rows.fight_line(Some(at))?.words).1
    }

    /// Where a fight that starts now is played, from the files as they are now. `None` for a
    /// fight with no mark.
    pub fn road_at_begin(
        &self,
        book: &mut Book,
        session: Option<Uuid>,
        fight: &RoadFight,
    ) -> Option<Result<(checks::RoadMark, timeline::Within), &'static str>> {
        let read = book.read_if_changed() && book.unreadable().is_none();
        let mark = self.road_mark(session, fight, book.events())?;
        if !read {
            return Some(Err(
                "Splat cannot read its travel check now, so this fight follows the last event.",
            ));
        }
        let placed = mark.place(book.events(), session);
        Some(placed.map(|within| (mark, within)))
    }

    /// After the save of a fight placed at `mark`: the reason when its check is not there any
    /// more, and then the fight follows the session's last event.
    pub fn confirm_road(
        &self,
        book: &mut Book,
        session: Option<Uuid>,
        run: Uuid,
        fight: &RoadFight,
        mark: &checks::RoadMark,
    ) -> Option<&'static str> {
        book.save();
        let events = book.events().iter();
        let others: Vec<_> = events
            .filter(|event| event.run != Some(run))
            .cloned()
            .collect();
        let read = self.road_mark(session, fight, &others);
        let why = match read {
            Some(read) if read == *mark => mark.place(book.events(), session).err(),
            _ => Some(checks::ROAD_CHANGED),
        };
        if why.is_some() {
            book.leave_journey(run);
        }
        why
    }

    /// The plan that the checks of `journey` offer fights to: its session's. A journey with no
    /// session has a plan with no rows.
    pub fn journey_plan(
        &mut self,
        book: &Book,
        journey: &str,
        files: Files<'_>,
    ) -> std::rc::Rc<Rows> {
        let Some(at) = book.position(journey) else {
            return Default::default();
        };
        match book.events()[at].session {
            Some(note) => self.plan_rows(note, book, files, None).unwrap_or_default(),
            None => std::rc::Rc::new(Rows {
                targets: files.targets.clone(),
                ..Rows::default()
            }),
        }
    }

    /// `Plan “…”` on a check result: the line goes into the note of the journey's session, open
    /// or not. A fight that is still to come there gets no second line.
    pub fn plan_check(
        &mut self,
        book: &Book,
        journey: &str,
        chosen: &checks::Planned,
        files: Files<'_>,
    ) -> Result<(), String> {
        let at = book.position(journey);
        let note = at.and_then(|at| book.events()[at].session);
        let note = note.filter(|note| self.gv_note_of(*note).is_some());
        let note = note.ok_or("Plan line not added. This journey’s session note is gone.")?;
        let line = plan_line(book, journey, chosen);
        let name = &chosen.name;
        let mut said = String::new();
        let mut there = false;
        let written = self.write_note(note, |body| {
            let rows = read(body, note, book.events(), files);
            there = rows.plans(&chosen.name) == Some(true);
            if there {
                return Err(ActFault::LineChanged);
            }
            said = said_of_plan(body, format!("Added “{name}” to the plan."));
            Ok(plan_first(body, &line, &rows)?)
        });
        if there {
            return Ok(());
        }
        let session = self.gv_name_of(note);
        let why = |fault: ActFault| fault.words_of(session.as_deref());
        let mut undo = written.map_err(|fault| format!("Plan line not added. {}", why(fault)))?;
        self.acts.swap(
            road_key(journey),
            said,
            format!("Undo add {name}"),
            move |sessions| sessions.swap_note(&mut undo),
        );
        self.acts.owned_by(note);
        Ok(())
    }

    /// An act on the checks of a journey, from its row in the plan.
    pub fn travel_act(&mut self, book: &mut Book, id: &str, act: checks::Act, plan: &Plan<'_>) {
        self.travel.block.problem = None;
        self.scenes.reveal = Some(Reveal::Row(id.to_owned()));
        let done = match &act {
            checks::Act::Plan(chosen) => self.plan_check(book, id, chosen, plan.files()),
            _ => checks::apply(book, id, &act, plan.tables).map(drop),
        };
        if act == checks::Act::Start {
            self.scenes.open = Some(id.to_owned());
            let empty = |at: usize| book.events()[at].duration.trim().is_empty();
            self.travel.focus_length = book.position(id).is_some_and(empty);
        }
        if let Err(why) = done {
            self.travel.block.failed(&act, why);
        }
    }
}
