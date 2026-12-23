//! The order of the plan's rows: keys, the menu and a drag move a row through one function. An
//! event moves in the Timeline's order. An item of the note moves whole, with the lines nested
//! under it, and no other byte changes.
use super::{Sessions, plan::Rows};
use crate::{sessions::ActFault, timeline::Book};
use std::{
    collections::{HashMap, HashSet},
    fmt,
    ops::Range,
    rc::Rc,
};
use uuid::Uuid;

/// A row that can move: an event, or an item by its words and how many equal items come before.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RowId {
    Event(String),
    Item { words: String, nth: usize },
}

impl fmt::Display for RowId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Event(id) => f.write_str(id),
            Self::Item { words, nth } => write!(f, "{words}-{nth}"),
        }
    }
}

/// A list item of the plan as it was read: its line and the lines nested under it.
#[derive(Clone, PartialEq, Eq)]
pub struct Item {
    pub(super) at: usize,
    text: String,
}

impl Item {
    pub(super) fn read(lines: &[&str], at: usize) -> Self {
        let text = lines[at..crate::sessions::item_end(lines, at)].join("\n");
        Self { at, text }
    }

    fn nested_lines(&self) -> usize {
        self.text.matches('\n').count()
    }

    /// Its lines in `lines`, if the note still has the same item at the same place.
    pub(super) fn stands_in(&self, lines: &[&str]) -> Option<Range<usize>> {
        let there = self.at < lines.len() && Self::read(lines, self.at) == *self;
        there.then(|| self.at..self.at + 1 + self.nested_lines())
    }

    /// Its words. A tick does not change them.
    fn words(&self) -> String {
        let mut words = self.text.clone();
        if crate::sessions::task_parts(&words).is_some_and(|(done, _)| done) {
            words.replace_range(3..4, " ");
        }
        words
    }

    /// The next id of an item with these words.
    pub(super) fn id(&self, seen: &mut HashMap<String, usize>) -> RowId {
        let words = self.words();
        let next = seen.entry(words.clone()).or_default();
        *next += 1;
        RowId::Item {
            words,
            nth: *next - 1,
        }
    }
}

