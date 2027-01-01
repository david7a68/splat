//! The travel checks of a journey and the plan: a fight that a check gave goes into the plan
//! with a mark, and starts at its place on the road.
use super::{
    Note, Plan, Sessions,
    plan::{AddFile, Files, Reveal, Rows, Targets, Words, plan_link_to, read_plan_file},
    play::Stage,
};
use crate::{
    design::memo::{Memo, Revised, Revision},
    saved_runs::SavedRuns,
    sessions::{
        ActFault, Draft, NotShown, insert_in_plan, inserted_in, plan_section, said_of_plan,
    },
    timeline::{self, Book, checks},
};
use splat_campaign::file_batch::Print;
use splat_session_records::encounters::NextSession;
use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
};
use uuid::Uuid;

/// Events and Timeline share each journey’s checks until the campaign closes.
#[derive(Default)]
pub struct Travel {
    entries: HashMap<String, checks::State>,
    pub focus_length: bool,
    setup: Option<(SetupRead, Option<String>)>,
}

impl Travel {
    pub fn checks(&mut self, journey: &str) -> &mut checks::State {
        self.entries.entry(journey.to_owned()).or_default()
    }
}

/// A save can change which plan round one reads without changing the draft's words.
#[derive(PartialEq)]
struct SetupRead {
    session: Uuid,
    disk: Option<Print>,
    draft: Option<(u64, bool)>,
    words: u64,
    book: Revision,
    files: [Revision; 2],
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

/// The next sessions, worked out again only when one of these facts is new.
#[derive(Default)]
pub(super) struct Near {
    facts: Revised<Option<NearFacts>>,
    kept: Memo<(Revision, Revision, Revision), Arc<[NextSession]>>,
}

#[derive(PartialEq, Eq)]
struct NearFacts {
    playing: Option<Uuid>,
    ended: usize,
    read: (u64, Revision),
    today: String,
}

/// The object of the result of an encounter that the list put in a plan.
fn planned_key(encounter: Uuid) -> String {
    format!("planned:{encounter}")
}

fn read(
    carried: super::plan::FightLinks,
    body: &str,
    session: Uuid,
    book: &Book,
    before: Option<Uuid>,
    files: Files<'_>,
) -> Rows {
    let words = Words {
        session: Some(session),
        carried,
        path: None,
        headings: &crate::sessions::headings(body),
        linked: &[],
    };
    Rows::read(&words, book, before, files, None)
}

/// The words with `line` before the first fight still to come, else at the end of the plan.
fn plan_first(body: &str, line: &str, rows: &Rows) -> Result<String, NotShown> {
    let mut words = body.to_owned();
    let Some(first) = rows.fight_line(None, None) else {
        insert_in_plan(&mut words, line)?;
        return Ok(words);
    };
    // Insert before the outermost list item. Otherwise a nested fight and its directions
    // would become children of the new fight.
    let parent = crate::sessions::plan_items(body).find(|span| span.contains(&first.link.start));
    let (at, prefix) = parent.as_ref().map_or((first.line.start, ""), |span| {
        let at = body[..span.start].rfind('\n').map_or(0, |start| start + 1);
        (at, &body[at..span.start])
    });
    // Match the outer bullet's column so its whole list cannot nest under the new fight.
    let line = format!("{prefix}{line}");
    // A paragraph directly after a list marker can become part of its item.
    let gap = if parent.is_some() { "\n" } else { "\n\n" };
    words.insert_str(at, &format!("{line}{gap}"));
    inserted_in(&words, plan_section, at..at + line.len())?;
    Ok(words)
}

impl Sessions {
    /// With the Timeline, all that `stage` and `is_to_come` read. They change when it changes.
    pub fn play_facts(&mut self) -> (Revision, Revision) {
        self.near.facts.set(Some(NearFacts {
            playing: self.in_play(),
            ended: self.ended_here().map_or(0, BTreeSet::len),
            read: self.folder_read.play_facts(),
            today: crate::hermetic::today(),
        }));
        (self.notes.revision(), self.near.facts.revision())
    }

