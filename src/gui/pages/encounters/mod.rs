//! The Encounters page.

use crate::gui::SplatRoot;
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, Window, div,
};
use splat_encounters_ui::encounters::model::{PageShown, SaveTarget, change_loot_key, dead_keys};

mod changes;
mod common;
mod creature;
mod disk;
mod editor;
pub(crate) use editor::{lookup_width, work_limit};
mod filter;
mod group;
mod list;
mod loot;
pub(super) use loot::items::reward;
#[cfg(test)]
pub(crate) mod tests;

pub(super) fn unread_rows(
    id: &str,
    rows: &[splat_encounters_ui::encounters::RosterFault],
    file: Option<&(std::path::PathBuf, String)>,
) -> Vec<AnyElement> {
    use crate::gui::kit;
    rows.iter()
        .enumerate()
        .map(|(i, row)| {
            let source = file.filter(|_| i + 1 == rows.len());
            kit::messages::message(
                gpui::ElementId::Name(format!("{id}-unread-{i}").into()),
                &kit::UndoScope::new("unread-rows"),
                splat_encounters_ui::encounters::unread_row_message(row, source),
                std::rc::Rc::new(|press, _, _| match press.id {}),
                true,
            )
            .into_any_element()
        })
        .collect()
}

#[derive(Default)]
pub struct State {
    draft_editor: splat_content::recovery::Editor,
    saves: Option<SaveForms>,
    list_width: std::rc::Rc<std::cell::Cell<Option<gpui::Pixels>>>,
    ledger_room: std::rc::Rc<std::cell::Cell<Option<gpui::Pixels>>>,
    detail_owner: Option<gpui::SharedString>,
    selections: [Option<gpui::SharedString>; 3],
    history_recap: Option<list::HistoryRecap>,
    copied_rewards: Option<crate::gui::kit::Copied<(uuid::Uuid, String)>>,
    loot_source: Option<(
        gpui::ElementId,
        std::rc::Rc<std::cell::Cell<gpui::Size<gpui::Pixels>>>,
    )>,
    detail_scroll: gpui::ScrollHandle,
    pub search: String,
    pub issues_open: bool,
    pub other_side: Option<(String, String)>,
    pub other_focus: std::cell::Cell<bool>,
    pub loot: std::collections::HashMap<String, loot::LootState>,
    rolls: loot::Rolls,
    notes: std::collections::HashMap<
        uuid::Uuid,
        (
            splat_encounters_ui::encounters::model::KeyWatch,
            crate::gui::kit::NoteHandle,
        ),
    >,
    dead_keys: u64,
    pending_row: Option<(splat_encounters_ui::encounters::model::ChangesOf, String)>,
    pub review_choice: Option<String>,
    pub other_effects: std::collections::HashMap<String, String>,
    pub room: std::rc::Rc<std::cell::Cell<Option<gpui::Pixels>>>,
    body_height: std::rc::Rc<std::cell::Cell<gpui::Pixels>>,
    group_words: String,
    party_words: String,
    group_preview: Option<(usize, uuid::Uuid)>,
    group_list: Option<gpui::ListState>,
    pub results: crate::gui::kit::KeyList,
    pub results_index: crate::gui::kit::KeptIndex,
    pub results_facts: Option<((usize, usize), gpui::Pixels)>,
    pub roster_columns: Option<(u64, gpui::Pixels)>,
    choice: Option<(gpui::ElementId, usize)>,
    reveal_choice: std::cell::Cell<bool>,
    pub replacing: std::collections::HashMap<String, (String, bool, usize)>,
    added_row: Option<String>,
    focus_row: Option<String>,
    row_tops: std::rc::Rc<std::cell::RefCell<std::collections::HashMap<String, gpui::Pixels>>>,
    switching: bool,
    pub roster_scroll: gpui::ScrollHandle,
    pub roster_owner: Option<(bool, u128)>,
    pub reveal: Option<splat_encounters_ui::encounters::model::ChangesOf>,
    pub(crate) ledger: Option<list::LedgerColumn>,
    pub ledger_keys: crate::gui::kit::KeyList,
}

impl State {
    pub(super) fn begin_frame(&mut self) {
        self.saves = None;
    }