/// Whether `line` starts a list item at the line's start: `- `, `* `, `+ `, `1. ` or `1) `.
fn is_item(line: &str) -> bool {
    if ["- ", "* ", "+ "].iter().any(|mark| line.starts_with(mark)) {
        return true;
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    digits > 0 && (line[digits..].starts_with(". ") || line[digits..].starts_with(") "))
}

/// The lines of the list item at `at`. `None` when its end is not sure: a nested item moves with
/// its parent, and text straight after an item can go on with it.
pub(super) fn item_span(lines: &[&str], at: usize) -> Option<Range<usize>> {
    if !is_item(lines.get(at)?) {
        return None;
    }
    let end = crate::sessions::item_end(lines, at);
    let ends = |next: &&str| next.trim().is_empty() || is_item(next) || next.starts_with('#');
    lines.get(end).is_none_or(ends).then_some(at..end)
}

/// `body` with its plan items in `order`: each place takes the lines of the item that now stands
/// there. `None` when an item is not where it was read, or two of them overlap.
fn reorder(body: &str, items: &[&Item], order: &[usize]) -> Option<String> {
    let lines: Vec<&str> = body.split('\n').collect();
    let span = |item: &&Item| {
        let there = item.stands_in(&lines)?;
        item_span(&lines, item.at).map(|_| there)
    };
    let spans = items.iter().map(span).collect::<Option<Vec<_>>>()?;
    if spans.windows(2).any(|two| two[0].end > two[1].start) {
        return None;
    }
    let mut out: Vec<&str> = Vec::with_capacity(lines.len());
    let mut next = 0;
    for (span, item) in spans.iter().zip(order) {
        out.extend_from_slice(&lines[next..span.start]);
        out.extend_from_slice(&lines[spans[*item].clone()]);
        next = span.end;
    }
    out.extend_from_slice(&lines[next..]);
    Some(out.join("\n"))
}

/// The row and the rows it crossed, in their current order. The row moves
/// from one end to the other. Rows elsewhere can change their order freely.
struct Move {
    rows: Vec<String>,
    between: Vec<String>,
    up: bool,
}

impl Move {
    fn gaps(body: &str, rows: &[&Item]) -> Vec<String> {
        let lines: Vec<_> = body.split('\n').collect();
        rows.windows(2)
            .map(|pair| {
                let start = pair[0].at + 1 + pair[0].nested_lines();
                lines[start..pair[1].at].join("\n")
            })
            .collect()
    }

    fn apply(&self, body: &str) -> Option<String> {
        let lines: Vec<_> = body.split('\n').collect();
        let wanted: HashSet<_> = self.rows.iter().collect();
        let entries = crate::sessions::plan_entries_in(&crate::sessions::headings(body));
        let rows: Vec<_> = entries
            .iter()
            .filter(|entry| is_item(lines[entry.at]))
            .map(|entry| Item::read(&lines, entry.at))
            .filter(|item| wanted.contains(&item.text))
            .collect();
        if rows.iter().map(|item| &item.text).ne(&self.rows) {
            return None;
        }
        let rows: Vec<_> = rows.iter().collect();
        if Self::gaps(body, &rows) != self.between {
            return None;
        }
        let mut order: Vec<_> = (0..rows.len()).collect();
        order.rotate_left(self.distance());
        reorder(body, &rows, &order)
    }

    fn distance(&self) -> usize {
        if self.up { self.rows.len() - 1 } else { 1 }
    }
}

impl Sessions {
    /// Move the row at `from` of `ids` to the place of the row at `to`. `ids` are the rows of one
    /// kind as they were drawn. The keyboard follows the row.
    pub fn move_row(
        &mut self,
        book: &mut Book,
        rows: &Rc<Rows>,
        name: &str,
        ids: &[RowId],
        (from, to): (usize, usize),
    ) {
        let Some(session) = self.selected else { return };
        let moved = match &ids[from] {
            RowId::Event(_) => place_event(book, session, ids, (from, to)).map_err(str::to_owned),
            RowId::Item { .. } => self.move_item(session, rows, name, (&ids[from], &ids[to])),
        };
        match moved {
            Ok(row) => self.plan_row_focus = Some(row),
            Err(why) => self.acts.refuse(format!("“{name}” was not moved. {why}")),
        }
    }

    fn move_item(
        &mut self,
        session: Uuid,
        rows: &Rc<Rows>,
        name: &str,
        (row, onto): (&RowId, &RowId),
    ) -> Result<RowId, String> {
        let items = rows.list.iter();
        let mut items: Vec<_> = items
            .filter_map(|row| Some((row.id.as_ref()?, &row.item)))
            .collect();
        items.dedup_by_key(|(_, item)| item.at);
        let place = |id| items.iter().position(|(other, _)| *other == id);
        let (from, to) = place(row).zip(place(onto)).ok_or(CHANGED)?;
        let mut order: Vec<usize> = (0..items.len()).collect();
        let moved = order.remove(from);
        order.insert(to, moved);
        let items: Vec<_> = items.into_iter().map(|(_, item)| item).collect();
        let crossed = from.min(to)..=from.max(to);
        let mut between = Vec::new();
        self.write_note(session, |body| {
            let text = reorder(body, &items, &order).ok_or(ActFault::LineChanged)?;
            between = Move::gaps(body, &items[crossed.clone()]);
            Ok(text)
        })
        .map_err(|fault| fault.words().to_owned())?;
        let mut step = Move {
            between,
            rows: order[crossed]
                .iter()
                .map(|i| items[*i].text.clone())
                .collect(),
            up: to > from,
        };
        let mut seen = HashMap::new();
        let ids = order[..=to].iter().map(|at| items[*at].id(&mut seen));
        let now = ids.last().ok_or(CHANGED)?;
        let way = if to < from { "up" } else { "down" };
        let changed = format!("The plan row for “{name}” or its neighbour changed.");
        let (mut focus, mut next) = (row.clone(), now.clone());
        self.left().remove(&session.to_string());
        self.acts.swap(
            session,
            format!("Moved “{name}” {way}."),
            format!("Undo move {name}"),
            move |sessions| {
                sessions
                    .write_note(session, |body| {
                        step.apply(body)
                            .ok_or_else(|| ActFault::Why(changed.clone()))
                    })
                    .map_err(|fault| fault.words().to_owned())?;
                let distance = step.distance();
                step.rows.rotate_left(distance);
                step.up = !step.up;
                if sessions.selected == Some(session) {
                    sessions.plan_row_focus = Some(focus.clone());
                }
                std::mem::swap(&mut focus, &mut next);
                Ok(())
            },
        );
        self.acts.owned_by(session);
        Ok(now)
    }

    /// The row that a move or its Undo moved, once: it takes the keyboard.
    pub fn gv_take_plan_row_focus(&mut self) -> Option<RowId> {
        self.plan_row_focus.take()
    }
}

const CHANGED: &str = "The plan changed. Look at its order again.";

/// Move the event at `from` straight past the one at `to`, while no other order came between.
fn place_event(
    book: &mut Book,
    session: Uuid,
    ids: &[RowId],
    (from, to): (usize, usize),
) -> Result<RowId, &'static str> {
    if !book.read_if_changed() || book.unreadable().is_some() {
        return Err("Check the timeline file first. Nothing moved.");
    }
    let shape = book.shape();
    let now = shape.of_session(Some(session)).iter();
    let now: Vec<_> = now
        .map(|at| RowId::Event(book.events()[*at].id.clone()))
        .collect();
    let drawn = &ids[from.min(to)..=from.max(to)];
    if !now.windows(drawn.len()).any(|now| now == drawn) {
        return Err(CHANGED);
    }
    let (id, target) = (ids[from].to_string(), ids[to].to_string());
    let after = match from < to {
        true => Some(target),
        false => {
            let before = book.position(&target).and_then(|at| at.checked_sub(1));
            before.map(|at| book.events()[at].id.clone())
        }
    };
    book.place(&id, after.as_deref())?;
    Ok(ids[from].clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_moves_whole_and_no_other_byte_changes() {
        let gate = "- [ ] Gate\n  - the bridge is out\n    keep the toll\n";
        let (ford, mill) = ("- [[Ford fight]]\n", "- [ ] Mill\n");
        let note = |[a, b, c]: [&str; 3]| {
            format!("## Plan\n\n{a}{b}\n{c}\n## What happened\n- [ ] Gate\n")
        };
        let body = note([gate, ford, mill]);
        let lines: Vec<&str> = body.split('\n').collect();
        let plan = [2, 5, 7].map(|at| Item::read(&lines, at));
        let plan: Vec<_> = plan.iter().collect();
        for (order, moved) in [
            ([1, 0, 2], [ford, gate, mill]),
            ([2, 0, 1], [mill, gate, ford]),
        ] {
            assert_eq!(reorder(&body, &plan, &order), Some(note(moved)));
        }
        // Another item stands where the view read one: nothing moves.
        let moved = body.replacen("[[Ford fight]]", "[[Keep]]", 1);
        assert_eq!(reorder(&moved, &plan, &[1, 0, 2]), None);
        // A line that came under an item goes with it only after a new look.
        let more = body.replacen(
            "    keep the toll\n",
            "    keep the toll\n  - by night\n",
            1,
        );
        assert_eq!(reorder(&more, &plan, &[1, 0, 2]), None);
        // An item that a following line may continue, and a nested item, cannot be bounded.
        let lines: Vec<&str> = "- [ ] Gate\nthe toll\n  - [ ] sub\n".split('\n').collect();
        assert_eq!(item_span(&lines, 0), None);
        assert_eq!(item_span(&lines, 2), None);
    }
}
