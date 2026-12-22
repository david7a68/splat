//! What the window shows of the run: the selection, the targets, the panel and the keyboard's place.
use super::{FocusTarget, Panel, Phase, RowFocus};
use crate::lookup::EntryFile;
use std::collections::BTreeSet;

pub struct RunPage {
    /// The row Ctrl+Up or Ctrl+Down reached, by key. Any selection ends it.
    pub keyboard_row: Option<String>,
    pub focus: Option<FocusTarget>,
    pub started_by_click: bool,
    pub selected: usize,
    /// The selection came with the turn, not from the DM.
    pub follows_turn: bool,
    /// The row Correct shows when it is not the selected one.
    pub record: Option<usize>,
    /// More targets for one amount, beside the selected row.
    pub also: BTreeSet<usize>,
    pub halved: BTreeSet<usize>,
    pub panel: Panel,
    pub effect_open: Option<String>,
    pub scroll: bool,
    pub live_initiative: Option<usize>,
    /// Lookup or Notes takes the panel's place.
    pub hide_panel: bool,
    /// The Log and Prep have their own column.
    pub reading_column: bool,
    pub lookup_open: bool,
    pub notes_open: bool,
    pub sheet_page: usize,
    pub group_search: String,
    // Requests that the app takes after the frame.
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
            keyboard_row: None,
            focus: match phase {
                Phase::Setup => Some(FocusTarget::FirstMissing),
                Phase::Running => Some(FocusTarget::Amount),
                Phase::Ended { .. } => None,
            },
            started_by_click: false,
            selected: 0,
            follows_turn: false,
            record: None,
            also: BTreeSet::new(),
            halved: BTreeSet::new(),
            panel: Panel::Encounter,
            effect_open: None,
            scroll: false,
            live_initiative: None,
            hide_panel: false,
            reading_column: false,
            lookup_open: false,
            notes_open: false,
            sheet_page: 0,
            group_search: String::new(),
            wants_unend: false,
            wants_lookup: None,
            wants_side_closed: false,
            wants_sign_in: false,
            wants_packages: false,
            wants_new_group: false,
            wants_group_editor: None,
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

