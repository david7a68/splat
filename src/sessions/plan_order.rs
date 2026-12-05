//! The plan's order: a plan row moves up, down, or to another row's place, by keys, its menu or a
//! drag, through one function (`Sessions::move_plan_row`). An event moves in the Timeline's story
//! order (`Book::place_after`); a scene's or a planned fight's line moves among the note's lines
//! (`Draft::apply`, the guarded write). The view says where a row goes, beside a row it shows
//! (`Spot`), and where its Undo puts it back. Each move keeps its result with `Undo move`, owned
//! by the row it moved (`kept::MovedRow`): the Undo moves the row back beside the row it was next
//! to, so a later move of another row stays.
use super::{Sessions, kept};
use crate::{
    design::{self, Tone},
    sessions::{ActFault, Apply},
    timeline::{self, Book},
};
use uuid::Uuid;

/// A plan row that moves, as the view listed it: an event, by its id, or a line of the note's
/// plan (a scene, or a line that plans fights), by its number and its words.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum MoveRow {
    Event(String),
    Line { at: usize, line: String },
}

impl MoveRow {
    /// The row's identity, which a move does not change: an event's id, a line's words.
    pub fn id(&self) -> RowId {
        match self {
            Self::Event(id) => RowId::Event(id.clone()),
            Self::Line { line, .. } => RowId::Line(line.clone()),
        }
    }

    /// Whether `other` is in the same part of the plan: the events, or the note's lines.
    pub fn same_kind(&self, other: &Self) -> bool {
        matches!(
            (self, other),
            (Self::Event(_), Self::Event(_)) | (Self::Line { .. }, Self::Line { .. })
        )
    }
}

/// A plan row's identity (`MoveRow::id`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RowId {
    Event(String),
    Line(String),
}

/// Where a row goes: straight before or straight after another row of its part of the plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Spot {
    Before(MoveRow),
    After(MoveRow),
}

impl Spot {
    fn row(&self) -> &MoveRow {
        match self {
            Self::Before(row) | Self::After(row) => row,
        }
    }
}

/// One move, as the view gives it: the row, where it goes, where its Undo puts it back (beside
/// the row it is next to now), the row's words and which way it goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanMove {
    pub row: MoveRow,
    pub to: Spot,
    pub back: Spot,
    pub name: String,
    pub up: bool,
}

/// What a row of the plan view offers for its order: the row, and the rows it moves before (up)
/// and after (down). `None`: the first, or the last, of its part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowOrder {
    pub row: MoveRow,
    pub name: String,
    pub above: Option<MoveRow>,
    pub below: Option<MoveRow>,
}

impl RowOrder {
    /// Up (`Alt+Up`, `Move up`): before the row above, and back before the row below, else
    /// after the row above's place.
    pub fn up(&self) -> Option<PlanMove> {
        let above = self.above.clone()?;
        Some(self.to(Spot::Before(above), true))
    }

    /// Down (`Alt+Down`, `Move down`).
    pub fn down(&self) -> Option<PlanMove> {
        let below = self.below.clone()?;
        Some(self.to(Spot::After(below), false))
    }

    /// The move to `to` (a drop: before or after another row of its part), with its way back
    /// beside the row it is next to now.
    pub fn to(&self, to: Spot, up: bool) -> PlanMove {
        let back = match (&self.below, &self.above) {
            (Some(below), _) if below != to.row() => Spot::Before(below.clone()),
            (_, Some(above)) if above != to.row() => Spot::After(above.clone()),
            // Its only neighbour is the row it goes past: back on the other side of it.
            _ => match &to {
                Spot::Before(row) => Spot::After(row.clone()),
                Spot::After(row) => Spot::Before(row.clone()),
            },
        };
        PlanMove {
            row: self.row.clone(),
            to,
            back,
            name: self.name.clone(),
            up,
        }
    }
}

/// Each row's order in the plan view: the rows in the view's order, each with its `MoveRow`
/// (`None`: a row that does not move), as `RowOrder`s. Rows of one line (a line that plans two
/// fights) move as that line, together.
pub(super) fn orders(rows: &[Option<(MoveRow, String)>]) -> Vec<Option<RowOrder>> {
    // Each part's lines once, in order: a line shown by two rows is one place.
    let mut parts: [Vec<&MoveRow>; 2] = [Vec::new(), Vec::new()];
    for (row, _) in rows.iter().flatten() {
        let part = &mut parts[usize::from(matches!(row, MoveRow::Line { .. }))];
        if part.last() != Some(&row) {
            part.push(row);
        }
    }
    rows.iter()
        .map(|row| {
            let (row, name) = row.as_ref()?;
            let part = &parts[usize::from(matches!(row, MoveRow::Line { .. }))];
            let at = part.iter().position(|one| *one == row)?;
            Some(RowOrder {
                row: row.clone(),
                name: name.clone(),
                above: at.checked_sub(1).map(|above| part[above].clone()),
                below: part.get(at + 1).map(|&below| below.clone()),
            })
        })
        .collect()
}

