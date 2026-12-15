//! Per-window presentation of one fight. Focus requests for different controls can
//! coexist. Each is consumed by the frame or the route that handles that request.
use super::{Panel, Unend, view};
use std::collections::BTreeSet;

pub struct RunPage {
    /// The row the keyboard reached with Ctrl+Up or Ctrl+Down, without selecting it: Space,
    /// H, Enter and the row menu act on it (`Run::key_row`). By the participant's key, so a
    /// row that goes (Undo of an arrival) takes it away. Any selection ends it.
    keyboard_row: Option<String>,
    /// The next frame puts the keyboard on the Conditions tab's first control (`C`).
    focus_conditions: bool,
    /// The next frame puts the keyboard on Begin combat (Enter after the last initiative).
    focus_begin: bool,
    selected: usize,
    /// More targets for one amount, beside the selected row. Never saved.
    also: BTreeSet<usize>,
    /// The targets that take half of a damage amount, for a save.
    halved: BTreeSet<usize>,
    panel: Panel,
    focus_amount: bool,
    /// The row whose effect the dock's field is open for, by key.
    effect_open: Option<String>,
    /// The Conditions tab's `Other effect…` field takes focus on its next frame.
    focus_other_effect: bool,
    /// Correct's `Heal` field takes focus on its next frame.
    focus_heal: bool,
    /// Correct's `Tag` field takes focus on its next frame.
    focus_tag: bool,
    focus_note: bool,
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
    lookup_request: Option<usize>,
    sheet_page: usize,
    focus_field: Option<usize>,
    focus_first_missing: bool,
    /// The panel needs its space back, so Lookup should close.
    close_lookup: bool,
    wants_sign_in: bool,
    wants_packages: bool,
    wants_new_group: bool,
    wants_group_editor: Option<String>,
    /// A button took the keyboard from the panel beside the run, so it goes back.
    return_focus: bool,
    /// Whether the panel beside the run is Notes, where words typed in Amount belong.
    notes_open: bool,
    /// The end step just opened, and its one field takes the keyboard.
    focus_outcome: bool,
}

