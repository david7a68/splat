//! What the run page shows, and what it asks the app for.
use super::{FocusTarget, Panel, Phase, RowFocus};
use splat_content_ui::requests::Ask;
use std::collections::BTreeSet;

/// Notes beside the fight, as the keys of the fight see it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NotesBeside {
    #[default]
    Closed,
    /// The panel is open and has no note that takes words.
    NoNote,
    /// The words that the DM types in the page go to the note.
    TakesWords,
}

#[derive(Default)]
pub struct RunPage {
    pub keyboard_row: Option<String>,
    pub focus: Option<FocusTarget>,
    pub started_by_click: bool,
    pub selected: usize,
    pub follows_turn: bool,
    pub also: BTreeSet<usize>,
    pub panel: Panel,
    pub effect_open: Option<String>,
    pub scroll: bool,
    pub live_initiative: Option<usize>,
    pub hide_panel: bool,
    pub reading_column: bool,
    pub lookup_open: bool,
    pub notes: NotesBeside,
    pub sheet_page: usize,
    pub group_search: String,
    pub asks: Vec<Ask>,
    pub wants_side_closed: bool,
    /// The DM used an action in this fight, so the help on how to use one goes.
    pub acted: bool,
    /// The most rows that the fight had before its last step. The rows keep the size that fits them,
    /// so a creature that leaves makes no row grow, and the next one that joins makes none shrink.
    pub most_rows: usize,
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

    /// A letter is a key of the fight, not a word for the note beside it.
    pub fn letters_are_keys(&self) -> bool {
        self.notes == NotesBeside::Closed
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
    }

    pub fn show(&mut self, panel: Panel) {
        self.panel = panel;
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

    pub fn corrects(&self, row: usize) -> bool {
        self.panel == Panel::Record && !self.hide_panel && self.selected == row
    }

    pub fn inline_total(&self, row: usize) -> bool {
        self.live_initiative == Some(row) && !self.corrects(row)
    }

    pub fn make_room(&mut self) {
        self.wants_side_closed |= self.hide_panel;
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

    pub fn beside(&mut self, open: bool, notes: NotesBeside, compact: bool) {
        self.lookup_open = open;
        self.notes = notes;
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
                    page.beside(open, NotesBeside::Closed, compact);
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
        run.page.correct(1);
        run.open_initiative(1);
        assert!(run.page.wants_row(&keys[1], RowFocus::CorrectTotal) && !run.page.inline_total(1));
        run.page.show(Panel::Reference);
        // An open editor stays while its row does.
        run.open_initiative(1);
        assert!(run.page.inline_total(1));
        for (rows, open) in [(2, Some(1)), (1, None)] {
            run.fixture_state().order.retain(|row| *row < rows);
            run.follow_step(false, Some(0));
            assert_eq!(
                (run.page.live_initiative, run.page.focus.is_some()),
                (open, open.is_some())
            );
        }
    }
}