/// `body` with the line `row` moved straight before (or `after`) the line `to`. Each line is
/// found by its words nearest its number, as a scene's act finds its line. `None`: either line is
/// gone, or they are one line.
pub(super) fn move_line(
    body: &str,
    row: (usize, &str),
    to: (usize, &str),
    after: bool,
) -> Option<String> {
    let mut lines: Vec<&str> = body.split('\n').collect();
    let nearest = |lines: &[&str], (at, words): (usize, &str)| {
        lines
            .iter()
            .enumerate()
            .filter(|(_, line)| **line == words)
            .min_by_key(|(index, _)| index.abs_diff(at))
            .map(|(index, _)| index)
    };
    let from = nearest(&lines, row)?;
    let target = nearest(&lines, to)?;
    if from == target {
        return None;
    }
    let moved = lines.remove(from);
    let target = if target > from { target - 1 } else { target };
    lines.insert(if after { target + 1 } else { target }, moved);
    Some(lines.join("\n"))
}

/// The number of the line `words` nearest `at` in `body`: where a moved line stands now.
fn line_number(body: &str, at: usize, words: &str) -> Option<usize> {
    body.split('\n')
        .enumerate()
        .filter(|(_, line)| *line == words)
        .min_by_key(|(index, _)| index.abs_diff(at))
        .map(|(index, _)| index)
}

/// Why a move was refused, in its words.
enum Refused {
    /// The Timeline's own words (`Book::place_after`).
    Timeline(&'static str),
    /// The note's write refused the act (`Draft::apply`).
    Note(ActFault),
    /// The row and its place are not in one part of the plan, or the note is not open.
    Nothing,
}

impl Sessions {
    /// Move a plan row of the open session (`Alt+Up`, `Alt+Down`, the row's menu, a drop). The
    /// one function of every way: the row goes to `to`, its result is kept with `Undo move`
    /// (`kept::MovedRow`), and a refusal says why. The row keeps the keyboard.
    pub(super) fn move_plan_row(&mut self, book: &mut Book, plan_move: PlanMove) {
        let Some(session) = self.selected else {
            return;
        };
        match self.place_plan_row(book, session, &plan_move.row, &plan_move.to) {
            Ok(now) => {
                self.plan_row_focus = Some(plan_move.row.id());
                self.moved_rows.record(kept::MovedRow {
                    row: kept::OfPlanRow {
                        root: self.page().root,
                        session,
                        row: plan_move.row.id(),
                    },
                    name: plan_move.name,
                    up: plan_move.up,
                    now,
                    back: plan_move.back,
                });
            }
            Err(refused) => self.say_not_moved(&plan_move.row, &plan_move.name, refused, false),
        }
    }

    /// `Undo move` of the result its ticket names: the row goes back beside the row it was next
    /// to, through the move's own function. A refusal keeps the result and says why.
    pub(super) fn undo_plan_move(&mut self, book: &mut Book, ticket: design::results::Ticket) {
        let Some(session) = self.selected else {
            return;
        };
        // The entry's row and place, read by the ticket; the entry leaves only when the move
        // back works, and keeps its line (and its ticket) when it is refused.
        let Some((now, back, name)) = self
            .moved_rows
            .get_by(&ticket)
            .map(|shown| shown.value())
            .filter(|moved| moved.row.session == session)
            .map(|moved| (moved.now.clone(), moved.back.clone(), moved.name.clone()))
        else {
            return;
        };
        match self.place_plan_row(book, session, &now, &back) {
            Ok(_) => {
                // The entry read above: its Undo is done, so it leaves.
                if self
                    .moved_rows
                    .undo_by(ticket, |_| Ok::<(), ()>(()))
                    .is_err()
                {
                    return;
                }
                self.plan_row_focus = Some(now.id());
            }
            Err(why) => self.say_not_moved(&now, &name, why, true),
        }
    }

