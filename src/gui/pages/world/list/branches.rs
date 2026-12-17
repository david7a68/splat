//! The Places tree stays in preorder. A fold changes visibility over one contiguous
//! interval, without copying the rows or moving the ID of a note below that interval.
use super::{Flat, kit};
use crate::world::page::WorldPage;
use gpui::ListState;
use std::ops::Range;

/// How many rows are visible in this interval through its children, and how many
/// folded ancestors hide the entire interval. An inner fold survives an outer one.
#[derive(Clone, Copy, Default)]
struct Count {
    visible: usize,
    hidden_by: usize,
}

impl Count {
    fn shown(self) -> usize {
        if self.hidden_by == 0 { self.visible } else { 0 }
    }
}

#[derive(Clone, Default)]
struct Branch {
    end: usize,
    closed: bool,
}

/// Cached translations for quiet frames. One fold invalidates them all in one step.
#[derive(Clone, Copy, Default)]
struct Translation {
    revision: usize,
    row: usize,
}

#[derive(Clone)]
pub(super) struct Branches {
    /// The first row after each branch, in the unfolded list.
    branches: Vec<Branch>,
    /// Places and No place, when there are headings.
    headings: Vec<usize>,
    /// Segment tree. Root at 1, children at 2i and 2i + 1, leaves at base + row.
    counts: Vec<Count>,
    base: usize,
    revision: usize,
    source: Vec<Translation>,
    visible: Vec<Translation>,
    #[cfg(test)]
    visited: usize,
}

impl Branches {
    pub(super) fn new(rows: &[Flat], page: &WorldPage) -> Self {
        let n = rows.len();
        let base = n.next_power_of_two();
        let mut counts = vec![Count::default(); 2 * base];
        for leaf in &mut counts[base..base + n] {
            leaf.visible = 1;
        }
        for i in (1..base).rev() {
            counts[i].visible = counts[2 * i].visible + counts[2 * i + 1].visible;
        }
        let mut tree = Self {
            branches: vec![Branch::default(); n],
            headings: Vec::new(),
            counts,
            base,
            revision: 1,
            source: vec![Translation::default(); n],
            visible: vec![Translation::default(); n],
            #[cfg(test)]
            visited: 0,
        };
        let mut stack = Vec::<(usize, usize)>::new();
        for (at, row) in rows.iter().enumerate().rev() {
            let closed = match row {
                Flat::Note(note) => {
                    let mut end = at + 1;
                    while let Some(&(depth, child_end)) = stack.last()
                        && depth > note.depth
                    {
                        end = child_end;
                        stack.pop();
                    }
                    stack.push((note.depth, end));
                    tree.branches[at].end = end;
                    !page.place_open(note.id)
                }
                Flat::Heading { open, count, .. } => {
                    stack.clear();
                    tree.headings.push(at);
                    tree.branches[at].end = at + 1 + count;
                    *open == Some(false)
                }
                _ => {
                    stack.clear();
                    continue;
                }
            };
            if closed {
                tree.set_open(at, false);
            }
        }
        tree
    }

    pub(super) fn len(&self) -> usize {
        self.counts[1].shown()
    }

    /// Translate a visible row to the row of its data and ID.
    pub(super) fn source(&mut self, row: usize) -> Option<usize> {
        if row >= self.len() {
            return None;
        }
        if self.len() == self.branches.len() {
            return Some(row);
        }
        if self.source[row].revision == self.revision {
            return Some(self.source[row].row);
        }
        let mut offset = row;
        let mut node = 1;
        while node < self.base {
            node *= 2;
            let left = self.counts[node].shown();
            if offset >= left {
                offset -= left;
                node += 1;
            }
        }
        let at = node - self.base;
        self.remember(at, row);
        Some(at)
    }

    /// Translate a data row to its visible row, or None under any closed ancestor.
    pub(super) fn visible(&mut self, at: usize) -> Option<usize> {
        if self.len() == self.branches.len() {
            return Some(at);
        }
        if self.visible[at].revision == self.revision {
            return (self.visible[at].row != usize::MAX).then_some(self.visible[at].row);
        }
        let mut node = self.base + at;
        let mut row = 0;
        while node != 0 {
            if self.counts[node].hidden_by > 0 {
                self.visible[at] = Translation {
                    revision: self.revision,
                    row: usize::MAX,
                };
                return None;
            }
            if node % 2 == 1 && node > 1 {
                row += self.counts[node - 1].shown();
            }
            node /= 2;
        }
        self.remember(at, row);
        Some(row)
    }