    /// The session in play and the two nearest that are to come. Two notes with one number also
    /// show their files.
    pub fn next_sessions(&mut self, book: &Book) -> Arc<[NextSession]> {
        let (notes, facts) = self.play_facts();
        let key = (notes, book.shape_revision(), facts);
        if let Some(near) = self.near.kept.get(key) {
            return Arc::clone(near);
        }
        let near = self.read_next(book);
        Arc::clone(self.near.kept.get_or(key, || near))
    }

    fn read_next(&self, book: &Book) -> Arc<[NextSession]> {
        let playing = self.in_play();
        let playing = playing.and_then(|id| self.notes.iter().find(|note| note.id == id));
        // The notes stand newest first.
        let planned = self.notes.iter().rev();
        let planned = planned.filter(|note| self.stage(note.id, book) == Some(Stage::Planned));
        let near = playing.into_iter().chain(planned.take(2));
        let root = self.campaign.as_ref().map(|campaign| &*campaign.path);
        near.map(|note| {
            let file = root.filter(|_| self.folder_read.shared_number(note.number));
            let file = file.map(|root| crate::world::indexed_path(root, &note.path));
            let file = file.map(|file| format!(" · {file}"));
            NextSession {
                id: note.id,
                words: format!("Session {}{}", note.number, file.unwrap_or_default()),
                playing: playing.is_some_and(|own| own.id == note.id),
            }
        })
        .collect()
    }

    /// A line for an encounter at the end of the plan of `session`, from the list of encounters.
    pub fn plan_encounter(
        &mut self,
        session: Uuid,
        file: &AddFile,
        name: &str,
        plan: &Plan<'_>,
    ) -> Result<(), String> {
        let line = format!("- {}", plan_link_to(&plan.targets, false, file)?);
        let to = self.distinct_name(session).unwrap_or_default();
        let written = self.write_note(session, |body| {
            let mut words = body.to_owned();
            insert_in_plan(&mut words, &line)?;
            Ok(words)
        });
        let mut undo =
            written.map_err(|fault| format!("“{name}” is not in the plan. {}", fault.words()))?;
        let key = planned_key(file.id);
        self.acts.swap(
            key.clone(),
            format!("Added “{name}” to the plan of {to}."),
            format!("Undo add {name} to the plan"),
            crate::design::acts::Redo::NoWords,
            move |sessions| sessions.swap_note(&mut undo),
        );
        self.acts.owned_by(session);
        self.planned_encounter = Some(key);
        Ok(())
    }

    /// The result of the last encounter that the list put in a plan.
    pub fn planned_act(&self) -> Option<&splat_design::design::acts::Act<Self>> {
        self.acts.of(self.planned_encounter.as_ref()?)
    }

    /// The same result, when it is of this encounter.
    pub fn planned_act_of(
        &self,
        encounter: Uuid,
    ) -> Option<&splat_design::design::acts::Act<Self>> {
        self.planned_act()
            .filter(|act| act.object == planned_key(encounter))
    }

    pub fn travel(&mut self) -> &mut Travel {
        &mut self.travel
    }

    /// Preview the same line round one will check again. Reading the plan and the open run
    /// touches disk, so do it only when one of their inputs changes.
    pub fn setup_day(
        &mut self,
        session: Uuid,
        book: &Book,
        files: [Revision; 2],
        fight: impl FnOnce() -> RoadFight,
    ) -> Option<&str> {
        // A sync copy can leave the open draft unchanged but its plan ambiguous.
        let Some(note) = self
            .folder_read
            .unique(session)
            .filter(|_| book.unreadable().is_none() && !book.conflict())
        else {
            self.travel.setup = None;
            return None;
        };
        let key = SetupRead {
            session,
            disk: self.folder_read.note_print(&note.path),
            draft: self
                .plan_draft(note)
                .map(|draft| (draft.writes(), draft.autosaves())),
            words: self.words_revision(session),
            book: book.session_revision(session),
            files,
        };
        if self
            .travel
            .setup
            .as_ref()
            .is_none_or(|(read, _)| *read != key)
        {
            let mark = self.road_mark(Some(session), &fight(), book, None);
            let day = mark.and_then(|mark| mark.day_words(book, Some(session)));
            self.travel.setup = Some((key, day));
        }
        self.travel.setup.as_ref()?.1.as_deref()
    }