    /// Put `row` at `to`; the row as it stands after (its new line number).
    fn place_plan_row(
        &mut self,
        book: &mut Book,
        session: Uuid,
        row: &MoveRow,
        to: &Spot,
    ) -> Result<MoveRow, Refused> {
        if !row.same_kind(to.row()) {
            return Err(Refused::Nothing);
        }
        match row {
            MoveRow::Event(id) => {
                if book.unreadable.is_some() {
                    return Err(Refused::Timeline(
                        "The timeline file must be repaired first. Nothing moved.",
                    ));
                }
                let place = match to {
                    Spot::After(MoveRow::Event(after)) => timeline::Place::After(after.clone()),
                    Spot::Before(MoveRow::Event(before)) => {
                        let events = book.events();
                        let Some(at) = events.iter().position(|event| event.id == *before) else {
                            return Err(Refused::Timeline(
                                "That event is no longer in the timeline. Nothing moved.",
                            ));
                        };
                        // The event before it in the story, the moved one left out.
                        match events[..at].iter().rev().find(|event| event.id != *id) {
                            Some(event) => timeline::Place::After(event.id.clone()),
                            None => timeline::Place::Start,
                        }
                    }
                    _ => return Err(Refused::Nothing),
                };
                book.place_after(id, &place).map_err(Refused::Timeline)?;
                Ok(row.clone())
            }
            MoveRow::Line { at, line } => {
                let (
                    MoveRow::Line {
                        at: to_at,
                        line: to_line,
                    },
                    after,
                ) = (to.row(), matches!(to, Spot::After(_)))
                else {
                    return Err(Refused::Nothing);
                };
                let Some(draft) = &mut self.draft else {
                    return Err(Refused::Nothing);
                };
                let result = draft.apply(session, Apply::Now, |body| {
                    move_line(body, (*at, line), (*to_at, to_line), after)
                });
                match result {
                    // A move that waits in the draft is made: the note's own state says why it
                    // is not saved yet.
                    Ok(_) | Err(ActFault::NotSaved(..)) => Ok(MoveRow::Line {
                        at: line_number(draft.body.as_str(), *to_at, line).unwrap_or(*at),
                        line: line.clone(),
                    }),
                    Err(fault) => Err(Refused::Note(fault)),
                }
            }
        }
    }

    /// A refused move or Undo move, in the plan's notice: what was not moved, and why.
    fn say_not_moved(&mut self, row: &MoveRow, name: &str, refused: Refused, undo: bool) {
        let session = self.selected;
        let words = match refused {
            Refused::Nothing => return,
            Refused::Timeline(why) => format!("“{name}” was not moved. {why}"),
            Refused::Note(fault) => {
                let within = self
                    .notes
                    .iter()
                    .find(|note| Some(note.id) == session)
                    .map(crate::sessions::Note::label)
                    .and_then(design::results::Name::new)
                    .unwrap_or(design::results::Name::fallback(
                        design::results::Fallback::ThatSession,
                    ));
                let kind = match row {
                    MoveRow::Event(_) => design::results::Kind::Event,
                    MoveRow::Line { line, .. } if line.contains("[[") && !is_task(line) => {
                        design::results::Kind::PlanLine
                    }
                    MoveRow::Line { .. } => design::results::Kind::Scene,
                };
                let what = design::results::Thing::new(
                    kind,
                    design::results::Name::new(name).unwrap_or(design::results::Name::fallback(
                        design::results::Fallback::ThisScene,
                    )),
                );
                let (cause, step) = kept::note_cause(&fault, undo);
                design::results::Refusal::new(
                    design::results::FailedAct::NotMoved { what, within },
                    cause,
                    design::results::Recovery::First(step),
                )
                .words()
                .as_str()
                .to_owned()
            }
        };
        self.say(Tone::Warning, words, session);
    }

    /// The moved rows' results of the open session, newest first, for the plan's footer.
    pub(super) fn moved_lines<'f>(
        &self,
        frame: &'f design::outcome::PaneFrame,
        messages: &mut design::outcome::Messages<'f, super::SessionAct>,
        pressed: super::SessionAct,
    ) {
        use design::outcome::{Said, UndoStep, Verb};
        let root = self.page().root;
        for shown in self.moved_rows.newest_first(&root) {
            if Some(shown.value().row.session) != self.selected {
                continue;
            }
            let pressed = pressed.clone();
            messages.kept(shown.outcome(frame, |moved| {
                let way = if moved.up { "up" } else { "down" };
                Said::new(crate::sentence!("Moved “{}” {}.", moved.name, way))
                    .undo(UndoStep::of(Verb::Move, moved.name.clone()).pressed_as(pressed))
                    .into()
            }));
        }
    }

