//! The plan's order: a plan row moves up, down, or to another row's place, by keys, its menu or a
//! drag, through one function (`Sessions::move_plan_row`). The plan has two parts, and a row moves
//! only within its own:
//!
//! - The session's events move in the Timeline's story order (`Book::place_after`).
//! - The note's plan items (a scene, or an item that plans fights) move among the plan's items. An
//!   item is its whole Markdown list item: its line and every line nested under it (`item_span`).
//!   A move puts the items in their new order and changes no other byte (`reorder`), through the
//!   guarded note write (`Draft::apply`).
//!
//! Each move keeps its result with `Undo move` (`kept::MovedRow`): the record of its write, not a
//! second move. A note's Undo puts back the bytes from before, only while the file holds the
//! bytes the move wrote (`NoteUndo`); an event's Undo puts back the story order from before, only
//! while the order is still the one the move left (`Book::reorder_back`). Else it keeps the file,
//! says why and stays. A later move that writes the same file ends the older moves' Undo for
//! that file, because it could no longer work.
use super::{Sessions, kept};
use crate::{
    design::{self, Tone},
    sessions::{ActFault, Apply, NoteUndo},
    timeline::{self, Book},
};
use std::{collections::HashSet, ops::Range, rc::Rc};

/// A plan row that can move, as the view lists it: an event by its id, or a note's plan item by
/// its line's number and the whole line, as the note held them when the plan was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mover {
    Event(String),
    Item { at: usize, line: String },
}

/// A movable row's identity, which two rows never share: an event's id; an item's line, with
/// how many items of the same line come before it in the plan. The focus handle and the `Undo
/// move` owner use it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RowId {
    Event(String),
    Item { line: String, nth: usize },
}

/// One part of the plan's order, as the view read it: the session's events, or the note's
/// plan items (each line's number and the whole line).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Part {
    Events(Rc<[String]>),
    Items(Rc<[(usize, String)]>),
}

impl Part {
    fn len(&self) -> usize {
        match self {
            Self::Events(ids) => ids.len(),
            Self::Items(items) => items.len(),
        }
    }

    /// The identity of the row at `index` when the part's rows stand in `order` (indexes into
    /// the part as read).
    fn id(&self, order: &[usize], index: usize) -> RowId {
        match self {
            Self::Events(ids) => RowId::Event(ids[order[index]].clone()),
            Self::Items(items) => {
                let line = &items[order[index]].1;
                let nth = order[..index]
                    .iter()
                    .filter(|&&other| items[other].1 == *line)
                    .count();
                RowId::Item {
                    line: line.clone(),
                    nth,
                }
            }
        }
    }
}

/// One move: a row of a part goes from its place to another place of that part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanMove {
    pub name: String,
    part: Part,
    from: usize,
    to: usize,
}

impl PlanMove {
    /// Whether the row goes up.
    pub fn up(&self) -> bool {
        self.to < self.from
    }

    /// The part's order after the move.
    fn order(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.part.len()).collect();
        let moved = order.remove(self.from);
        order.insert(self.to, moved);
        order
    }
}

/// What a row of the plan view offers for its order: its identity, its place in its part, and the
/// moves from there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowOrder {
    pub row: RowId,
    pub name: String,
    part: Part,
    index: usize,
}

impl RowOrder {
    /// Up (`Alt+Up`, `Move up`): `None` for the first row of its part.
    pub fn up(&self) -> Option<PlanMove> {
        self.index.checked_sub(1).map(|to| self.to(to))
    }

    /// Down (`Alt+Down`, `Move down`): `None` for the last row of its part.
    pub fn down(&self) -> Option<PlanMove> {
        (self.index + 1 < self.part.len()).then(|| self.to(self.index + 1))
    }

    /// A drop on `target`: the row takes the target's place, and the rows between step aside.
    /// `None` for a target of the other part, or the row itself.
    pub fn onto(&self, target: &RowOrder) -> Option<PlanMove> {
        self.lands_on(target).then(|| self.to(target.index))
    }

    /// Whether a drop of this row on `target` moves it: a row of the same part, as read.
    pub fn lands_on(&self, target: &RowOrder) -> bool {
        self.part == target.part && self.index != target.index
    }

    /// Whether a drop on `target` puts the row after it (it comes from above).
    pub fn lands_after(&self, target: &RowOrder) -> bool {
        self.index < target.index
    }

