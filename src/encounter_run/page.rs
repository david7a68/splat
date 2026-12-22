//! What the run page shows, and what it asks the app for.
use super::{FocusTarget, Panel, Phase, RowFocus};
use crate::lookup::EntryFile;
use std::collections::BTreeSet;

#[derive(Default)]
pub struct RunPage {
    pub keyboard_row: Option<String>,
    pub focus: Option<FocusTarget>,
    pub started_by_click: bool,
    pub selected: usize,
    pub follows_turn: bool,
    pub record: Option<usize>,
    pub also: BTreeSet<usize>,
    pub panel: Panel,
    pub effect_open: Option<String>,
    pub scroll: bool,
    pub live_initiative: Option<usize>,
    pub hide_panel: bool,
    pub reading_column: bool,
    pub lookup_open: bool,
    pub notes_open: bool,
    pub sheet_page: usize,
    pub group_search: String,
    pub wants_unend: bool,
    pub wants_lookup: Option<EntryFile>,
    pub wants_side_closed: bool,
    pub wants_sign_in: bool,
    pub wants_packages: bool,
    pub wants_new_group: bool,
    pub wants_group_editor: Option<String>,
}

impl RunPage {
    pub(super) fn new(phase: &Phase) -> Self {
        Self {
            focus: match phase {
                Phase::Setup => Some(FocusTarget::FirstMissing),
                Phase::Running => Some(FocusTarget::Amount),
                Phase::Ended { .. } => None,
            },
            panel: Panel::Encounter,
            ..Self::default()
        }
    }

    pub fn wants_row(&self, key: &str, field: RowFocus) -> bool {
        matches!(&self.focus, Some(FocusTarget::Row(owner, target)) if owner == key && *target == field)
    }

    pub fn return_to_side(&mut self) {
        self.focus = self.lookup_open.then_some(FocusTarget::Side);
    }

    pub fn follow_turn(&mut self, row: usize) {
        self.select_row(row);
        self.follows_turn = true;
    }

    pub fn select_row(&mut self, row: usize) {
        self.selected = row;
        self.follows_turn = false;
        self.record = None;
    }

    pub fn show(&mut self, panel: Panel) {
        self.record = None;
        self.panel = panel;
    }

    pub fn inspect_record(&mut self, index: usize) {
        self.panel = Panel::Record;
        self.record = Some(index);
        self.make_room();
    }

    pub fn reveal_card(&mut self) {
        if self.panel == Panel::Groups
            || (!self.reading_column && matches!(self.panel, Panel::Encounter | Panel::Log))
        {
            self.panel = Panel::Reference;
        }
    }

    pub fn select_setup(&mut self, index: usize) {
        self.select_row(index);
        self.reveal_card();
        self.make_room();
        self.focus = (self.lookup_open && !self.hide_panel).then_some(FocusTarget::Side);
    }

    pub fn correct(&mut self, index: usize) {
        self.select_row(index);
        self.panel = Panel::Record;
        self.wants_side_closed = true;
    }

    pub fn make_room(&mut self) {
        self.wants_side_closed |= self.hide_panel;
    }

    pub(super) fn keep_fields(&mut self, count: usize) {
        self.record = self.record.filter(|row| *row < count);
        self.live_initiative = self.live_initiative.filter(|row| *row < count);
    }

    pub(super) fn clear_targets(&mut self) {
        self.also.clear();
        self.keyboard_row = None;
    }

    pub(super) fn attack_target(&mut self, row: usize) {
        self.select_row(row);
        self.also.clear();
        self.focus = Some(FocusTarget::Amount);
    }

    pub(super) fn restore_targets(&mut self, selected: usize, also: BTreeSet<usize>) {
        self.select_row(selected);
        self.also = also;
    }

    pub(super) fn add_target(&mut self, row: usize) {
        self.follows_turn = false;
        self.also.insert(row);
    }

    pub(super) fn remove_target(&mut self, row: usize) -> bool {
        if self.selected == row {
            let Some(next) = self.also.pop_first() else {
                return false;
            };
            self.select_row(next);
        } else {
            self.also.remove(&row);
        }
        true
    }

    pub fn beside(&mut self, open: bool, takes_words: bool, compact: bool) {
        self.lookup_open = open;
        self.notes_open = takes_words;
        self.hide_panel = open && compact;
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::run;
    use super::*;

    #[test]
    fn a_chosen_row_shows_its_card_where_there_is_room() {
        use Panel::*;
        let mut page = RunPage::new(&Phase::Setup);
        for (panel, narrow, wide) in [
            (Reference, Reference, Reference),
            (Conditions, Conditions, Conditions),
            (Record, Record, Record),
            (Encounter, Reference, Encounter),
            (Log, Reference, Log),
            (Groups, Reference, Reference),
        ] {
            for (column, expected) in [(false, narrow), (true, wide)] {
                for (open, compact) in [(false, false), (false, true), (true, false), (true, true)]
                {
                    page.show(panel);
                    page.beside(open, false, compact);
                    page.reading_column = column;
                    page.select_setup(2);
                    assert_eq!(
                        (page.panel, page.selected),
                        (expected, 2),
                        "{panel:?}, {column}"
                    );
                    let closes = std::mem::take(&mut page.wants_side_closed);
                    assert_eq!(closes, open && compact, "the panel needs the side's room");
                    let back = (open && !compact).then_some(FocusTarget::Side);
                    assert_eq!(page.focus.take(), back);
                }
            }
        }
    }

    #[test]
    fn only_the_control_asked_for_last_takes_the_keyboard() {
        let mut run = run();
        let keys = [0, 1].map(|row| run.row(row).key.clone());
        run.conditions_for(0);
        assert!(run.page.wants_row(&keys[0], RowFocus::Conditions));
        for field in [
            RowFocus::SetupTotal,
            RowFocus::CorrectTotal,
            RowFocus::Heal,
            RowFocus::Note,
        ] {
            for row in [0, 1] {
                run.focus_row(row, field);
                assert!(
                    run.page.wants_row(&keys[row], field)
                        && !run.page.wants_row(&keys[1 - row], field)
                );
            }
        }
        // An open editor stays while its row does.
        run.open_initiative(1);
        for (rows, open) in [(2, Some(1)), (1, None)] {
            run.fixture_state().participants.truncate(rows);
            run.forget_removed_participants();
            assert_eq!(
                (run.page.live_initiative, run.page.focus.is_some()),
                (open, open.is_some())
            );
        }
    }

    #[test]
    fn taking_a_target_away_keeps_the_others() {
        let mut page = RunPage::new(&Phase::Setup);
        page.select_row(3);
        for (also, remove, removed, selected, left) in [
            (&[1, 2][..], 2, true, 3, &[1][..]),
            (&[1, 2], 3, true, 1, &[2]),
            (&[], 3, false, 3, &[]),
        ] {
            page.restore_targets(3, also.iter().copied().collect());
            assert_eq!(page.remove_target(remove), removed);
            assert_eq!(
                (page.selected, page.also.clone()),
                (selected, left.iter().copied().collect())
            );
        }
        page.add_target(2);
        page.attack_target(4);
        assert!(
            page.selected == 4 && page.also.is_empty() && page.focus == Some(FocusTarget::Amount)
        );
    }
}
