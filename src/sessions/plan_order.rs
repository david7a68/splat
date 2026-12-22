//! The order of the plan's rows: keys, the menu and a drag move a row through one function. An
//! event moves in the Timeline's order. An item of the note moves whole, with the lines nested
//! under it, and no other byte changes.
use super::{
    Sessions, files,
    plan::{Row, Rows},
};
use crate::timeline::Book;
use std::{collections::HashMap, ops::Range, rc::Rc};
use uuid::Uuid;

/// A row that can move: an event, or an item by its line and how many equal lines come before.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RowId {
    Event(String),
    Item { line: String, nth: usize },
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

/// Give each row of an item that can move its id. The rows of one item share it.
pub(super) fn identify(list: &mut [Row], lines: &[&str]) {
    let mut seen = HashMap::<&str, usize>::new();
    let mut last: Option<(usize, RowId)> = None;
    for row in list {
        let Some(at) = row.at.filter(|at| item_span(lines, *at).is_some()) else {
            continue;
        };
        if last.as_ref().is_none_or(|(line, _)| *line != at) {
            let nth = seen.entry(lines[at]).or_default();
            let line = lines[at].to_owned();
            last = Some((at, RowId::Item { line, nth: *nth }));
            *nth += 1;
        }
        row.id = last.as_ref().map(|(_, id)| id.clone());
    }
}

/// `body` with its plan items in `order`: each place takes the lines of the item that now stands
/// there. `None` when an item is not where it was read, or two of them overlap.
pub(super) fn reorder(body: &str, items: &[(usize, String)], order: &[usize]) -> Option<String> {
    let lines: Vec<&str> = body.split('\n').collect();
    let span = |(at, line): &(usize, String)| {
        let there = lines.get(*at) == Some(&line.as_str());
        there.then(|| item_span(&lines, *at)).flatten()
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

impl Sessions {
    /// Move `row` to the place of `onto`, a row of the same kind. The keyboard follows it.
    pub fn move_row(
        &mut self,
        book: &mut Book,
        rows: &Rc<Rows>,
        name: &str,
        row: &RowId,
        onto: &RowId,
    ) {
        let Some(session) = self.selected else { return };
        let moved = match (row, onto) {
            (RowId::Event(id), RowId::Event(target)) => {
                place_event(book, session, id, target).map(|()| row.clone())
            }
            _ => self.move_item(session, rows, name, row, onto),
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
        row: &RowId,
        onto: &RowId,
    ) -> Result<RowId, &'static str> {
        let mut items: Vec<(usize, &RowId)> = Vec::new();
        for (at, id) in rows
            .list
            .iter()
            .filter_map(|row| row.at.zip(row.id.as_ref()))
        {
            if items.last().is_none_or(|(last, _)| *last != at) {
                items.push((at, id));
            }
        }
        let place = |id| items.iter().position(|(_, other)| *other == id);
        let (from, to) = place(row).zip(place(onto)).ok_or("The plan changed.")?;
        let mut order: Vec<usize> = (0..items.len()).collect();
        let item = order.remove(from);
        order.insert(to, item);
        let line = |id: &RowId| match id {
            RowId::Item { line, .. } => line.clone(),
            RowId::Event(id) => id.clone(),
        };
        let lines: Vec<_> = items.iter().map(|(at, id)| (*at, line(id))).collect();
        let wrote = self
            .write_note(session, |body| reorder(body, &lines, &order))
            .map_err(|fault| fault.words())?;
        let same = |at: &&usize| lines[**at].1 == lines[from].1;
        let nth = order[..to].iter().filter(same).count();
        let way = if to < from { "up" } else { "down" };
        let (key, before) = (session.to_string(), row.clone());
        self.keep_left(&key, files::Left::Act(wrote));
        self.acts.done(
            session,
            format!("Moved “{name}” {way}."),
            format!("Undo move {name}"),
            move |sessions| {
                sessions.undo_left(&key)?;
                sessions.plan_row_focus = Some(before.clone());
                Ok(())
            },
        );
        Ok(RowId::Item {
            line: line(row),
            nth,
        })
    }

    /// The row that a move or its Undo moved, once: it takes the keyboard.
    pub fn gv_take_plan_row_focus(&mut self) -> Option<RowId> {
        self.plan_row_focus.take()
    }
}

/// Move the event `id` to the place of `target`: straight before it when it comes from below,
/// else straight after it.
fn place_event(book: &mut Book, session: Uuid, id: &str, target: &str) -> Result<(), &'static str> {
    if !book.read_if_changed() || book.unreadable().is_some() {
        return Err("Check the timeline file first. Nothing moved.");
    }
    let at = |id| {
        let at = book.position(id)?;
        book.events()[at].is_in(Some(session)).then_some(at)
    };
    let (from, to) = at(id)
        .zip(at(target))
        .ok_or("The plan changed. Nothing moved.")?;
    let after = match from < to {
        true => Some(target.to_owned()),
        false => to.checked_sub(1).map(|at| book.events()[at].id.clone()),
    };
    book.place(id, after.as_deref())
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
    }
}
