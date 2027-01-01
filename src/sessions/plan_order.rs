//! The order of the plan's rows: keys, the menu and a drag move a row through one function. An
//! event moves in the Timeline's order. An item of the note moves whole, with the lines nested
//! under it, and no other byte changes.
use super::{
    Sessions,
    plan::{Reveal, Rows},
};
use crate::{sessions::ActFault, timeline::Book};
use std::{collections::HashMap, fmt, ops::Range, rc::Rc};
use uuid::Uuid;

/// A row that can move: an event, or an item by its words and how many equal items come before.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RowId {
    Event(String),
    Item { words: String, nth: usize },
}

impl RowId {
    /// A note item can show several links. They move together.
    pub fn key(&self, link: usize) -> String {
        match self {
            Self::Event(id) => id.clone(),
            Self::Item { .. } => format!("{self}-{link}"),
        }
    }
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

    /// `body` without the line of the item. Lines nested under it stay. `None` when it changed.
    pub(super) fn taken_out(&self, body: &str) -> Option<String> {
        let mut lines: Vec<&str> = body.split('\n').collect();
        let there = self.at < lines.len() && Self::read(&lines, self.at) == *self;
        there.then(|| {
            lines.remove(self.at);
            lines.join("\n")
        })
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

/// The text after a list marker at the start of the line. Nested lines belong to their parent.
pub(super) fn item_words(line: &str) -> Option<&str> {
    if let Some(words) = splat::content::written::bullet(line) {
        return Some(words);
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let rest = (digits > 0).then_some(&line[digits..])?;
    rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") "))
}

/// The lines of the list item at `at`. `None` when its end is not sure: a nested item moves with
/// its parent, and text straight after an item can go on with it.
pub(super) fn item_span(lines: &[&str], at: usize) -> Option<Range<usize>> {
    item_words(lines.get(at)?)?;
    let end = crate::sessions::item_end(lines, at);
    let ends =
        |next: &&str| next.trim().is_empty() || item_words(next).is_some() || next.starts_with('#');
    lines.get(end).is_none_or(ends).then_some(at..end)
}

/// `body` with its plan items in `order`: each place takes the lines of the item that now stands
/// there. `None` when an item is not where it was read, or two of them overlap.
fn reorder(body: &str, items: &[&Item], order: &[usize]) -> Option<String> {
    let changes = items
        .iter()
        .zip(order)
        .filter(|(item, to)| item.at != items[**to].at)
        .map(|(item, &to)| (item.at, item.text.as_str(), items[to].text.as_str()));
    splat_content_ui::file_act::reorder_blocks(body, changes)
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
        (from, to, link): (usize, usize, usize),
    ) {
        let Some(session) = self.selected else { return };
        let moved = match &ids[from] {
            RowId::Event(_) => place_event(book, session, ids, (from, to)).map_err(str::to_owned),
            RowId::Item { .. } => self.move_item(session, rows, name, (&ids[from], &ids[to], link)),
        };
        match moved {
            Ok(row) => self.scenes.reveal = Some(Reveal::Focus(row.key(link))),
            Err(why) => self.acts.refuse(format!("“{name}” was not moved. {why}")),
        }
    }

    fn move_item(
        &mut self,
        session: Uuid,
        rows: &Rc<Rows>,
        name: &str,
        (row, onto, link): (&RowId, &RowId, usize),
    ) -> Result<RowId, String> {
        let items = rows.list.iter();
        let mut items: Vec<_> = items
            .filter(|row| row.moves)
            .map(|row| (&row.id, &row.item))
            .collect();
        items.dedup_by_key(|(_, item)| item.at);
        let place = |id| items.iter().position(|(other, _)| *other == id);
        let (from, to) = place(row).zip(place(onto)).ok_or(CHANGED)?;
        let mut order: Vec<usize> = (0..items.len()).collect();
        let moved = order.remove(from);
        order.insert(to, moved);
        let items: Vec<_> = items.into_iter().map(|(_, item)| item).collect();
        let mut step = self
            .write_note(session, |body| {
                reorder(body, &items, &order).ok_or(ActFault::LineChanged)
            })
            .map_err(|fault| fault.words().to_owned())?;
        let mut seen = HashMap::new();
        let ids = order[..=to].iter().map(|at| items[*at].id(&mut seen));
        let now = ids.last().ok_or(CHANGED)?;
        let way = if to < from { "up" } else { "down" };
        let (mut focus, mut next) = (row.key(link), now.key(link));
        self.left().remove(&session.to_string());
        self.acts.swap(
            session,
            format!("Moved “{name}” {way}."),
            format!("Undo move {name}"),
            crate::design::acts::Redo::NoWords,
            move |sessions| {
                sessions.swap_note(&mut step)?;
                if sessions.selected == Some(session) {
                    sessions.scenes.reveal = Some(Reveal::Focus(focus.clone()));
                }
                std::mem::swap(&mut focus, &mut next);
                Ok(())
            },
        );
        self.acts.owned_by(session);
        Ok(now)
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
    book.read_if_changed();
    if let Some(why) = book.add_blocked() {
        return Err(why);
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
        // The tag is part of the preceding item, including on the forward move.
        let tag = body.replace(mill, &format!("{mill}#urgent\n"));
        assert_eq!(reorder(&tag, &plan, &[2, 0, 1]), None);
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