    fn to(&self, to: usize) -> PlanMove {
        PlanMove {
            name: self.name.clone(),
            part: self.part.clone(),
            from: self.index,
            to,
        }
    }
}

/// Each row's order in the plan view: the rows in the view's order, each with its `Mover`
/// (`None`: a row that does not move), as `RowOrder`s. Rows of one item (an item that plans two
/// fights) move as that item, together.
pub(super) fn orders(rows: &[Option<(Mover, String)>]) -> Vec<Option<RowOrder>> {
    let mut events: Vec<String> = Vec::new();
    let mut items: Vec<(usize, String)> = Vec::new();
    for (row, _) in rows.iter().flatten() {
        match row {
            Mover::Event(id) => events.push(id.clone()),
            Mover::Item { at, line } => {
                if items.last().is_none_or(|(last, _)| last != at) {
                    items.push((*at, line.clone()));
                }
            }
        }
    }
    let events = Part::Events(events.into());
    let items = Part::Items(items.into());
    let (event_count, item_count) = (events.len(), items.len());
    let as_read: Vec<usize> = (0..event_count.max(item_count)).collect();
    let (mut event_at, mut item_at) = (0, None::<(usize, usize)>);
    rows.iter()
        .map(|row| {
            let (row, name) = row.as_ref()?;
            let (part, index) = match row {
                Mover::Event(_) => {
                    event_at += 1;
                    (&events, event_at - 1)
                }
                Mover::Item { at, .. } => {
                    let index = match item_at {
                        Some((line, index)) if line == *at => index,
                        Some((_, index)) => index + 1,
                        None => 0,
                    };
                    item_at = Some((*at, index));
                    (&items, index)
                }
            };
            Some(RowOrder {
                row: part.id(&as_read, index),
                name: name.clone(),
                part: part.clone(),
                index,
            })
        })
        .collect()
}