    pub(crate) fn recover(
        &mut self,
        page: &mut splat_encounters_ui::encounters::Encounters,
        drafts: &mut splat_content::recovery::Drafts,
    ) {
        page.recover(drafts, |page, drafts| {
            let (draft, draft_work) = drafts.claim::<(
                Option<(String, String)>,
                std::collections::HashMap<String, String>,
            )>(
                &self.draft_editor,
                splat_content::recovery::Kind::ENCOUNTER_CHOICES,
            );
            if let Some((side, effects)) = draft_work {
                self.other_side = side;
                self.other_effects = effects;
            }
            if !self.other_effects.is_empty() {
                let owners = page.loot_watches();
                self.other_effects.retain(|key, words| {
                    !words.is_empty() && owners.contains_key(&change_loot_key(key))
                });
            }
            let side = self
                .other_side
                .as_ref()
                .filter(|(_, words)| !words.is_empty());
            let pending = side.is_some() || !self.other_effects.is_empty();
            draft.changes(drafts, pending, || (side, &self.other_effects));
            let choices = loot::recover(&mut self.loot, &mut self.rolls, page, drafts);
            if pending {
                use splat_encounters_ui::encounters::model::{DraftChoices, PendingChoice};
                DraftChoices::Editing(if side.is_some() {
                    PendingChoice::Side
                } else {
                    PendingChoice::Effect
                })
            } else {
                choices
            }
        });
    }
}

pub(crate) fn poll(root: &mut SplatRoot, _window: &mut Window, _cx: &mut Context<SplatRoot>) {
    let state = &mut root.pages.encounters;
    if state.rolls.campaign == root.app.campaigns.active_id() {
        state.rolls.follow(&root.app.encounters, &mut state.loot);
    }
    let dropped = dead_keys();
    if state.dead_keys != dropped {
        state.dead_keys = dropped;
        state.loot.retain(|_, list| list.draft.alive());
        state.notes.retain(|_, (watch, _)| watch.alive());
    }
    if !root.app.encounters.builder_open() {
        state.roster_owner = None;
        state.other_side = None;
    }
}

enum SaveForms {
    Group,
    Encounter,
    WithCreature,
}

pub(super) fn group_owns_save(root: &SplatRoot) -> bool {
    root.pages.save.in_form(SaveTarget::Group)
}

fn save_target(root: &SplatRoot) -> Option<SaveTarget> {
    let focus = &root.pages.save;
    if !focus.on_page() {
        return None;
    }
    let page = &root.app.encounters;
    match root.pages.encounters.saves.as_ref()? {
        SaveForms::Group => {
            if root.app.page == crate::Page::Sessions
                && root.app.sessions.gv_form_open()
                && !group_owns_save(root)
            {
                return None;
            }
            Some(SaveTarget::Group)
        }
        SaveForms::Encounter => focus.owner([(SaveTarget::Encounter, page.encounter_dirty())]),
        SaveForms::WithCreature => focus.owner([
            (SaveTarget::Encounter, page.encounter_dirty()),
            (SaveTarget::Creature, page.creature_dirty()),
        ]),
    }
}

pub(crate) fn save_key(root: &mut SplatRoot, _: &mut Context<SplatRoot>) {
    if let Some(target) = save_target(root) {
        common::with_page(root, |page, ctx, active, campaigns| {
            page.save_by_key_now(ctx, active, campaigns.modules(), target);
        });
    }
}

pub(crate) fn render_group_in_plan(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let mut context = super::save::scope(SaveTarget::Group);
    context.add("Encounters");
    div()
        .key_context(context)
        .size_full()
        .child(group::render(root, window, cx))
        .into_any_element()
}

pub(super) fn new_item(root: &mut SplatRoot) {
    let app = &mut root.app;
    let page = &mut app.encounters;
    if matches!(page.page_frame(&app.campaigns), Some(PageShown::List)) {
        let header = page.list_header();
        if app.encounter_section == list::Section::Groups {
            if header.group_blocked.is_none() {
                page.new_group();
            }
        } else if header.new_blocked.is_none() {
            page.new_encounter();
        }
    }
}

pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let shown = root.app.encounters.page_frame(&root.app.campaigns);
    let body = match shown {
        None => div().into_any_element(),
        Some(PageShown::OtherCampaign(fault)) => div()
            .child(crate::gui::kit::Message::new(fault.tone, fault.words))
            .into_any_element(),
        Some(PageShown::List) => list::render(root, window, cx),
        Some(PageShown::Encounter) => editor::render(root, window, cx),
        Some(PageShown::Group) => group::render(root, window, cx),
    };
    div()
        .key_context("Encounters")
        .size_full()
        .child(body)
        .into_any_element()
}