    fn plan_draft(&self, note: &Note) -> Option<&Draft> {
        self.draft
            .as_ref()
            .filter(|draft| draft.note_id() == Some(note.id) && draft.path == note.path)
    }

    /// The plan and encounter as they stand at this read.
    fn fight_plan(
        &mut self,
        session: Option<Uuid>,
        fight: &RoadFight,
        book: &Book,
        before: Option<Uuid>,
    ) -> Option<(Rows, usize)> {
        let session = session?;
        let at = *self.note_places().get(&session)?;
        let note = &self.notes[at];
        let disk = read_plan_file(note, self.campaign.as_ref(), self.folder.as_deref()).ok()?;
        // A fresh choice can still be waiting for autosave. Use the open note
        // only while the file still has the words that the DM edited.
        let draft = self
            .plan_draft(note)
            .filter(|draft| draft.autosaves() && draft.file_text() == Some(&disk));
        let text = draft.map_or(disk, |draft| draft.text());
        let at = fight.targets.run_fight(fight.source?)?;
        let files = Files {
            targets: &fight.targets,
            runs: &fight.runs,
            read: [None; 2],
        };
        let body = crate::sessions::body_of(&text);
        let links = super::carry::fights(&text, session, self.relative_file(&note.path));
        let rows = read(links, body, session, book, before, files);
        Some((rows, at))
    }

    pub fn first_free_at_start(
        &mut self,
        book: &mut Book,
        session: Option<Uuid>,
        fight: &RoadFight,
    ) -> Option<crate::encounter_run::PlanPlace> {
        let session = session?;
        if fight.runs.open()?.plan.is_some()
            || !book.read_if_changed()
            || book.unreadable().is_some()
        {
            return None;
        }
        let (rows, at) = self.fight_plan(Some(session), fight, book, None)?;
        rows.first_free(at, session)
    }

    pub fn road_mark(
        &mut self,
        session: Option<Uuid>,
        fight: &RoadFight,
        book: &Book,
        before: Option<Uuid>,
    ) -> Option<checks::RoadMark> {
        let (rows, at) = self.fight_plan(session, fight, book, before)?;
        let place = fight.runs.open().and_then(|run| rows.local(run));
        rows.fight_line(Some(at), place)?.mark.clone()
    }

    /// Where a fight that starts now is played, from the files as they are now. `None` for a
    /// fight with no mark.
    pub fn road_at_begin(
        &mut self,
        book: &mut Book,
        session: Option<Uuid>,
        fight: &RoadFight,
    ) -> Option<Result<(checks::RoadMark, timeline::Within), String>> {
        let read = book.read_if_changed() && book.unreadable().is_none();
        let plan = self.fight_plan(session, fight, book, None);
        // Carry over can give the open setup a new line in this session.
        let selected = fight.runs.open().and_then(|run| {
            plan.as_ref()
                .and_then(|(rows, _)| rows.local(run))
                .or(run.plan.as_ref())
        });
        if selected.is_some_and(|place| !place.has_line() || Some(place.session) != session) {
            return None;
        }
        if let Some((rows, at)) = &plan
            && rows.hidden_days.contains(at)
            && let Some(why) = rows.fight_problem()
        {
            return Some(Err(format!("Splat cannot use the travel check. {why}")));
        }
        let line = plan
            .as_ref()
            .and_then(|(rows, at)| rows.fight_line(Some(*at), selected));
        let Some(line) = line else {
            selected?;
            let mut why = String::from("Splat cannot find the chosen plan line.");
            if read && !book.shape().of_session(session).is_empty() {
                why.push_str(" This fight follows the last event.");
            }
            return Some(Err(why));
        };
        let mark = line.mark.clone()?;
        if !read {
            return Some(Err("Splat cannot read its travel check now.".into()));
        }
        let placed = mark.place(book, session);
        Some(placed.map(|within| (mark, within)).map_err(str::to_owned))
    }

