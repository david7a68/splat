//! Per-window presentation of one fight. Each focus request replaces the last.
//! Selecting a target or requesting a scroll has its own lifetime.
use super::{FocusTarget, Panel, Phase, RowFocus, Unend, view};
use crate::lookup::EntryFile;
use std::collections::BTreeSet;

#[derive(Clone, Copy)]
enum Selection {
    Turn(usize),
    Chosen(usize),
}

pub struct RunPage {
    /// The row the keyboard reached with Ctrl+Up or Ctrl+Down, without selecting it: Space,
    /// H, Enter and the row menu act on it (`Run::key_row`). By the participant's key, so a
    /// row that goes (Undo of an arrival) takes it away. Any selection ends it.
    keyboard_row: Option<String>,
    pub focus: Option<FocusTarget>,
    /// The first press on Next turn must start a new click sequence after Start.
    pub started_by_click: bool,
    selected: Selection,
    /// A live row's Correct panel can inspect a different participant from the HP target.
    record: Option<usize>,
    /// More targets for one amount, beside the selected row. Never saved.
    also: BTreeSet<usize>,
    /// The targets that take half of a damage amount, for a save.
    halved: BTreeSet<usize>,
    panel: Panel,
    /// The row whose effect the dock's field is open for, by key.
    effect_open: Option<String>,
    scroll_to_selected: bool,
    /// The open roster editor. Correct keeps a separate draft.
    live_initiative: Option<view::InlineInitiative>,
    /// Lookup is beside the run, so the run's own panel gives up its space.
    hide_panel: bool,
    /// The Log and Prep have a column independent of the selected participant's card.
    reading_column: bool,
    /// An act that makes this ended fight live again waits for the app, which has the Timeline.
    wants_unend: Option<Unend>,
    /// Lookup is open. Letters are then the next word of a search, never a command.
    lookup_open: bool,
    /// A link the DM followed in the side panel.
    lookup_request: Option<EntryFile>,
    sheet_page: usize,
    /// The panel needs its space back, so Lookup should close.
    close_lookup: bool,
    wants_sign_in: bool,
    wants_packages: bool,
    wants_new_group: bool,
    pub group_search: String,
    wants_group_editor: Option<String>,
    /// Whether the panel beside the run is Notes, where words typed in Amount belong.
    notes_open: bool,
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
            selected: Selection::Chosen(0),
            record: None,
            also: BTreeSet::new(),
            halved: BTreeSet::new(),
            panel: Panel::Encounter,
            effect_open: None,
            scroll_to_selected: false,
            live_initiative: None,
            hide_panel: false,
            reading_column: false,
            lookup_open: false,
            wants_unend: None,
            lookup_request: None,
            close_lookup: false,
            wants_sign_in: false,
            wants_packages: false,
            wants_new_group: false,
            started_by_click: false,
            group_search: String::new(),
            wants_group_editor: None,
            notes_open: false,
            sheet_page: 0,
        }
    }

    pub fn wants_row(&self, key: &str, field: RowFocus) -> bool {
        matches!(&self.focus, Some(FocusTarget::Row(owner, target)) if owner == key && *target == field)
    }

    pub fn return_to_side(&mut self) {
        self.focus = self.lookup_open.then_some(FocusTarget::Side);
    }

    /// A hidden or removed field cannot take this request on a later frame.
    pub fn fields_drawn(&mut self) {
        self.focus = None;
    }

    pub(super) fn keyboard_row(&self) -> Option<&str> {
        self.keyboard_row.as_deref()
    }
    pub fn selected(&self) -> usize {
        match self.selected {
            Selection::Turn(row) | Selection::Chosen(row) => row,
        }
    }

    pub(super) fn follows_turn(&self) -> bool {
        matches!(self.selected, Selection::Turn(_))
    }

    pub(super) fn follow_turn(&mut self, row: usize) {
        self.selected = Selection::Turn(row);
        self.record = None;
    }

    pub fn record_row(&self) -> usize {
        self.record.unwrap_or_else(|| self.selected())
    }

    pub(super) fn inspect_record(&mut self, index: usize) {
        self.panel = Panel::Record;
        self.record = Some(index);
        self.make_room();
    }
    pub fn also(&self) -> &BTreeSet<usize> {
        &self.also
    }
    pub fn halved(&self) -> &BTreeSet<usize> {
        &self.halved
    }
    pub fn panel(&self) -> Panel {
        self.panel
    }
    pub fn effect_open(&self) -> Option<&str> {
        self.effect_open.as_deref()
    }
    pub(super) fn live_initiative(&self) -> Option<view::InlineInitiative> {
        self.live_initiative
    }
    pub fn hide_panel(&self) -> bool {
        self.hide_panel
    }
    pub fn reading_column(&self) -> bool {
        self.reading_column
    }
    #[cfg(test)]
    pub(super) fn wants_unend(&self) -> Option<Unend> {
        self.wants_unend
    }
    pub fn lookup_open(&self) -> bool {
        self.lookup_open
    }
    pub fn sheet_page(&self) -> usize {
        self.sheet_page
    }
    pub fn notes_open(&self) -> bool {
        self.notes_open
    }
    pub fn beside(&mut self, open: bool, takes_words: bool, compact: bool) {
        self.lookup_open = open;
        self.notes_open = takes_words;
        self.hide_panel = open && compact;
    }

    pub fn show_reading_column(&mut self, show: bool) {
        self.reading_column = show;
    }
    pub fn show(&mut self, panel: Panel) {
        self.record = None;
        self.panel = panel;
    }
    pub fn show_sheet_page(&mut self, at: usize) {
        self.sheet_page = at;
    }

    /// Bring back the card only when the fight-wide view took its place.
    pub(super) fn reveal_card(&mut self) {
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
        self.close_lookup = true;
    }

    pub fn make_room(&mut self) {
        self.close_lookup |= self.hide_panel;
    }
    pub fn request_close_lookup(&mut self) {
        self.close_lookup = true;
    }
    pub fn request_lookup(&mut self, file: EntryFile) {
        self.lookup_request = Some(file);
    }
    pub fn request_unend(&mut self, act: Unend) {
        self.wants_unend = Some(act);
    }
    pub fn request_sign_in(&mut self) {
        self.wants_sign_in = true;
    }
    pub fn request_new_group(&mut self, name: String) {
        self.group_search = name;
        self.wants_new_group = true;
    }
    pub(super) fn request_packages(&mut self) {
        self.wants_packages = true;
    }
    pub(super) fn request_group_editor(&mut self, path: String) {
        self.wants_group_editor = Some(path);
    }
    pub(super) fn scroll(&mut self) {
        self.scroll_to_selected = true;
    }

    pub fn take_lookup(&mut self) -> Option<EntryFile> {
        self.lookup_request.take()
    }
    pub fn take_unend(&mut self) -> Option<Unend> {
        self.wants_unend.take()
    }
    pub fn take_group_requests(&mut self) -> (Option<String>, bool, Option<String>) {
        (
            std::mem::take(&mut self.wants_new_group).then(|| self.group_search.clone()),
            std::mem::take(&mut self.wants_packages),
            self.wants_group_editor.take(),
        )
    }
    pub fn take_sign_in(&mut self) -> bool {
        std::mem::take(&mut self.wants_sign_in)
    }
    pub fn take_close_lookup(&mut self) -> bool {
        std::mem::take(&mut self.close_lookup)
    }
    pub fn take_scroll(&mut self) -> bool {
        std::mem::take(&mut self.scroll_to_selected)
    }
    pub(super) fn show_conditions(&mut self) {
        self.panel = Panel::Conditions;
        self.close_lookup = true;
    }

    pub fn edit_effect(&mut self, key: Option<String>) {
        self.effect_open = key;
    }
    pub(super) fn edit_initiative(&mut self, edit: view::InlineInitiative) {
        self.live_initiative = Some(edit);
    }
    pub(super) fn take_initiative(&mut self) -> Option<view::InlineInitiative> {
        self.live_initiative.take()
    }
    pub(super) fn keep_fields(&mut self, count: usize) {
        self.record = self.record.filter(|row| *row < count);
        self.live_initiative = self.live_initiative.filter(|edit| edit.row < count);
    }

    pub(super) fn point_keyboard(&mut self, key: Option<String>) {
        self.keyboard_row = key;
    }
    pub(super) fn select_row(&mut self, row: usize) {
        self.selected = Selection::Chosen(row);
        self.record = None;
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
        self.selected = Selection::Chosen(self.selected());
        self.also.insert(row);
    }
    pub(super) fn mark_half(&mut self, row: usize, half: bool) {
        if half {
            self.halved.insert(row);
        } else {
            self.halved.remove(&row);
        }
    }
    /// Manual and rolled shares belong to the row. Removing another target
    /// never changes them, even when only one target remains.
    pub(super) fn remove_target(&mut self, row: usize) -> bool {
        if self.selected() == row {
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
    /// False when no target survived. The caller clears Amount before choosing a new row.
    pub(super) fn keep_targets(&mut self, rows: usize) -> bool {
        self.also.retain(|row| *row < rows);
        self.halved.retain(|row| *row < rows);
        if self.selected() >= rows {
            let Some(next) = self.also.pop_first() else {
                return false;
            };
            self.select_row(next);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_moves_keep_the_card_beside_a_reading_column() {
        use Panel::*;
        let mut page = RunPage::new(&Phase::Setup);
        assert_eq!(
            (page.panel(), page.selected()),
            (Encounter, 0),
            "opening card"
        );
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
                    page.show_reading_column(column);
                    page.select_setup(2);
                    let actual = (
                        page.panel(),
                        page.selected(),
                        page.reading_column(),
                        page.lookup_open(),
                        page.hide_panel(),
                        page.take_close_lookup(),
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
        page.show_sheet_page(3);
        page.correct(1);
        assert_eq!(
            (
                page.notes_open(),
                page.sheet_page(),
                page.focus.take(),
                page.selected(),
                page.panel(),
                page.take_close_lookup()
            ),
            (true, 3, Some(FocusTarget::Side), 1, Record, true),
            "correct beside notes"
        );
    }

    #[test]
    fn page_moves_consume_each_request_once() {
        let mut page = RunPage::new(&Phase::Setup);
        assert_eq!(page.focus, Some(FocusTarget::FirstMissing));
        page.fields_drawn();
        assert_eq!(page.focus, None);
        assert_eq!(
            RunPage::new(&Phase::Running).focus,
            Some(FocusTarget::Amount)
        );
        assert_eq!(
            RunPage::new(&Phase::Ended {
                outcome: String::new()
            })
            .focus,
            None
        );
        let file = EntryFile {
            folder: crate::lookup::Folder::Campaign,
            path: "Rules/Travel.md".into(),
            id: uuid::Uuid::from_u128(4),
            heading: Some("Pace".into()),
        };
        page.request_sign_in();
        page.request_lookup(file.clone());
        page.request_unend(Unend::Undo);
        page.request_new_group("Reserves".into());
        page.request_packages();
        page.request_group_editor("Wave".into());
        page.scroll();
        page.request_close_lookup();
        page.make_room();
        page.beside(true, false, false);
        page.return_to_side();
        assert_eq!(page.wants_unend(), Some(Unend::Undo), "pending Undo");
        for first in [true, false] {
            let requests = (
                page.take_close_lookup(),
                page.take_lookup(),
                page.take_unend(),
                page.take_sign_in(),
                page.take_group_requests(),
                page.take_scroll(),
                page.focus.as_ref(),
            );
            assert_eq!(
                requests,
                (
                    first,
                    first.then(|| file.clone()),
                    first.then_some(Unend::Undo),
                    first,
                    (
                        first.then(|| "Reserves".into()),
                        first,
                        first.then(|| "Wave".into())
                    ),
                    first,
                    first.then_some(&FocusTarget::Side)
                ),
                "route requests, first read {first}"
            );
            page.fields_drawn();
        }
    }

    #[test]
    fn page_moves_focus_only_the_last_requested_control() {
        let mut run = super::super::tests::run();
        let first = run.state().participants[0].key.clone();
        let second = run.state().participants[1].key.clone();
        run.page.focus = Some(FocusTarget::Begin);
        run.open_conditions_tab();
        assert!(run.page.wants_row(&first, RowFocus::Conditions));
        run.page.edit_effect(Some(first.clone()));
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
        run.page.fields_drawn();
        assert_eq!(run.page.focus, None);
        assert_eq!(
            (
                run.page.panel(),
                run.page.take_close_lookup(),
                run.page.effect_open()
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
                page.live_initiative().map(|edit| edit.row),
                page.focus.as_ref()
            ),
            (Some(1), Some(&FocusTarget::Row(key, RowFocus::InlineTotal))),
            "inline initiative stays"
        );
        assert_eq!(
            (
                page.take_initiative().map(|edit| edit.row),
                page.take_initiative()
            ),
            (Some(1), None),
            "inline initiative taken once"
        );
        run.open_initiative(1);
        run.fixture_state().participants.truncate(1);
        run.forget_removed_participants();
        assert_eq!(
            (run.page.live_initiative(), run.page.focus.as_ref()),
            (None, None),
            "inline initiative removed"
        );
    }

    #[test]
    fn page_moves_keep_each_surviving_target_and_share() {
        let mut page = RunPage::new(&Phase::Setup);
        page.point_keyboard(Some("hero".into()));
        page.select_row(3);
        page.add_target(2);
        page.mark_half(2, true);
        page.mark_half(3, true);
        let targets =
            |page: &RunPage| (page.selected(), page.also().clone(), page.halved().clone());
        assert_eq!(
            targets(&page),
            (3, [2].into(), [2, 3].into()),
            "target marks"
        );
        assert_eq!(
            page.keyboard_row(),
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
            page.restore_targets(3, also, half);
            let removed = page.remove_target(remove);
            assert_eq!(
                (removed, targets(&page)),
                (changed, (selected, [].into(), [selected].into())),
                "save target {remove}"
            );
        }
        page.restore_targets(3, [1, 2].into(), [1, 2, 3].into());
        page.remove_target(3);
        assert_eq!(
            (page.selected(), page.also().clone()),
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
            (targets(&page), page.focus.as_ref(), page.keyboard_row()),
            (
                (4, [].into(), [].into()),
                Some(&FocusTarget::Amount),
                Some("hero")
            ),
            "attack target"
        );
        page.restore_targets(3, [1, 2].into(), [1, 2, 3].into());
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
        page.restore_targets(2, [1].into(), [1].into());
        page.clear_targets();
        assert_eq!(
            (targets(&page), page.keyboard_row()),
            ((2, [].into(), [].into()), None),
            "clear targets and keyboard"
        );
    }
}
