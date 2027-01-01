//! Result availability belongs to the tab. Keyboard confirmation follows
//! the actual subjects of a step, even after the result was dismissed.
use super::{SplatRoot, State, Tab, shown, text};
use crate::canvas::Affected;
use crate::design::{ResultOrder, acts::Choice};
use std::collections::HashSet;

pub(super) struct Subjects {
    board: String,
    items: Vec<Affected>,
}

impl State {
    pub(super) fn remember(&mut self, id: ResultOrder, board: String, items: Vec<Affected>) {
        // Replaced results still have a step. Follow the store's own history
        // limit, including refused and undone steps, without keeping files.
        let live: HashSet<_> = self.active.acts.undo_labels().map(|(id, _)| id).collect();
        self.subjects.retain(|id, _| live.contains(id));
        if !items.is_empty() {
            self.subjects.insert(id, Subjects { board, items });
        }
    }
}

fn in_view(tab: &Tab, item: &Affected) -> bool {
    match item {
        Affected::Card { id, frame, .. } => {
            let frame = tab.board.card(id).map_or(*frame, |card| card.frame());
            tab.view.frame_visible(frame)
        }
        Affected::Arrow { id, from, to, .. } => match tab.board.edge_index(id) {
            Some(at) => tab.view.arrow_visible(at),
            None => [from, to].iter().any(|id| {
                tab.board
                    .card(id)
                    .is_some_and(|card| tab.view.frame_visible(card.frame()))
            }),
        },
    }
}

pub(crate) fn shows_step(root: &SplatRoot, id: ResultOrder, owner: &str) -> bool {
    if !shown(root) {
        return false;
    }
    if let Some(shows) = text::shows_discard(root, id, owner) {
        return shows;
    }
    let state = &root.pages.canvas;
    if !state.shown_owners()(owner) {
        return false;
    }
    let Some(subjects) = state.subjects.get(&id) else {
        return true;
    };
    let Some(tab) = state.tab().filter(|tab| tab.key() == owner) else {
        // A lost tab can only refuse. Surface that refusal on the first press.
        return true;
    };
    if tab.unreadable {
        return false;
    }
    // Restoring a selection into its visible place is one action, even
    // when it spans the whole board. Before taking cards away, check each.
    let restoring =
        matches!(&subjects.items[0], Affected::Card { id, .. } if tab.board.card(id).is_none());
    if restoring {
        subjects.items.iter().any(|item| in_view(tab, item))
    } else {
        subjects.items.iter().all(|item| in_view(tab, item))
    }
}

/// Use Find a card's names in the question without making every compact result longer.
pub(crate) fn step_label(root: &SplatRoot, step: &Choice) -> String {
    let state = &root.pages.canvas;
    let Some(subjects) = state.subjects.get(&step.id) else {
        return step.label.clone();
    };
    let board = &subjects.board;
    if step.label.starts_with(&format!("{board} · ")) {
        return step.label.clone();
    }
    let tab = state
        .active
        .open
        .get(board)
        .filter(|tab| tab.key() == step.owner);
    let name = |id: &str, fallback: &str| {
        tab.filter(|tab| tab.board.card(id).is_some())
            .map_or_else(|| fallback.to_owned(), |tab| tab.card_name(&root.app, id))
    };
    let target = match &subjects.items[0] {
        Affected::Card { id, caption, .. } => name(id, caption),
        Affected::Arrow { from, to, sign, .. } => {
            format!(
                "{} {sign} {}",
                name(from, "Missing card"),
                name(to, "Missing card")
            )
        }
    };
    if step.label.contains(&target) {
        format!("{board} · {}", step.label)
    } else {
        format!("{board} · {target} · {}", step.label)
    }
}