impl RunPage {
    pub(super) fn new() -> Self {
        Self {
            keyboard_row: None,
            focus_conditions: false,
            focus_begin: false,
            selected: 0,
            also: BTreeSet::new(),
            halved: BTreeSet::new(),
            panel: Panel::Encounter,
            focus_amount: false,
            effect_open: None,
            focus_other_effect: false,
            focus_heal: false,
            focus_tag: false,
            focus_note: false,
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
            wants_group_editor: None,
            return_focus: false,
            notes_open: false,
            focus_outcome: false,
            sheet_page: 0,
            focus_field: None,
            focus_first_missing: true,
        }
    }
    pub(super) fn keyboard_row(&self) -> Option<&str> {
        self.keyboard_row.as_deref()
    }
    pub fn selected(&self) -> usize {
        self.selected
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
    pub fn focus_amount(&self) -> bool {
        self.focus_amount
    }
    pub fn effect_open(&self) -> Option<&str> {
        self.effect_open.as_deref()
    }
    pub fn focus_other_effect(&self) -> bool {
        self.focus_other_effect
    }
    pub fn focus_heal(&self) -> bool {
        self.focus_heal
    }
    pub fn focus_tag(&self) -> bool {
        self.focus_tag
    }
    pub fn focus_note(&self) -> bool {
        self.focus_note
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
    pub fn focus_field(&self) -> Option<usize> {
        self.focus_field
    }
    #[cfg(test)]
    pub(super) fn return_focus(&self) -> bool {
        self.return_focus
    }
    pub fn notes_open(&self) -> bool {
        self.notes_open
    }
    pub fn focus_outcome(&self) -> bool {
        self.focus_outcome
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
        self.selected = index;
        self.reveal_card();
        self.make_room();
        self.return_focus = self.lookup_open && !self.hide_panel;
    }

    pub fn correct(&mut self, index: usize) {
        self.selected = index;
        self.panel = Panel::Record;
        self.close_lookup = true;
    }

    pub fn make_room(&mut self) {
        self.close_lookup |= self.hide_panel;
    }
    pub fn request_close_lookup(&mut self) {
        self.close_lookup = true;
    }
    pub fn request_lookup(&mut self, at: usize) {
        self.lookup_request = Some(at);
    }
    pub fn request_unend(&mut self, act: Unend) {
        self.wants_unend = Some(act);
    }
    pub fn request_sign_in(&mut self) {
        self.wants_sign_in = true;
    }
    pub fn request_new_group(&mut self) {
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

    pub fn take_lookup(&mut self) -> Option<usize> {
        self.lookup_request.take()
    }
    pub fn take_unend(&mut self) -> Option<Unend> {
        self.wants_unend.take()
    }
    pub fn take_group_requests(&mut self) -> (bool, bool, Option<String>) {
        (
            std::mem::take(&mut self.wants_new_group),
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
    pub fn take_return_focus(&mut self) -> bool {
        std::mem::take(&mut self.return_focus)
    }
    pub fn take_scroll(&mut self) -> bool {
        std::mem::take(&mut self.scroll_to_selected)
    }
    pub fn take_first_missing(&mut self) -> bool {
        std::mem::take(&mut self.focus_first_missing)
    }
    pub fn take_tab_focus(&mut self) -> (bool, bool) {
        (
            std::mem::take(&mut self.focus_begin),
            std::mem::take(&mut self.focus_conditions),
        )
    }

    pub fn return_to_side(&mut self) {
        self.return_focus = self.lookup_open;
    }
    pub fn give_back_focus(&mut self, back: bool) {
        self.return_focus = back;
    }
    pub fn focus_on_amount(&mut self, focus: bool) {
        self.focus_amount = focus;
    }
    pub fn focus_on_field(&mut self, row: Option<usize>) {
        self.focus_field = row;
    }
    pub fn focus_on_effect(&mut self, focus: bool) {
        self.focus_other_effect = focus;
    }
    pub fn focus_on_note(&mut self) {
        self.focus_note = true;
    }
    pub fn focus_on_heal(&mut self) {
        self.focus_heal = true;
    }
    pub fn focus_on_tag(&mut self) {
        self.focus_tag = true;
    }
    pub(super) fn focus_on_outcome(&mut self, ending: bool) {
        self.focus_outcome = ending;
    }
    pub(super) fn focus_on_begin(&mut self) {
        self.focus_begin = true;
    }
    pub(super) fn show_conditions(&mut self) {
        self.panel = Panel::Conditions;
        self.close_lookup = true;
        self.focus_conditions = true;
    }

    pub fn fields_drawn(&mut self) {
        self.focus_amount = false;
        self.focus_outcome = false;
        self.focus_field = None;
        self.focus_other_effect = false;
        self.focus_heal = false;
        self.focus_tag = false;
        self.focus_note = false;
    }

    pub fn edit_effect(&mut self, key: Option<String>) {
        self.effect_open = key;
    }
    pub(super) fn edit_initiative(&mut self, edit: view::InlineInitiative) {
        self.live_initiative = Some(edit);
        self.focus_field = Some(edit.row);
    }
    pub(super) fn take_initiative(&mut self) -> Option<view::InlineInitiative> {
        self.live_initiative.take()
    }
    pub(super) fn keep_fields(&mut self, count: usize) {
        self.live_initiative = self.live_initiative.filter(|edit| edit.row < count);
        self.focus_field = self.focus_field.filter(|index| *index < count);
    }

    pub(super) fn point_keyboard(&mut self, key: Option<String>) {
        self.keyboard_row = key;
    }
    pub(super) fn select_row(&mut self, row: usize) {
        self.selected = row;
    }
    pub(super) fn clear_targets(&mut self) {
        self.also.clear();
        self.halved.clear();
        self.keyboard_row = None;
    }
    pub(super) fn attack_target(&mut self, row: usize) {
        self.selected = row;
        self.also.clear();
        self.halved.clear();
        self.focus_amount = true;
    }
    pub(super) fn restore_targets(
        &mut self,
        selected: usize,
        also: BTreeSet<usize>,
        halved: BTreeSet<usize>,
    ) {
        self.selected = selected;
        self.also = also;
        self.halved = halved;
    }
    pub(super) fn add_target(&mut self, row: usize) {
        self.also.insert(row);
    }
    pub(super) fn mark_half(&mut self, row: usize, half: bool) {
        if half {
            self.halved.insert(row);
        } else {
            self.halved.remove(&row);
        }
    }
    /// A manual target can join or leave independently of a save.
    pub(super) fn toggle_target(&mut self, index: usize) {
        if index == self.selected {
            if let Some(next) = self.also.pop_first() {
                self.selected = next;
            }
            self.halved.remove(&index);
        } else if !self.also.remove(&index) {
            self.also.insert(index);
        } else {
            self.halved.remove(&index);
        }
        // A lone manual target has no half to choose.
        if self.also.is_empty() {
            self.halved.clear();
        }
    }
    /// A save keeps its last target, including a half earned on the roll.
    pub(super) fn remove_save_target(&mut self, row: usize) -> bool {
        if self.selected == row {
            let Some(next) = self.also.pop_first() else {
                return false;
            };
            self.selected = next;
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
        if self.selected >= rows {
            let Some(next) = self.also.pop_first() else {
                return false;
            };
            self.selected = next;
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
        let mut page = RunPage::new();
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
                        page.take_return_focus(),
                    );
                    assert_eq!(
                        actual,
                        (expected, 2, column, open, hidden, hidden, back),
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
                page.take_return_focus(),
                page.selected(),
                page.panel(),
                page.take_close_lookup()
            ),
            (true, 3, true, 1, Record, true),
            "correct beside notes"
        );
    }

    #[test]
    fn page_moves_consume_each_request_once() {
        let mut page = RunPage::new();
        page.request_sign_in();
        page.request_lookup(4);
        page.request_unend(Unend::Undo);
        page.request_new_group();
        page.request_packages();
        page.request_group_editor("Wave".into());
        page.scroll();
        page.request_close_lookup();
        page.make_room();
        page.give_back_focus(true);
        assert_eq!(page.wants_unend(), Some(Unend::Undo), "pending Undo");
        for first in [true, false] {
            let requests = (
                page.take_first_missing(),
                page.take_return_focus(),
                page.take_close_lookup(),
                page.take_lookup(),
                page.take_unend(),
                page.take_sign_in(),
                page.take_group_requests(),
                page.take_scroll(),
            );
            assert_eq!(
                requests,
                (
                    first,
                    first,
                    first,
                    first.then_some(4),
                    first.then_some(Unend::Undo),
                    first,
                    (first, first, first.then(|| "Wave".into())),
                    first
                ),
                "route requests, first read {first}"
            );
        }
    }

    #[test]
    fn page_moves_clear_only_the_fields_just_drawn() {
        let mut page = RunPage::new();
        page.focus_on_begin();
        page.show_conditions();
        page.focus_on_field(Some(3));
        page.focus_on_effect(true);
        page.focus_on_amount(true);
        page.focus_on_heal();
        page.focus_on_tag();
        page.focus_on_outcome(true);
        page.focus_on_note();
        page.edit_effect(Some("hero".into()));
        page.give_back_focus(true);
        for pending in [true, false] {
            let fields = (
                page.focus_field(),
                page.focus_other_effect(),
                page.focus_amount(),
                page.focus_heal(),
                page.focus_tag(),
                page.focus_outcome(),
                page.focus_note(),
            );
            assert_eq!(
                fields,
                (
                    pending.then_some(3),
                    pending,
                    pending,
                    pending,
                    pending,
                    pending,
                    pending
                ),
                "field focus, pending {pending}"
            );
            page.fields_drawn();
        }
        assert_eq!(
            (
                page.panel(),
                page.return_focus(),
                page.take_tab_focus(),
                page.take_tab_focus(),
                page.take_close_lookup(),
                page.effect_open()
            ),
            (
                Panel::Conditions,
                true,
                (true, true),
                (false, false),
                true,
                Some("hero")
            ),
            "tab focus survives drawing"
        );
    }

    #[test]
    fn page_moves_keep_only_the_live_editor() {
        let mut run = super::super::tests::run();
        run.open_initiative(1);
        let page = &mut run.page;
        page.keep_fields(2);
        assert_eq!(
            (
                page.live_initiative().map(|edit| edit.row),
                page.focus_field()
            ),
            (Some(1), Some(1)),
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
        run.page.keep_fields(1);
        assert_eq!(
            (run.page.live_initiative(), run.page.focus_field()),
            (None, None),
            "inline initiative removed"
        );
    }

    #[test]
    fn page_moves_distinguish_a_save_from_manual_targets() {
        let mut page = RunPage::new();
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
            let removed = page.remove_save_target(remove);
            assert_eq!(
                (removed, targets(&page)),
                (changed, (selected, [].into(), [selected].into())),
                "save target {remove}"
            );
        }
        page.restore_targets(3, [1, 2].into(), [1, 2, 3].into());
        page.toggle_target(3);
        assert_eq!(
            (page.selected(), page.also().clone()),
            (1, [2].into()),
            "a toggle promotes the smallest extra target"
        );
        page.toggle_target(2);
        assert_eq!(
            targets(&page),
            (1, [].into(), [].into()),
            "manual lone target"
        );
        page.toggle_target(2);
        page.mark_half(1, true);
        page.mark_half(1, false);
        assert_eq!(
            targets(&page),
            (1, [2].into(), [].into()),
            "manual full target"
        );
        page.mark_half(2, true);
        page.attack_target(4);
        assert_eq!(
            (targets(&page), page.focus_amount(), page.keyboard_row()),
            ((4, [].into(), [].into()), true, Some("hero")),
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