    /// The row that keeps the keyboard after its move, once (`gv_plan_row_focus`).
    pub fn gv_take_plan_row_focus(&mut self) -> Option<RowId> {
        self.plan_row_focus.take()
    }
}

/// Whether a plan line is a task line (a scene's box).
fn is_task(line: &str) -> bool {
    let rest = line.trim_start();
    rest.starts_with("- [") || rest.starts_with("* [")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(at: usize, words: &str) -> MoveRow {
        MoveRow::Line {
            at,
            line: words.to_owned(),
        }
    }

    #[test]
    fn a_line_moves_before_or_after_another_and_back() {
        let body = "## Plan\n\n- [ ] Gate\n- [[Ford fight]]\n- [ ] Mill\n\n## What happened\n";
        // Up: Mill before the fight's line.
        let up = move_line(body, (4, "- [ ] Mill"), (3, "- [[Ford fight]]"), false).unwrap();
        assert_eq!(
            up,
            "## Plan\n\n- [ ] Gate\n- [ ] Mill\n- [[Ford fight]]\n\n## What happened\n"
        );
        // Down: Gate after Mill, two places on (a drop).
        let down = move_line(body, (2, "- [ ] Gate"), (4, "- [ ] Mill"), true).unwrap();
        assert_eq!(
            down,
            "## Plan\n\n- [[Ford fight]]\n- [ ] Mill\n- [ ] Gate\n\n## What happened\n"
        );
        // A line that is gone, or a move onto itself, changes nothing.
        assert_eq!(
            move_line(body, (4, "- [ ] Barn"), (3, "- [[Ford fight]]"), false),
            None
        );
        assert_eq!(
            move_line(body, (4, "- [ ] Mill"), (4, "- [ ] Mill"), true),
            None
        );
        // Of two lines with one set of words, the one nearest the row's number moves.
        let twice = "- [ ] Rest\n- [[Ford fight]]\n- [ ] Rest\n";
        assert_eq!(
            move_line(twice, (2, "- [ ] Rest"), (1, "- [[Ford fight]]"), false).unwrap(),
            "- [ ] Rest\n- [ ] Rest\n- [[Ford fight]]\n"
        );
    }

    #[test]
    fn each_row_moves_within_its_part_and_back_beside_its_neighbour() {
        let event = |id: &str| Some((MoveRow::Event(id.to_owned()), id.to_owned()));
        let rows = vec![
            event("rest"),
            event("road"),
            Some((line(2, "- [ ] Gate"), "Gate".to_owned())),
            // Two fights on one line: one place.
            Some((line(3, "- [[A]] [[B]]"), "A".to_owned())),
            Some((line(3, "- [[A]] [[B]]"), "B".to_owned())),
            None,
            Some((line(4, "- [ ] Mill"), "Mill".to_owned())),
        ];
        let orders = orders(&rows);
        let rest = orders[0].as_ref().unwrap();
        assert_eq!(rest.above, None, "the first event has no row above");
        assert_eq!(rest.below, Some(MoveRow::Event("road".to_owned())));
        let gate = orders[2].as_ref().unwrap();
        assert_eq!(
            gate.above, None,
            "the first line does not move into the events"
        );
        assert_eq!(
            orders[3].as_ref().unwrap().below,
            Some(line(4, "- [ ] Mill"))
        );
        assert_eq!(
            orders[4].as_ref().unwrap().above,
            Some(line(2, "- [ ] Gate"))
        );
        assert!(orders[5].is_none(), "a row that does not move has no order");
        let mill = orders[6].as_ref().unwrap();
        // Up past the fights' line: back after Gate, the row it was next to that stays put.
        let up = mill.up().unwrap();
        assert_eq!(up.to, Spot::Before(line(3, "- [[A]] [[B]]")));
        assert_eq!(up.back, Spot::After(line(3, "- [[A]] [[B]]")));
        // A drop two places up: back after the row it was below.
        let drop = mill.to(Spot::Before(line(2, "- [ ] Gate")), true);
        assert_eq!(drop.back, Spot::After(line(3, "- [[A]] [[B]]")));
        // Gate down: back before the line it went past, as it has no row above.
        let down = gate.down().unwrap();
        assert_eq!(down.back, Spot::Before(line(3, "- [[A]] [[B]]")));
    }
}