    /// Bring back the card where the fight-wide view took its place.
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
        self.halved.clear();
        self.keyboard_row = None;
    }

    pub(super) fn attack_target(&mut self, row: usize) {
        self.select_row(row);
        self.also.clear();
        self.halved.clear();
        self.focus = Some(FocusTarget::Amount);
    }

    pub(super) fn restore_targets(
        &mut self,
        selected: usize,
        also: BTreeSet<usize>,
        halved: BTreeSet<usize>,
    ) {
        self.select_row(selected);
        self.also = also;
        self.halved = halved;
    }

    pub(super) fn add_target(&mut self, row: usize) {
        self.follows_turn = false;
        self.also.insert(row);
    }

    pub(super) fn mark_half(&mut self, row: usize, half: bool) {
        if half {
            self.halved.insert(row);
        } else {
            self.halved.remove(&row);
        }
    }

    /// False when it is the only target.
    pub(super) fn remove_target(&mut self, row: usize) -> bool {
        if self.selected == row {
            let Some(next) = self.also.pop_first() else {
                return false;
            };
            self.select_row(next);
        } else {
            self.also.remove(&row);
        }
        self.halved.remove(&row);
        true
    }

    /// Drop the targets past the last row. False when none is left.
    pub(super) fn keep_targets(&mut self, rows: usize) -> bool {
        self.also.retain(|row| *row < rows);
        self.halved.retain(|row| *row < rows);
        if self.selected >= rows {
            let Some(next) = self.also.pop_first() else {
                return false;
            };
            self.select_row(next);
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
    use super::*;

    #[test]
    fn page_moves_keep_the_card_beside_a_reading_column() {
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
                for (open, compact, hidden, back) in [
                    (false, false, false, false),
                    (false, true, false, false),
                    (true, false, false, true),
                    (true, true, true, false),
                ] {
                    page.show(panel);
                    page.beside(open, false, compact);
                    page.reading_column = column;
                    page.select_setup(2);
                    let actual = (
                        page.panel,
                        page.selected,
                        page.reading_column,
                        page.lookup_open,
                        page.hide_panel,
                        std::mem::take(&mut page.wants_side_closed),
                        page.focus.take(),
                    );
                    assert_eq!(
                        actual,
                        (
                            expected,
                            2,
                            column,
                            open,
                            hidden,
                            hidden,
                            back.then_some(FocusTarget::Side)
                        ),
                        "setup card for {panel:?}, column {column}, open {open}, compact {compact}"
                    );
                }
            }
        }
        page.beside(true, true, false);
        page.return_to_side();
        page.sheet_page = 3;
        page.correct(1);
        assert_eq!(
            (
                page.notes_open,
                page.sheet_page,
                page.focus.take(),
                page.selected,
                page.panel,
                std::mem::take(&mut page.wants_side_closed)
            ),
            (true, 3, Some(FocusTarget::Side), 1, Record, true),
            "correct beside notes"
        );
    }

    #[test]
    fn page_moves_focus_only_the_last_requested_control() {
        let mut run = super::super::tests::run();
        let first = run.state().participants[0].key.clone();
        let second = run.state().participants[1].key.clone();
        run.page.focus = Some(FocusTarget::Begin);
        run.open_conditions_tab();
        assert!(run.page.wants_row(&first, RowFocus::Conditions));
        run.page.effect_open = Some(first.clone());
        for field in [
            RowFocus::SetupTotal,
            RowFocus::InlineTotal,
            RowFocus::CorrectTotal,
            RowFocus::InlineEffect,
            RowFocus::OtherEffect,
            RowFocus::Heal,
            RowFocus::Tag,
            RowFocus::Note,
        ] {
            run.focus_row(0, field);
            assert!(run.page.wants_row(&first, field));
            assert!(!run.page.wants_row(&first, RowFocus::Conditions));
            run.focus_row(1, field);
            assert!(run.page.wants_row(&second, field));
            assert!(!run.page.wants_row(&first, field));
        }
        run.page.attack_target(1);
        assert_eq!(run.page.focus, Some(FocusTarget::Amount));
        run.page.focus = Some(FocusTarget::Outcome);
        run.page.beside(true, false, false);
        run.page.return_to_side();
        assert_eq!(run.page.focus, Some(FocusTarget::Side));
        run.page.focus = None;
        assert_eq!(run.page.focus, None);
        assert_eq!(
            (
                run.page.panel,
                std::mem::take(&mut run.page.wants_side_closed),
                run.page.effect_open.as_deref()
            ),
            (Panel::Conditions, true, Some(first.as_str())),
            "taking focus leaves the panel, route and effect editor in place"
        );
    }

    #[test]
    fn page_moves_keep_only_the_live_editor() {
        let mut run = super::super::tests::run();
        let key = run.state().participants[1].key.clone();
        run.open_initiative(1);
        run.fixture_state().participants.truncate(2);
        run.forget_removed_participants();
        let page = &mut run.page;
        assert_eq!(
            (
                page.live_initiative.map(|edit| edit.row),
                page.focus.as_ref()
            ),
            (Some(1), Some(&FocusTarget::Row(key, RowFocus::InlineTotal))),
            "inline initiative stays"
        );
        assert_eq!(
            (
                page.live_initiative.take().map(|edit| edit.row),
                page.live_initiative.take()
            ),
            (Some(1), None),
            "inline initiative taken once"
        );
        run.open_initiative(1);
        run.fixture_state().participants.truncate(1);
        run.forget_removed_participants();
        assert_eq!(
            (run.page.live_initiative, run.page.focus.as_ref()),
            (None, None),
            "inline initiative removed"
        );
    }

    #[test]
    fn page_moves_keep_each_surviving_target_and_share() {
        let mut page = RunPage::new(&Phase::Setup);
        page.keyboard_row = Some("hero".into());
        page.select_row(3);
        page.add_target(2);
        page.mark_half(2, true);
        page.mark_half(3, true);
        let targets = |page: &RunPage| (page.selected, page.also.clone(), page.halved.clone());
        assert_eq!(
            targets(&page),
            (3, [2].into(), [2, 3].into()),
            "target marks"
        );
        assert_eq!(
            page.keyboard_row.as_deref(),
            Some("hero"),
            "independent keyboard row"
        );
        for (extras, remove, changed, selected) in [
            (vec![2], 2, true, 3),
            (vec![2], 3, true, 2),
            (vec![], 3, false, 3),
        ] {
            let also: BTreeSet<_> = extras.into_iter().collect();
            let mut half = also.clone();
            half.insert(3);
            (page.selected, page.also, page.halved) = (3, also, half);
            let removed = page.remove_target(remove);
            assert_eq!(
                (removed, targets(&page)),
                (changed, (selected, [].into(), [selected].into())),
                "save target {remove}"
            );
        }
        (page.selected, page.also, page.halved) = (3, [1, 2].into(), [1, 2, 3].into());
        page.remove_target(3);
        assert_eq!(
            (page.selected, page.also.clone()),
            (1, [2].into()),
            "a toggle promotes the smallest extra target"
        );
        page.remove_target(2);
        assert_eq!(
            targets(&page),
            (1, [].into(), [1].into()),
            "manual lone target"
        );
        page.add_target(2);
        page.mark_half(1, false);
        assert_eq!(
            targets(&page),
            (1, [2].into(), [].into()),
            "manual full target"
        );
        page.mark_half(2, true);
        page.attack_target(4);
        assert_eq!(
            (
                targets(&page),
                page.focus.as_ref(),
                page.keyboard_row.as_deref()
            ),
            (
                (4, [].into(), [].into()),
                Some(&FocusTarget::Amount),
                Some("hero")
            ),
            "attack target"
        );
        (page.selected, page.also, page.halved) = (3, [1, 2].into(), [1, 2, 3].into());
        let kept = page.keep_targets(2);
        assert_eq!(
            (kept, targets(&page)),
            (true, (1, [].into(), [1].into())),
            "promote surviving target"
        );
        let kept = page.keep_targets(1);
        assert_eq!(
            (kept, targets(&page)),
            (false, (1, [].into(), [].into())),
            "no surviving target"
        );
        (page.selected, page.also, page.halved) = (2, [1].into(), [1].into());
        page.clear_targets();
        assert_eq!(
            (targets(&page), page.keyboard_row.as_deref()),
            ((2, [].into(), [].into()), None),
            "clear targets and keyboard"
        );
    }
}