    /// After the save of a fight placed at `mark`: the reason when its check is not there any
    /// more, and then the fight follows the session's last event.
    pub fn confirm_road(
        &mut self,
        book: &mut Book,
        session: Option<Uuid>,
        run: Uuid,
        fight: &RoadFight,
        mark: &checks::RoadMark,
    ) -> Option<&'static str> {
        book.save();
        let read = self.road_mark(session, fight, book, Some(run));
        let why = match read {
            Some(read) if read == *mark => mark.place(book, session).err(),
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
    /// or not. A second press on the same result adds no second line.
    pub fn plan_check(
        &mut self,
        book: &Book,
        journey: &str,
        chosen: &checks::Planned,
        files: Files<'_>,
        tables: &splat_campaign::loot::Tables,
    ) -> Result<(), String> {
        let gone = "Plan line not added. This journey’s session note is gone.";
        let index = book.position(journey).ok_or(gone)?;
        let event = &book.events()[index];
        let note = event.session.ok_or(gone)?;
        let path = self.gv_note_of(note).ok_or(gone)?.path.clone();
        let file = self.relative_file(&path);
        let same = book
            .file_unchanged()
            .map_err(|why| format!("Plan line not added. {why}"))?;
        let current = same
            && !book.conflict()
            && event.session == chosen.session
            && event.checks.contains(&chosen.check);
        let Some(mark) = checks::RoadMark::new(journey, &chosen.check).filter(|_| current) else {
            return Err("Plan line not added. Check the journey in Timeline.md first.".into());
        };
        let source = mark.plan_source(book, index, tables);
        let name = chosen.target();
        let link = match &chosen.picked {
            None => format!("[[{name}]]"),
            Some(pick) => {
                let link = plan_link_to(files.targets, pick.group, &pick.file)
                    .map_err(|why| format!("Plan line not added. {why}"))?;
                if !files.targets.matches_path(&chosen.name, name) {
                    return Err(format!(
                        "Plan line not added. {name} no longer matches “{}”.",
                        chosen.name
                    ));
                }
                link
            }
        };
        let line = format!("- {link} {}", mark.comment());
        let mut said = String::new();
        let mut there = false;
        let written = self.with_note(note, |draft| {
            draft.change(note, false, |head, body| {
                let links = super::carry::fights(head, note, &file);
                let rows = read(links, body, note, book, None, files);
                there = rows.plans(name, Some(&mark)).ok_or_else(|| {
                    rows.fight_problem()
                        .map(|why| ActFault::Why(why.to_owned()))
                        .unwrap_or(ActFault::LineChanged)
                })?;
                if there {
                    return Err(ActFault::LineChanged);
                }
                said = said_of_plan(body, format!("{source} · Added “{name}” to the plan."));
                Ok((head.to_owned(), plan_first(body, &line, &rows)?))
            })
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
            format!("Undo add {name} · {source}"),
            crate::design::acts::Redo::NoWords,
            move |sessions| sessions.swap_note(&mut undo),
        );
        self.acts.owned_by(note);
        Ok(())
    }

    /// An act on the checks of a journey, from its row in the plan.
    pub fn travel_act(&mut self, book: &mut Book, id: &str, act: checks::Act, plan: &Plan<'_>) {
        self.scenes.reveal = Some(Reveal::Row(id.to_owned()));
        let done = match &act {
            checks::Act::Plan(chosen) => {
                self.plan_check(book, id, chosen, plan.files(), plan.tables)
            }
            _ => checks::apply(book, id, &act, plan.tables).map(drop),
        };
        if act == checks::Act::Start {
            self.scenes.open = Some(id.to_owned());
            let empty = |at: usize| book.events()[at].duration.trim().is_empty();
            self.travel.focus_length = book.position(id).is_some_and(empty);
        }
        if !self.travel.checks(id).accepted(&act, done) {
            // The field and its warning must stay together, even far below the row heading.
            if matches!(act, checks::Act::Roll(_)) {
                self.scenes.reveal = None;
            }
        } else if let checks::Act::Plan(chosen) = act
            && let Some(mark) = checks::RoadMark::new(id, &chosen.check)
        {
            self.scenes.reveal = Some(Reveal::Check(chosen.target().to_owned(), mark));
        }
    }
}