    fn remember(&mut self, at: usize, row: usize) {
        self.source[row] = Translation {
            revision: self.revision,
            row: at,
        };
        self.visible[at] = Translation {
            revision: self.revision,
            row,
        };
    }

    fn change(&mut self, node: usize, span: Range<usize>, target: &Range<usize>, open: bool) {
        #[cfg(test)]
        {
            self.visited += 1;
        }
        if target.start <= span.start && span.end <= target.end {
            if open {
                self.counts[node].hidden_by -= 1;
            } else {
                self.counts[node].hidden_by += 1;
            }
            return;
        }
        let mid = span.start.midpoint(span.end);
        if target.start < mid {
            self.change(2 * node, span.start..mid, target, open);
        }
        if target.end > mid {
            self.change(2 * node + 1, mid..span.end, target, open);
        }
        self.counts[node].visible =
            self.counts[2 * node].shown() + self.counts[2 * node + 1].shown();
    }

    /// Only the affected descendants enter or leave GPUI's measured list.
    fn set_open(&mut self, at: usize, open: bool) -> Option<(Range<usize>, usize)> {
        let branch = &mut self.branches[at];
        if branch.closed != open || branch.end <= at + 1 {
            return None;
        }
        branch.closed = !open;
        let children = at + 1..branch.end;
        let old = self.len();
        self.change(1, 0..self.base, &children, open);
        let new = self.len();
        if old == new {
            return None;
        }
        self.revision += 1;
        let start = self.visible(at)? + 1;
        Some((
            start..start + old.saturating_sub(new),
            new.saturating_sub(old),
        ))
    }

    pub(super) fn update(
        &mut self,
        rows: &super::Rows,
        page: &WorldPage,
        changes: Vec<uuid::Uuid>,
        state: &ListState,
        places: &mut kit::ListPlaces,
        key: &kit::PlaceKey,
    ) {
        let mut apply = |tree: &mut Self, at, open| {
            if let Some((removed, inserted)) = tree.set_open(at, open) {
                places.splice(key, state, removed, inserted);
            }
        };
        for id in changes {
            if let Some(at) = kit::RowIds::row_of(&rows.ids, &id.to_string()) {
                apply(self, at, page.place_open(id));
            }
        }
        for i in 0..self.headings.len() {
            let at = self.headings[i];
            if let Flat::Heading { key, .. } = &rows.all[at] {
                apply(self, at, !page.folded(key));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::pages::world::list::{ListRow, ListRowData};
    use std::rc::Rc;

    #[test]
    fn a_large_nested_branch_keeps_inner_folds_and_skips_unrelated_rows() {
        let note = |depth| {
            Flat::Note(Rc::new(ListRowData::new(
                ListRow {
                    id: uuid::Uuid::nil(),
                    position: 0,
                    name: String::new(),
                    detail: String::new(),
                    depth,
                    path: String::new(),
                    kept: String::new(),
                    narrow: None,
                },
                &Rc::default(),
            )))
        };
        // Two children of the same town. The first has many descendants.
        let mut rows = vec![note(0), note(1)];
        rows.resize(19_998, note(2));
        rows.extend([note(1), note(0)]);
        let mut tree = Branches::new(&rows, &WorldPage::with_world_notes(&Default::default()));
        assert_eq!(tree.set_open(1, false), Some((2..19_998, 0)));
        assert!(
            (1..=60).contains(&tree.visited),
            "at most four segments per level, saw {}",
            tree.visited
        );
        assert_eq!(tree.source(2), Some(19_998));
        assert_eq!(tree.visible(19_998), Some(2));
        assert_eq!(tree.visible(14_000), None);
        assert_eq!(tree.set_open(0, false), Some((1..3, 0)));
        assert_eq!(tree.visible(19_998), None);
        assert_eq!(tree.source(1), Some(19_999));
        assert_eq!(tree.set_open(0, true), Some((1..1, 2)));
        assert_eq!(tree.visible(14_000), None);
        assert_eq!(tree.source(2), Some(19_998));
        // A reveal can open the inner branch while its parent is still folded.
        assert_eq!(tree.set_open(0, false), Some((1..3, 0)));
        assert_eq!(tree.set_open(1, true), None);
        assert_eq!(tree.len(), 2);
        assert_eq!(tree.set_open(0, true), Some((1..1, 19_998)));
        assert_eq!(tree.len(), 20_000);
        assert_eq!(tree.visible(14_000), Some(14_000));
    }
}