/// Whether `line` starts a list item at the line's start: `- `, `* `, `+ `, `1. ` or `1) `.
fn is_item(line: &str) -> bool {
    if ["- ", "* ", "+ "].iter().any(|mark| line.starts_with(mark)) {
        return true;
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    digits > 0 && (line[digits..].starts_with(". ") || line[digits..].starts_with(") "))
}

/// The lines of the list item that starts on line `at`: its line, and every indented line below
/// it (nested items, continuation, with blank lines between them). `None` when Splat cannot
/// bound it: the line is not an item at the line's start (a nested item moves with its parent),
/// or the line straight after it is text that may continue it.
pub(super) fn item_span(lines: &[&str], at: usize) -> Option<Range<usize>> {
    if !is_item(lines.get(at)?) {
        return None;
    }
    let mut end = at + 1;
    for (number, line) in lines.iter().enumerate().skip(at + 1) {
        if line.trim().is_empty() {
            continue;
        }
        if !line.starts_with([' ', '\t']) {
            break;
        }
        end = number + 1;
    }
    match lines.get(end) {
        None => Some(at..end),
        Some(next) if next.trim().is_empty() || is_item(next) || next.starts_with('#') => {
            Some(at..end)
        }
        Some(_) => None,
    }
}

/// The plan items of `ats` (line numbers in `body`) that Splat can bound, and so can move.
pub(super) fn bounded_items(body: &str, ats: impl IntoIterator<Item = usize>) -> HashSet<usize> {
    let lines: Vec<&str> = body.split('\n').collect();
    ats.into_iter()
        .filter(|&at| item_span(&lines, at).is_some())
        .collect()
}

/// `body` with the plan items in `order` (indexes into `items`): each item's place keeps its
/// place, and takes the lines of the item that now stands there. Every byte outside the items
/// stays. `None` when the body no longer holds each item's line where the view read it, an item
/// cannot be bounded, or two items overlap.
pub(super) fn reorder(body: &str, items: &[(usize, String)], order: &[usize]) -> Option<String> {
    let lines: Vec<&str> = body.split('\n').collect();
    let spans = items
        .iter()
        .map(|(at, line)| {
            (lines.get(*at) == Some(&line.as_str()))
                .then(|| item_span(&lines, *at))
                .flatten()
        })
        .collect::<Option<Vec<_>>>()?;
    if spans.windows(2).any(|two| two[0].end > two[1].start) {
        return None;
    }
    let mut out: Vec<&str> = Vec::with_capacity(lines.len());
    let mut next = 0;
    for (place, span) in spans.iter().enumerate() {
        out.extend_from_slice(&lines[next..span.start]);
        out.extend_from_slice(&lines[spans[order[place]].clone()]);
        next = span.end;
    }
    out.extend_from_slice(&lines[next..]);
    Some(out.join("\n"))
}

/// What a move wrote, which its Undo puts back.
pub(super) enum Wrote {
    /// The note's write (`Draft::apply`): its bytes before and after.
    Note(NoteUndo),
    /// The Timeline's story order before and after the move.
    Story {
        before: Rc<[String]>,
        after: Rc<[String]>,
    },
}

impl Wrote {
    pub(super) fn is_story(&self) -> bool {
        matches!(self, Self::Story { .. })
    }
}

/// Why a move was refused, in its words.
enum Refused {
    /// The Timeline's own words (`Book::place_after`, `Book::reorder_back`).
    Timeline(&'static str),
    /// The note's write refused the act (`Draft::apply`, `NoteUndo::undo`).
    Note(ActFault),
    /// No note is open.
    Nothing,
}

impl Sessions {
    /// Move a plan row of the open session (`Alt+Up`, `Alt+Down`, the row's menu, a drop). The
    /// one function of every way: the row goes to its new place, its result is kept with `Undo
    /// move` (`kept::MovedRow`), and a refusal says why. The row keeps the keyboard.
    pub(super) fn move_plan_row(&mut self, book: &mut Book, plan_move: PlanMove) {
        let Some(session) = self.selected else {
            return;
        };
        let order = plan_move.order();
        let moved = plan_move.part.id(
            &(0..plan_move.part.len()).collect::<Vec<_>>(),
            plan_move.from,
        );
        let wrote = match &plan_move.part {
            Part::Events(ids) => {
                let id = &ids[plan_move.from];
                let target = &ids[plan_move.to];
                if book.unreadable.is_some() {
                    Err(Refused::Timeline(
                        "The timeline file must be repaired first. Nothing moved.",
                    ))
                } else {
                    let before = book.story_order();
                    place_event(book, id, target, plan_move.up())
                        .map(|()| Wrote::Story {
                            before,
                            after: book.story_order(),
                        })
                        .map_err(Refused::Timeline)
                }
            }
            Part::Items(items) => match &mut self.draft {
                None => Err(Refused::Nothing),
                Some(draft) => {
                    match draft.apply(session, Apply::Now, |body| reorder(body, items, &order)) {
                        // A move that waits in the draft is made: the note's own state says why
                        // it is not saved yet, and its Undo follows the save that writes it.
                        Ok(undo) | Err(ActFault::NotSaved(_, undo)) => Ok(Wrote::Note(undo)),
                        Err(fault) => Err(Refused::Note(fault)),
                    }
                }
            },
        };
        let wrote = match wrote {
            Ok(wrote) => wrote,
            Err(refused) => return self.say_not_moved(&moved, &plan_move.name, refused, false),
        };
        let now = plan_move.part.id(&order, plan_move.to);
        self.plan_row_focus = Some(now.clone());
        let root = self.page().root;
        // The older moves' Undo of the file this move wrote can no longer work: it ends.
        if wrote.is_story() {
            for ((of, _), moves) in &mut self.moved_rows {
                if *of == root {
                    moves.end_unreachable(|moved| !moved.wrote.is_story());
                }
            }
        } else if let Some(moves) = self.moved_rows.get_mut(&(root.clone(), session)) {
            moves.end_unreachable(|moved| moved.wrote.is_story());
        }
        self.moved_rows
            .entry((root.clone(), session))
            .or_default()
            .record(kept::MovedRow {
                row: kept::OfPlanRow {
                    root,
                    session,
                    row: now,
                },
                up: plan_move.up(),
                name: plan_move.name,
                before: moved,
                wrote,
            });
    }

    /// `Undo move` of the result its ticket names: the bytes (or the story order) from before the
    /// move go back, only while the file still holds what the move wrote. A refusal keeps the
    /// file and the result, and says why.
    pub(super) fn undo_plan_move(&mut self, book: &mut Book, ticket: design::results::Ticket) {
        let Some(session) = self.selected else {
            return;
        };
        let key = (self.page().root, session);
        let Some(moves) = self.moved_rows.get(&key) else {
            return;
        };
        let Some(moved) = moves.get_by(&ticket).map(|shown| shown.value()) else {
            return;
        };
        let (before, name) = (moved.before.clone(), moved.name.clone());
        let done = match &moved.wrote {
            Wrote::Note(undo) => match &mut self.draft {
                None => Err(Refused::Nothing),
                Some(draft) => match undo.undo(draft) {
                    // The words are back in the draft; only the save failed, which the note's
                    // own state says.
                    Ok(()) | Err(ActFault::NotSaved(..)) => Ok(()),
                    Err(fault) => Err(Refused::Note(fault)),
                },
            },
            Wrote::Story { before, after } => {
                if book.unreadable.is_some() {
                    Err(Refused::Timeline(
                        "The timeline file must be repaired first. Nothing moved.",
                    ))
                } else {
                    book.reorder_back(after, before).map_err(Refused::Timeline)
                }
            }
        };
        match done {
            Ok(()) => {
                // The entry read above: its Undo is done, so it leaves.
                if let Some(moves) = self.moved_rows.get_mut(&key)
                    && moves.undo_by(ticket, |_| Ok::<(), ()>(())).is_ok()
                {
                    self.plan_row_focus = Some(before);
                }
            }
            Err(why) => self.say_not_moved(&before, &name, why, true),
        }
    }

    /// The open draft was just saved: a move whose own save failed is written now, and its Undo
    /// is made from what this save's writer did (`NoteUndo::follow_save`). Call it at the save.
    pub(super) fn moves_follow_save(&mut self) {
        let (Some(draft), Some(session)) = (self.draft.as_ref(), self.selected) else {
            return;
        };
        if draft.unsaved() {
            return;
        }
        let key = (self.page().root, session);
        if let Some(moves) = self.moved_rows.get_mut(&key) {
            // The save the result rests on: each move keeps its result; one whose own save
            // failed takes the record of this save.
            moves.source_changed(|moved| {
                if let Wrote::Note(undo) = &mut moved.wrote
                    && !undo.written()
                {
                    undo.follow_save(draft);
                }
                true
            });
        }
    }

    /// A refused move or Undo move, in the plan's notice: what was not moved, and why.
    fn say_not_moved(&mut self, row: &RowId, name: &str, refused: Refused, undo: bool) {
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
                    RowId::Event(_) => design::results::Kind::Event,
                    RowId::Item { line, .. } if line.contains("[[") && !is_task(line) => {
                        design::results::Kind::PlanLine
                    }
                    RowId::Item { .. } => design::results::Kind::Scene,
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

    /// The moved rows' results of the open session, newest first, for the plan's footer: only
    /// that session's own store is read.
    pub(super) fn moved_lines<'f>(
        &self,
        frame: &'f design::outcome::PaneFrame,
        messages: &mut design::outcome::Messages<'f, super::SessionAct>,
        pressed: super::SessionAct,
    ) {
        use design::outcome::{Said, UndoStep, Verb};
        let Some(session) = self.selected else {
            return;
        };
        let root = self.page().root;
        let Some(moves) = self.moved_rows.get(&(root.clone(), session)) else {
            return;
        };
        for shown in moves.newest_first(&root) {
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

/// Move the event `id` to `target`'s place among the session's events: straight before it (up),
/// after the story's event before it, or straight after it (down).
fn place_event(book: &mut Book, id: &str, target: &str, up: bool) -> Result<(), &'static str> {
    let place = if up {
        let events = book.events();
        let Some(at) = events.iter().position(|event| event.id == target) else {
            return Err("That event is no longer in the timeline. Nothing moved.");
        };
        // The event before it in the story, the moved one left out.
        match events[..at].iter().rev().find(|event| event.id != id) {
            Some(event) => timeline::Place::After(event.id.clone()),
            None => timeline::Place::Start,
        }
    } else {
        timeline::Place::After(target.to_owned())
    };
    book.place_after(id, &place)
}

/// Whether a plan line is a task line (a scene's box).
fn is_task(line: &str) -> bool {
    let rest = line.trim_start();
    rest.starts_with("- [") || rest.starts_with("* [")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(items: &[(usize, &str)]) -> Vec<(usize, String)> {
        items
            .iter()
            .map(|(at, line)| (*at, (*line).to_owned()))
            .collect()
    }

    #[test]
    fn an_item_moves_whole_and_no_other_byte_changes() {
        // A nested bullet and an indented line belong to Gate; the blank line and the paragraph
        // between Ford and Mill stay where they are.
        let body = "## Plan\n\n- [ ] Gate\n  - the bridge is out\n    keep the toll\n- [[Ford fight]]\n\n- [ ] Mill\n\n## What happened\n- [ ] Gate\n";
        let plan = items(&[
            (2, "- [ ] Gate"),
            (5, "- [[Ford fight]]"),
            (7, "- [ ] Mill"),
        ]);
        // Gate down: it takes Ford's place with its nested lines.
        assert_eq!(
            reorder(body, &plan, &[1, 0, 2]).as_deref(),
            Some(
                "## Plan\n\n- [[Ford fight]]\n- [ ] Gate\n  - the bridge is out\n    keep the toll\n\n- [ ] Mill\n\n## What happened\n- [ ] Gate\n"
            ),
            "Gate moves with its nested lines, and no other byte changes"
        );
        // Mill to the top (a drop): the rows between step aside; the Log's Gate is not touched.
        assert_eq!(
            reorder(body, &plan, &[2, 0, 1]).unwrap(),
            "## Plan\n\n- [ ] Mill\n- [ ] Gate\n  - the bridge is out\n    keep the toll\n\n- [[Ford fight]]\n\n## What happened\n- [ ] Gate\n"
        );
        // A line that is not where the view read it: nothing moves.
        let moved = body.replacen("- [ ] Gate\n", "- [ ] Gate\n\n", 1);
        assert_eq!(reorder(&moved, &plan, &[1, 0, 2]), None);
        // An item that a following line may continue, and a nested item, cannot be bounded.
        let lines: Vec<&str> = "- [ ] Gate\nthe toll\n  - [ ] sub\n".split('\n').collect();
        assert_eq!(item_span(&lines, 0), None);
        assert_eq!(item_span(&lines, 2), None);
        assert_eq!(bounded_items(body, [2, 5, 7, 3]), HashSet::from([2, 5, 7]));
    }

    #[test]
    fn each_row_has_its_own_identity_and_moves_within_its_part() {
        let event = |id: &str| Some((Mover::Event(id.to_owned()), id.to_owned()));
        let item = |at: usize, line: &str, name: &str| {
            Some((
                Mover::Item {
                    at,
                    line: line.to_owned(),
                },
                name.to_owned(),
            ))
        };
        let rows = vec![
            event("rest"),
            event("road"),
            item(2, "- [ ] Rest", "Rest"),
            // Two fights on one item: one place.
            item(3, "- [[A]] [[B]]", "A"),
            item(3, "- [[A]] [[B]]", "B"),
            None,
            item(4, "- [ ] Rest", "Rest"),
        ];
        let orders = orders(&rows);
        let order = |at: usize| orders[at].as_ref().unwrap();
        assert!(order(0).up().is_none(), "the first event has no row above");
        assert!(
            order(2).up().is_none(),
            "the first item does not move into the events"
        );
        assert!(order(6).down().is_none(), "the last item has no row below");
        assert!(orders[5].is_none(), "a row that does not move has no order");
        // Two rows with one line are two rows.
        assert_eq!(
            (order(2).row.clone(), order(6).row.clone()),
            (
                RowId::Item {
                    line: "- [ ] Rest".into(),
                    nth: 0
                },
                RowId::Item {
                    line: "- [ ] Rest".into(),
                    nth: 1
                }
            ),
            "two rows with one line are two rows"
        );
        assert_eq!(order(3).row, order(4).row, "the rows of one item are one");
        // The second Rest up: past the fights' item; one Rest is still above it.
        let up = order(6).up().unwrap();
        assert_eq!((up.from, up.to, up.up()), (2, 1, true));
        assert_eq!(
            up.part.id(&up.order(), up.to),
            RowId::Item {
                line: "- [ ] Rest".into(),
                nth: 1
            }
        );
        let drop = order(6).onto(order(2)).unwrap();
        assert_eq!(drop.part.id(&drop.order(), drop.to), order(2).row);
        // A drop on the other part, or on itself, is no move.
        assert!(order(0).onto(order(2)).is_none());
        assert!(order(3).onto(order(4)).is_none());
        assert!(!order(1).lands_after(order(0)) && order(0).lands_after(order(1)));
    }
}
