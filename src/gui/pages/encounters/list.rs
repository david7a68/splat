//! Encounters. One virtual list and a separate reader for the selected file.
mod details;
use super::common::{detail_line, footer, on_page, reason, row_menu, small_icon, with_page};
use crate::design::memo::Revised;
use crate::gui::kit::WithTooltip as _;
use crate::gui::theme::{self, XXL};
use crate::gui::theme::{Density, L, M, S, Type, TypeExt, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use gpui::{
    AnyElement, Context, Div, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, Styled, Window, div, px,
};
use splat_encounters_ui::encounters::model::{
    Body, GroupRow, Ledger, LedgerFound, LedgerRow, PastRow, ReadRun, ReadyRow, RunRow,
};
use splat_encounters_ui::encounters::{Encounters, ListAction, Story, content_issue_count};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// The list page.
pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let header = root.app.encounters.list_header();
    let sessions_now = &root.app.sessions;
    // Made only when the ledger is made again (`Story::sessions`).
    let sessions = || {
        work(|work| work.links += 1);
        sessions_now.links()
    };
    let planned = root.app.sessions.planned();
    let revision = Some((
        root.app.timeline.revision(),
        root.app.sessions.notes_revision(),
        planned.revision(),
    ));
    let story = Story {
        events: root.app.timeline.run_events(),
        sessions: &sessions,
        planned,
        revision,
    };
    let revised = root.app.encounters.ledger_data(&story);
    let body = (*revised).clone();
    let history = kit::messages::Footer::new("encounters-list-footer", window, cx);
    let lines = root.app.encounters.list_footer(&history.frame);
    let empty = matches!(*body, Body::Empty { .. });
    let issues_open = root.pages.encounters.issues_open;
    let mut actions = Vec::new();
    if !empty {
        actions.push(
            kit::Button::secondary("encounters-new", "New encounter")
                .opens_form()
                .icon(icons::ADD)
                .blocked(header.new_blocked)
                .on_click(on_page(cx, |page, _, _, _| page.new_encounter()))
                .into(),
        );
        actions.push(
            kit::Button::quiet("encounters-new-group", "New group")
                .opens_form()
                .icon(icons::ADD)
                .blocked(header.group_blocked)
                .hint(Encounters::new_group_hint())
                .on_click(on_page(cx, |page, _, _, _| page.new_group()))
                .into(),
        );
    }
    let reload = kit::title::Reload::new(
        "encounters-reload",
        "Read encounters and fights from disk again",
        header.reload_blocked,
        on_page(cx, |page, ctx, active, campaigns| {
            page.reload_from_disk(ctx, active, campaigns)
        }),
    );
    // The ledger scrolls in its own column, whose place the window keeps; the pane does not
    // scroll around it.
    let ledger = matches!(*body, Body::Ledger(_));
    let content: AnyElement = match &*body {
        Body::Reading => kit::h_flex()
            .gap(S)
            .child(small_icon(icons::BUSY, colors().muted))
            .child(kit::text(
                Type::Body,
                colors().muted,
                "Reading this campaign…",
            ))
            .into_any_element(),
        Body::Nothing => div().into_any_element(),
        Body::Empty { issues } => kit::v_flex()
            .children(issues_block(issues, issues_open, cx))
            .child(crate::gui::pages::page_empty(
                crate::Page::Encounters,
                icons::ENCOUNTERS,
                "No encounters yet",
                None,
                kit::empty::steps([
                    kit::Button::primary("encounters-first", "New encounter")
                        .opens_form()
                        .icon(icons::ADD)
                        .blocked(header.new_blocked)
                        .name("Create a first encounter")
                        .on_click(on_page(cx, |page, _, _, _| page.new_encounter())),
                    kit::Button::quiet("encounters-first-group", "New group")
                        .opens_form()
                        .icon(icons::ADD)
                        .blocked(header.group_blocked)
                        .hint(Encounters::new_group_hint())
                        .on_click(on_page(cx, |page, _, _, _| page.new_group())),
                ]),
            ))
            .into_any_element(),
        Body::Ledger(ledger) => ledger_body(root, &revised, ledger, window, cx),
    };
    let scope = kit::UndoScope::new("encounters-list");
    let mut pane = kit::Pane::form("encounters-list", &scope)
        .child(content)
        .messages(footer(history, &scope, lines, cx));
    if ledger {
        pane = pane.fixed();
    }
    kit::v_flex()
        .size_full()
        .child(kit::title::with_reload(
            "Encounters",
            header.context.map(Into::into),
            actions,
            Some(reload),
        ))
        .child(div().flex_1().min_h_0().child(pane))
        .into_any_element()
}

/// The content issues (`content_issue_count`): a disclosure in the warning icon and colour,
/// `N content issues to repair`, closed until the DM opens it; each issue under it.
fn issues_block(issues: &[String], open: bool, cx: &mut Context<SplatRoot>) -> Option<Div> {
    (!issues.is_empty()).then(|| {
        kit::v_flex()
            .child(
                kit::Section::new("encounters-issues", content_issue_count(issues.len()), open)
                    .warning()
                    .on_toggle(kit::on_edit(cx, |root, open: &bool| {
                        root.pages.encounters.issues_open = *open;
                    }))
                    .children(issues.iter().map(|issue| reason(issue.clone()))),
            )
            .child(kit::gap(S))
    })
}

/// The words in the last ledger, by type. Each build marks the ones it still draws.
/// A change of scale or rem size starts with an empty table.
#[derive(Default)]
struct Widths {
    words: HashMap<Type, HashMap<String, (Pixels, bool)>>,
}

struct Measure<'a> {
    window: &'a Window,
    widths: &'a mut Widths,
    measured: bool,
}

impl Measure<'_> {
    fn width(&mut self, ty: Type, words: &str) -> Pixels {
        let table = self.widths.words.entry(ty).or_default();
        if let Some((width, used)) = table.get_mut(words) {
            *used = true;
            return *width;
        }
        let width = kit::measure::width(self.window, ty, words);
        table.insert(words.to_owned(), (width, true));
        self.measured = true;
        width
    }

    fn end_row(&mut self) {
        if std::mem::take(&mut self.measured) {
            work(|work| work.measured += 1);
        }
    }
}
/// The ledger's column as the window keeps it (`State::ledger`): its blocks in order, and the
/// widths its rows share. The blocks are listed again only when the ledger, the search's result
/// or an open section changed, and the widths are measured again only when the ledger or the
/// display's scale did. A quiet frame lists and measures nothing, and GPUI's list makes only
/// the blocks in view.
pub(crate) struct LedgerColumn {
    body: Revised<Arc<Body>>,
    found: Revised<Arc<LedgerFound>>,
    words: String,
    layout: Layout,
    /// The display's scale and rem size the widths were measured at.
    scale: (f32, Pixels),
    /// The blocks' objects, listed with them: a row's run, encounter or group by its file; a
    /// heading, a reason or an unread file is no object (`row_id`).
    index: Rc<kit::RowIndex>,
    columns: Rc<Columns>,
    widths: Widths,
    list: gpui::ListState,
}

impl LedgerColumn {
    /// What the row at block `at` does: Enter's action, if it can act, and the items of its
    /// menu. `None` for a block that is no row.
    fn row_at(&self, at: usize) -> Option<(Option<ListAction>, Vec<RowItem>)> {
        let Body::Ledger(ledger) = &**self.body else {
            return None;
        };
        Some(match *self.layout.blocks.get(at)? {
            Slot::Run(at) => {
                let row = &ledger.in_progress[at];
                let enter = match row.open {
                    Some(_) => Some(ListAction::BackToRun),
                    None => row
                        .blocked
                        .is_none()
                        .then(|| ListAction::Resume(row.path.clone())),
                };
                (enter, run_items(row))
            }
            Slot::ReadyRow(at) => {
                let row = &ledger.ready[at];
                (
                    Some(ListAction::Edit(row.note.path().to_owned())),
                    ready_items(row),
                )
            }
            Slot::Group(set, at) => {
                let row = &ledger.groups[set].rows[at];
                let enter = row
                    .blocked
                    .is_none()
                    .then(|| ListAction::OpenGroup(row.note.path().to_owned()));
                (enter, group_items(row))
            }
            Slot::Past(session, at) => {
                let row = &ledger.history.sessions[session].1[at];
                (
                    Some(ListAction::ReadHistory(row.path.clone())),
                    past_items(row),
                )
            }
            _ => return None,
        })
    }

    /// Whether the column lists a row named `name`, in view or not (for a test).
    #[cfg(test)]
    pub(crate) fn lists(&self, name: &str) -> bool {
        (0..self.layout.blocks.len()).any(|at| self.name_at(at) == Some(name))
    }

    /// The name of the row at block `at`, if it is a row (for a test).
    #[cfg(test)]
    fn name_at(&self, at: usize) -> Option<&str> {
        let Body::Ledger(ledger) = &**self.body else {
            return None;
        };
        let history = &ledger.history;
        Some(match *self.layout.blocks.get(at)? {
            Slot::Run(at) => &ledger.in_progress[at].name,
            Slot::ReadyRow(at) => &ledger.ready[at].name,
            Slot::Group(set, at) => &ledger.groups[set].rows[at].name,
            Slot::Past(session, at) => &history.sessions[session].1[at].name,
            _ => return None,
        })
    }

    /// The active row of `keys` (the ledger's): its block and its name (for a test).
    #[cfg(test)]
    pub(crate) fn active(&self, keys: &kit::KeyList) -> Option<(usize, String)> {
        let at = keys.active(self.layout.blocks.len())?;
        Some((at, self.name_at(at)?.to_owned()))
    }

    /// The block at the top of the view (for a test).
    #[cfg(test)]
    pub(crate) fn top(&self) -> usize {
        self.list.logical_scroll_top().item_ix
    }
}

/// What the ledger's column cost, for a test: the blocks made (`made`), the rows measured
/// (`measured`), the rows visited while filtering (`visited`), the block lists made (`listed`)
/// and the session links made (`links`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct LedgerWork {
    pub made: usize,
    pub measured: usize,
    pub visited: usize,
    pub listed: usize,
    pub links: usize,
}

#[cfg(test)]
thread_local! {
    pub(crate) static LEDGER_WORK: std::cell::Cell<LedgerWork> =
        std::cell::Cell::new(LedgerWork::default());
}

/// Count `step` in the test's `LEDGER_WORK`.
#[cfg(test)]
fn work(step: impl FnOnce(&mut LedgerWork)) {
    LEDGER_WORK.with(|cell| {
        let mut now = cell.get();
        step(&mut now);
        cell.set(now);
    });
}

#[cfg(not(test))]
fn work(_: impl FnOnce(&mut LedgerWork)) {}

/// Keep the selected recap through clock ticks and unrelated plan edits. A read
/// of the saved fights invalidates it even when the same file stays selected.
pub(super) struct HistoryRecap {
    revision: crate::design::memo::Revision,
    rule_key: Option<(u64, bool, bool, Option<&'static str>)>,
    pub(super) read: Result<ReadRun, String>,
}

fn ledger_body(
    root: &mut SplatRoot,
    body: &Revised<Arc<Body>>,
    ledger: &Ledger,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    use kit::RowIds as _;
    let state = &mut root.pages.encounters;
    let reading = root
        .app
        .encounters
        .take_history_reveal()
        .map(|path| format!("run:{}", path.display()));
    let opened = reading.is_some();
    if let Some(id) = &reading {
        root.app.encounter_search_origin = None;
        root.app.encounter_section = Section::History;
        if state
            .ledger
            .as_ref()
            .is_none_or(|kept| kept.index.row_of(id).is_none())
        {
            state.search.clear();
        }
    }
    let words = state.search.clone();
    if words.trim().is_empty() {
        if let Some(origin) = root.app.encounter_search_origin.take() {
            root.app.encounter_section = origin;
        }
    } else if !opened
        && state
            .ledger
            .as_ref()
            .is_none_or(|kept| kept.words.trim().is_empty())
    {
        root.app.encounter_search_origin = Some(root.app.encounter_section);
    }
    let found = root.app.encounters.ledger_search(&words);
    let scale = (window.scale_factor(), window.rem_size());
    let kept = state.ledger.as_ref();
    let same_body = kept.is_some_and(|kept| kept.body.revision() == body.revision());
    let changed_query = kept.is_some_and(|kept| kept.words != words);
    let changed_tab = kept.is_some_and(|kept| kept.layout.section != root.app.encounter_section);
    let same = !changed_query
        && same_body
        && kept.is_some_and(|kept| {
            kept.found.revision() == found.revision()
                && kept.layout.section == root.app.encounter_section
        });
    let campaign = root.app.campaigns.active_id();
    let place = |section| {
        kit::PlaceKey::new("encounters-ledger", campaign)
            .view(&(section, words.trim().to_lowercase()))
    };
    if !same || kept.is_some_and(|kept| kept.scale != scale) {
        let mut widths = state
            .ledger
            .as_mut()
            .filter(|kept| kept.scale == scale)
            .map(|kept| std::mem::take(&mut kept.widths))
            .unwrap_or_default();
        let kept = state.ledger.as_ref();
        let columns = match kept {
            Some(kept) if same_body && kept.scale == scale => kept.columns.clone(),
            _ => Rc::new(columns(window, ledger, &mut widths)),
        };
        work(|work| work.listed += 1);
        let layout = slots(
            ledger,
            &found,
            root.app.encounter_section,
            changed_query && !opened && !words.trim().is_empty(),
        );
        root.app.encounter_section = layout.section;
        let index = Rc::new(kit::RowIndex::new(
            layout.blocks.iter().map(|slot| row_id(*slot, ledger)),
        ));
        let count = layout.blocks.len();
        root.pages.lists.rebuilt(&place(layout.section));
        let list = match state.ledger.take() {
            Some(kept) => {
                let old = kept.list.item_count();
                kept.list.splice(0..old, count);
                kept.list
            }
            None => gpui::ListState::new(count, gpui::ListAlignment::Top, px(400.0)),
        };
        state.ledger = Some(LedgerColumn {
            body: body.clone(),
            found: found.clone(),
            words: words.clone(),
            layout,
            scale,
            index,
            widths,
            columns,
            list,
        });
    }
    let kept = state
        .ledger
        .as_ref()
        .expect("the ledger column was just kept");
    let blocks = kept.layout.blocks.clone();
    let first = kept.layout.first;
    let pinned = (kept.layout.section, kept.layout.counts);
    let paused = kept.layout.paused.map(|(count, first)| {
        let run = row_id(Slot::Run(first), ledger);
        kit::button::inset_toolbar(
            kit::Button::quiet("show-paused", format!("Show {count} fights in progress"))
                .density(Density::Read)
                .icon(icons::RUN)
                .on_click(kit::clicked(cx, move |root| {
                    select_section(root, Section::Ready);
                    root.pages.encounters.selections[Section::Ready as usize] = run.clone();
                })),
        )
    });
    let columns = kept.columns.clone();
    let natural = columns.natural;
    let list = kept.list.clone();
    let count = blocks.len();
    let keys = ledger_keys(count);
    root.pages
        .lists
        .keep(&place(root.app.encounter_section), &list, count, |at| {
            blocks
                .get(at)
                .map(|slot| kit::RowKey::of(&slot.block(ledger)))
        });
    let restore = changed_tab
        .then(|| state.selections[root.app.encounter_section as usize].clone())
        .flatten();
    if let Some(at) = reading
        .as_deref()
        .or(restore.as_deref())
        .and_then(|id| kept.index.row_of(id))
    {
        keys.set_active(root, at);
    }
    let entity = cx.entity();
    let drawn = Arc::clone(body);
    let visible = blocks.clone();
    let ledger_list = keys.measured(
        "encounters-ledger",
        "Encounters, groups and fights",
        root,
        &list,
        move |at, _, app| {
            let (Body::Ledger(ledger), Some(slot)) = (&*drawn, visible.get(at).copied()) else {
                return div().into_any_element();
            };
            work(|work| work.made += 1);
            entity.update(app, |root, cx| block(root, ledger, slot, at, &columns, cx))
        },
        cx,
    );
    // Keys::measured follows the row by file before either pane reads the selection.
    if keys.active(root).is_none()
        && let Some(at) = first
    {
        keys.set_active(root, at);
    }
    let selected = keys.active(root);
    let slot = selected.map(|at| blocks[at]);
    let owner = slot.and_then(|slot| row_id(slot, ledger));
    let state = &mut root.pages.encounters;
    state.selections[root.app.encounter_section as usize] = owner.clone();
    if let Some(Slot::Past(session, i)) = slot
        && ledger.history.sessions[session].1[i].read.is_none()
    {
        let row = &ledger.history.sessions[session].1[i];
        let revision = root.app.encounters.saved_runs_revision();
        if state.detail_owner != owner
            || state
                .history_recap
                .as_ref()
                .is_none_or(|kept| kept.revision != revision)
        {
            state.history_recap = Some(HistoryRecap {
                revision,
                rule_key: None,
                read: root.app.encounters.history_recap(row),
            });
        }
        let timeline = &root.app.timeline;
        let key = (
            timeline.changes(),
            timeline.unsaved() && timeline.moved_under_edit.is_some(),
            row.template.is_some(),
            row.continue_blocked,
        );
        if let Some(recap) = &mut state.history_recap
            && recap.rule_key != Some(key)
        {
            if let Ok(read) = &mut recap.read {
                splat_encounters_ui::encounters::Encounters::update_recap(read, row, timeline);
            }
            recap.rule_key = Some(key);
        }
    } else {
        state.history_recap = None;
    }
    if state.detail_owner != owner || opened {
        state.loot_source = None;
        state.detail_owner = owner;
        state.detail_scroll = gpui::ScrollHandle::new();
    }
    let room = state.ledger_room.clone();
    let list_width = state.list_width.clone();
    let Some(width) = room.get() else {
        return div()
            .size_full()
            .relative()
            .child(super::common::room_probe(room))
            .into_any_element();
    };
    let scroll = state.detail_scroll.clone();
    let details = kit::target(
        div()
            .size_full()
            .child(details::pane(root, ledger, slot, &scroll, window, cx)),
        "Selected encounter pane",
    );
    let left = kit::v_flex()
        .size_full()
        .relative()
        .child(super::common::room_probe(list_width))
        .child(search_line(&words, &keys, cx))
        .child(tabs(pinned.0, pinned.1, cx))
        .children(paused)
        .child(div().flex_1().min_h_0().child(ledger_list));
    let panes = if width < LEDGER_COLUMNS {
        // Keep the same ceiling through a search. A short ledger leaves more room
        // for the selected roster, and long or wrapped rows can still scroll.
        let search = Density::Read.control() + M;
        let tabs = Density::Read.control() + S * 2.0;
        let height = search + tabs + (Density::Scan.row() + M) * count.max(1) as f32;
        kit::v_flex()
            .size_full()
            .child(
                div()
                    .h(height)
                    .max_h(gpui::relative(0.5))
                    .flex_none()
                    .child(kit::KeyList::menu_room(left)),
            )
            .child(kit::rule())
            .child(div().flex_1().min_h_0().pt(S).child(details))
            .into_any_element()
    } else {
        let max = (width - theme::PANEL_MIN_WIDTH).min(theme::LIST_MEASURE);
        let size = kit::ListSize::new(
            kit::edge::ENCOUNTERS,
            (width * 0.56).max(natural).min(max),
            theme::PANEL_MIN_WIDTH..max,
        );
        kit::ListDetail::new("encounters-columns", size, left)
            .detail(details)
            .into_any_element()
    };
    kit::tabs::scope(
        div()
            .size_full()
            .relative()
            .child(super::common::room_probe(room))
            .child(panes),
        TABS,
    )
    .into_any_element()
}

/// Two readable panes and the space between them. Use this for the panel default too.
pub(super) const LEDGER_COLUMNS: Pixels =
    px(crate::design::PANEL_MIN_WIDTH * 2.0 + crate::design::L);

/// The ledger's object on the block `slot`: a run by its file (in progress or ended: one file
/// is one run), an encounter or a group by its note's path. A heading, a reason, a gap and an
/// unread file are no object, so the arrows pass over them.
fn row_id(slot: Slot, ledger: &Ledger) -> Option<SharedString> {
    let history = &ledger.history;
    let id = match slot {
        Slot::Run(at) => format!("run:{}", ledger.in_progress[at].path.display()),
        Slot::Past(session, at) => {
            format!("run:{}", history.sessions[session].1[at].path.display())
        }
        Slot::ReadyRow(at) => format!("encounter:{}", ledger.ready[at].note.path()),
        Slot::Group(set, at) => format!("group:{}", ledger.groups[set].rows[at].note.path()),
        _ => return None,
    };
    Some(id.into())
}

/// The ledger's keys (`kit::Keys`): the arrows walk its rows of runs, encounters and groups;
/// Enter does a row's first action (Resume or the run, Edit, the group's Edit, Open); the row
/// menu holds the items of the row's ⋯ menu, and Delete removes the row's file. A key finds
/// its row by its object, in the blocks as they were last listed.
fn ledger_keys(count: usize) -> kit::Keys<SplatRoot> {
    kit::Keys::new(
        count,
        10,
        |root: &mut SplatRoot| &mut root.pages.encounters.ledger_keys,
        |root: &mut SplatRoot, at, _, cx| {
            let column = root.pages.encounters.ledger.as_ref();
            let Some(action) = column.and_then(|column| column.row_at(at)?.0) else {
                return;
            };
            with_page(root, |page, _, active, campaigns| {
                page.list_act(action, active, campaigns);
            });
            cx.notify();
        },
    )
    .rows_with_controls(
        |root: &mut SplatRoot| {
            root.pages
                .encounters
                .ledger
                .as_ref()
                .map(|column| column.index.clone())
                .unwrap_or_default()
        },
        |root: &mut SplatRoot, id| {
            use kit::RowIds as _;
            let Some(column) = root.pages.encounters.ledger.as_ref() else {
                return Vec::new();
            };
            column
                .index
                .row_of(id)
                .and_then(|at| column.row_at(at))
                .map(|(_, items)| row_commands(items))
                .unwrap_or_default()
        },
    )
}

/// One item of a ledger row's menu: the row's ⋯ menu and the key list's row menu are both made
/// from it, so they cannot differ.
struct RowItem {
    words: &'static str,
    shortcut: Option<LedgerKey>,
    action: ListAction,
    /// Why it cannot act now, said in its place.
    blocked: Option<&'static str>,
    /// It removes the row's file: the Delete key does it, and it shows the remove icon.
    removes: bool,
}

impl RowItem {
    fn new(words: &'static str, action: ListAction) -> Self {
        Self {
            words,
            shortcut: None,
            action,
            blocked: None,
            removes: false,
        }
    }

    fn blocked(mut self, reason: Option<&'static str>) -> Self {
        self.blocked = reason;
        self
    }

    fn key(mut self, key: LedgerKey) -> Self {
        self.shortcut = Some(key);
        self
    }

    fn removes(mut self) -> Self {
        self.removes = true;
        self
    }
}

/// `items` as the row's ⋯ menu.
fn menu_items(items: Vec<RowItem>, cx: &mut Context<SplatRoot>) -> Vec<kit::MenuItem> {
    items
        .into_iter()
        .enumerate()
        .map(|(at, item)| {
            let key = item.shortcut;
            let menu = kit::MenuItem::new(item.words)
                .blocked(item.blocked)
                .on_click(act(cx, item.action));
            let menu = if let Some(key) = key {
                menu.key(key.hint())
            } else {
                menu
            };
            if item.removes {
                let menu = menu.removal();
                if at > 0 { menu.rule_before() } else { menu }
            } else {
                menu
            }
        })
        .collect()
}

/// `items` as the key list's row commands.
fn row_commands(items: Vec<RowItem>) -> Vec<kit::RowCommand<SplatRoot>> {
    items
        .into_iter()
        .map(|item| {
            let action = item.action;
            let run = move |root: &mut SplatRoot, _: &mut Window, cx: &mut Context<SplatRoot>| {
                with_page(root, |page, _, active, campaigns| {
                    page.list_act(action.clone(), active, campaigns);
                });
                cx.notify();
            };
            let command = if item.removes {
                kit::RowCommand::keyed(kit::RowAction::Delete, item.words, run)
            } else if matches!(item.shortcut, Some(LedgerKey::Start)) {
                kit::RowCommand::keyed(kit::RowAction::Alternate, item.words, run)
            } else {
                kit::RowCommand::menu(item.words, run)
            };
            command.blocked(item.blocked)
        })
        .collect()
}

fn run_items(row: &RunRow) -> Vec<RowItem> {
    let mut items = Vec::new();
    if let Some((path, blocked)) = &row.start_another {
        items.push(
            RowItem::new(
                crate::encounters::START_ANOTHER_FIGHT,
                ListAction::Run(path.clone()),
            )
            .blocked(*blocked),
        );
    }
    if let Some(blocked) = row.delete {
        items.push(
            RowItem::new(
                "Delete the saved fight",
                ListAction::Delete(row.path.clone()),
            )
            .blocked(blocked)
            .removes(),
        );
    }
    items
}

enum LedgerKey {
    Edit,
    Start,
}

impl LedgerKey {
    fn hint(&self) -> String {
        match self {
            Self::Edit => "Enter".into(),
            Self::Start => kit::key_list::ALTERNATE_KEY.keys(),
        }
    }
}

fn ready_items(row: &ReadyRow) -> Vec<RowItem> {
    let mut items = vec![
        RowItem::new("Start fight", ListAction::Run(row.note.path().to_owned()))
            .key(LedgerKey::Start)
            .blocked(row.start_blocked),
        RowItem::new(
            "Edit encounter",
            ListAction::Edit(row.note.path().to_owned()),
        )
        .key(LedgerKey::Edit),
    ];
    items.extend(ready_more(row));
    items
}

/// The detail pane already offers Edit beside its menu.
fn ready_more(row: &ReadyRow) -> Vec<RowItem> {
    vec![
        RowItem::new("Duplicate", ListAction::Duplicate(row.note.clone())),
        // Where Remove cannot act, it says why in its place (T6).
        RowItem::new(
            "Delete encounter",
            ListAction::RemoveEncounter(row.note.clone()),
        )
        .blocked(row.remove_blocked)
        .removes(),
    ]
}

fn group_items(row: &GroupRow) -> Vec<RowItem> {
    let mut items = vec![
        RowItem::new(
            "Edit group",
            ListAction::OpenGroup(row.note.path().to_owned()),
        )
        .key(LedgerKey::Edit)
        .blocked(row.blocked),
    ];
    items.extend(group_more(row));
    items
}

fn group_more(row: &GroupRow) -> Vec<RowItem> {
    vec![
        RowItem::new("Duplicate", ListAction::Duplicate(row.note.clone())).blocked(row.blocked),
        RowItem::new("Delete group", ListAction::RemoveGroup(row.note.clone()))
            .blocked(row.blocked)
            .removes(),
    ]
}

fn past_items(row: &PastRow) -> Vec<RowItem> {
    let mut items = Vec::new();
    if let Some((path, blocked)) = &row.template {
        items.push(
            RowItem::new(
                crate::encounters::START_ANOTHER_FIGHT,
                ListAction::Run(path.clone()),
            )
            .blocked(*blocked),
        );
    }
    items.extend(past_more(row));
    items
}

fn past_more(row: &PastRow) -> Vec<RowItem> {
    let mut items = Vec::new();
    if let Some((path, _)) = &row.template {
        items.push(RowItem::new(
            "Edit encounter",
            ListAction::Edit(path.clone()),
        ));
        if let Some(id) = row.keep_ready {
            items.push(RowItem::new("Keep in Ready", ListAction::KeepReady(id)));
        }
    }
    items.push(
        RowItem::new(
            "Delete the saved fight",
            ListAction::Delete(row.path.clone()),
        )
        .blocked(row.delete_blocked)
        .removes(),
    );
    items
}

pub(super) use crate::EncounterSection as Section;

#[derive(Clone, Copy, Debug)]
enum Slot {
    Issues,
    InProgress(usize),
    InProgressReason,
    Divider,
    Run(usize),
    UnreadFile(usize),
    Heading,
    Empty(&'static str),
    ReadyRow(usize),
    Set {
        at: usize,
        count: usize,
        first: bool,
    },
    Group(usize, usize),
    HistoryReason,
    Session {
        at: usize,
        count: usize,
        first: bool,
    },
    Past(usize, usize),
    Unreadables(usize),
    Unreadable(usize),
}

impl Slot {
    fn block<'a>(&self, ledger: &'a Ledger) -> Block<'a> {
        match *self {
            Self::Issues => Block::Named("issues"),
            Self::InProgress(_) => Block::Named("in-progress"),
            Self::InProgressReason => Block::Named("in-progress-reason"),
            Self::Run(at) => Block::Run(&ledger.in_progress[at].path),
            Self::UnreadFile(at) => Block::UnreadFile(&ledger.unread[at].path),
            Self::Divider => Block::Named("divider"),
            Self::Heading => Block::Named("columns"),
            Self::Empty(_) => Block::Named("empty"),
            Self::ReadyRow(at) => Block::Ready(ledger.ready[at].note.path()),
            Self::Set { at, .. } => Block::Set(&ledger.groups[at].title),
            Self::Group(set, at) => Block::Group(ledger.groups[set].rows[at].note.path()),
            Self::HistoryReason => Block::Named("history"),
            Self::Session { at, .. } => Block::Session(&ledger.history.sessions[at].0),
            Self::Past(session, at) => Block::Past(&ledger.history.sessions[session].1[at].path),
            Self::Unreadables(_) => Block::Named("history-unreadable"),
            Self::Unreadable(at) => Block::PastUnreadFile(&ledger.unread[at].path),
        }
    }
}

const SECTIONS: [Section; 3] = [Section::Ready, Section::Groups, Section::History];

struct Layout {
    section: Section,
    counts: [usize; 3],
    paused: Option<(usize, usize)>,
    blocks: Rc<[Slot]>,
    first: Option<usize>,
}

fn slots(
    ledger: &Ledger,
    found: &LedgerFound,
    mut section: Section,
    search_changed: bool,
) -> Layout {
    let mut slots = Vec::new();
    if !ledger.issues.is_empty() {
        slots.push(Slot::Issues);
    }
    let mut runs = Vec::new();
    let mut unread = Vec::new();
    let mut ready = Vec::new();
    let mut groups = Vec::new();
    let mut past = Vec::new();
    for &row in found {
        work(|work| work.visited += 1);
        match row {
            LedgerRow::Run(at) => runs.push(Slot::Run(at)),
            LedgerRow::Unread(at) => unread.push(at),
            LedgerRow::Ready(at) => ready.push(Slot::ReadyRow(at)),
            LedgerRow::Group(set, at) => groups.push((set, at)),
            LedgerRow::Past(session, at) => past.push((session, at)),
        }
    }
    let counts = [ready.len(), groups.len(), past.len()];
    if search_changed
        && counts[section as usize] == 0
        && let Some(first) = SECTIONS.into_iter().find(|tab| counts[*tab as usize] > 0)
    {
        section = first;
    }
    let paused = if let [Slot::Run(first), _, ..] = runs.as_slice()
        && section != Section::Ready
    {
        let paused = Some((runs.len(), *first));
        runs.clear();
        paused
    } else {
        None
    };
    if !runs.is_empty() || ledger.in_progress_reason.is_some() || !unread.is_empty() {
        slots.push(Slot::InProgress(runs.len()));
        if ledger.in_progress_reason.is_some() {
            slots.push(Slot::InProgressReason);
        }
        slots.extend(runs);
        slots.extend(unread.iter().copied().map(Slot::UnreadFile));
        slots.push(Slot::Divider);
    }
    // The run folder fault affects both lists even while History is hidden.
    if ledger.history.unread_folder && section != Section::History {
        slots.push(Slot::HistoryReason);
    }
    match section {
        Section::Ready => {
            if ledger.played && ledger.ready.is_empty() {
                slots.push(Slot::Empty(
                    "Played encounters are in History. Choose Keep in Ready to reuse one.",
                ));
            }
            if ledger.ready.is_empty() {
                slots.push(Slot::Empty("No ready encounters. Choose New encounter."));
            } else if ready.is_empty() {
                slots.push(Slot::Empty(crate::design::no_matches!("encounters")));
            } else {
                slots.push(Slot::Heading);
                slots.extend(ready);
            }
        }
        Section::Groups => {
            if groups.is_empty() {
                slots.push(Slot::Empty(if ledger.groups.is_empty() {
                    "No groups yet. Choose New group."
                } else {
                    crate::design::no_matches!("groups")
                }));
            }
            if !groups.is_empty() {
                slots.push(Slot::Heading);
            }
            for (i, rows) in groups.chunk_by(|a, b| a.0 == b.0).enumerate() {
                slots.push(Slot::Set {
                    at: rows[0].0,
                    count: rows.len(),
                    first: i == 0,
                });
                slots.extend(rows.iter().map(|&(set, row)| Slot::Group(set, row)));
            }
        }
        Section::History => {
            if ledger.history.reason.is_some() {
                slots.push(Slot::HistoryReason);
            } else if past.is_empty() && unread.is_empty() {
                slots.push(Slot::Empty(crate::design::no_matches!("fights")));
            }
            for (i, rows) in past.chunk_by(|a, b| a.0 == b.0).enumerate() {
                slots.push(Slot::Session {
                    at: rows[0].0,
                    count: rows.len(),
                    first: i == 0,
                });
                slots.extend(rows.iter().map(|&(session, run)| Slot::Past(session, run)));
            }
            if !unread.is_empty() {
                slots.push(Slot::Unreadables(unread.len()));
                slots.extend(unread.into_iter().map(Slot::Unreadable));
            }
        }
    }
    let first = slots
        .iter()
        .position(|slot| matches!(slot, Slot::ReadyRow(_) | Slot::Group(..) | Slot::Past(..)))
        .or_else(|| slots.iter().position(|slot| matches!(slot, Slot::Run(_))));
    Layout {
        section,
        counts,
        paused,
        blocks: slots.into(),
        first,
    }
}

const TABS: &str = "encounters-sections";

fn select_section(root: &mut SplatRoot, section: Section) {
    root.app.encounter_search_origin = None;
    root.app.encounter_section = section;
    root.pages.encounters.ledger_keys.reset();
}

fn tabs(section: Section, counts: [usize; 3], cx: &mut Context<SplatRoot>) -> Div {
    let choices = SECTIONS
        .map(Section::label)
        .into_iter()
        .zip(counts)
        .map(|(name, count)| {
            let label = if count == 0 {
                name.to_owned()
            } else {
                format!("{name} {}", crate::design::grouped_number(count))
            };
            (name, label)
        });
    let tabs = kit::Segmented::keyed(TABS, choices, section as usize)
        .on_select(kit::on_edit(cx, |root: &mut SplatRoot, at: &usize| {
            select_section(root, SECTIONS[*at])
        }));
    kit::v_flex().pt(S).pb(S).child(tabs).child(kit::rule())
}

/// A block of the ledger by its identity: a heading by its name, a row by its file, a history
/// run by its file. Made into a row key only when the list's place asks for it.
#[derive(Hash)]
enum Block<'a> {
    Named(&'static str),
    Run(&'a std::path::Path),
    Ready(&'a str),
    Set(&'a str),
    Group(&'a str),
    Session(&'a str),
    Past(&'a std::path::Path),
    /// A file of the run folder that does not read, beside In progress.
    UnreadFile(&'a std::path::Path),
    /// The same file in History's Unreadable group.
    PastUnreadFile(&'a std::path::Path),
}

/// A file of the run folder that does not read (#1165): its short words, the reader's whole
/// diagnostic on hover, and Show file.
fn unread_file(file: &crate::encounter_run::UnreadRunFile) -> kit::Message {
    let mut message = kit::Message::new(kit::Tone::Warning, SharedString::from(file.words.clone()))
        .small()
        .whole(
            unread_id(file, "words"),
            SharedString::from(file.detail.clone()),
        );
    if file.path.is_absolute() {
        message = message
            .action(kit::OpenFile::Show(file.path.to_path_buf()).link(unread_id(file, "show")));
    }
    message
}

/// An id of a part of `file`'s row, from its path (`unread_file`).
pub(super) fn unread_id(
    file: &crate::encounter_run::UnreadRunFile,
    part: &'static str,
) -> ElementId {
    ElementId::NamedChild(
        std::sync::Arc::new(ElementId::Path(file.path.clone())),
        part.into(),
    )
}

/// Shared edges for the figures in a section. The name and summary take what remains.
struct Columns {
    natural: Pixels,
    xp: Pixels,
    rating: Pixels,
    members: Pixels,
}

fn columns(window: &Window, ledger: &Ledger, widths: &mut Widths) -> Columns {
    let mut measure = Measure {
        window,
        widths,
        measured: false,
    };
    let mut name = Pixels::ZERO;
    let mut xp = measure.width(Type::Label, "XP");
    let mut rating = measure.width(Type::Label, "DIFFICULTY");
    let mut members = measure.width(Type::Label, "MEMBERS");
    for row in &ledger.ready {
        name = name.max(measure.width(Type::Body, &row.name));
        xp = xp.max(measure.width(Type::Body, row.xp.as_deref().unwrap_or("—")));
        rating = rating.max(measure.width(Type::Body, row.difficulty.unwrap_or("—")));
        measure.end_row();
    }
    for row in ledger.groups.iter().flat_map(|set| &set.rows) {
        name = name.max(measure.width(Type::Body, &row.name));
        xp = xp.max(measure.width(Type::Body, row.xp.as_deref().unwrap_or("—")));
        members = members.max(measure.width(Type::Small, &row.members));
        measure.end_row();
    }
    for table in widths.words.values_mut() {
        table.retain(|_, (_, used)| std::mem::take(used));
    }
    Columns {
        natural: name.ceil() + xp + rating.max(members) + kit::IconButton::SIZE + L * 6.0,
        xp: xp.ceil() + S,
        rating: rating.ceil() + S,
        members: members.ceil() + S,
    }
}

fn heading(section: Section, columns: &Columns, compact: bool) -> Div {
    let group = section == Section::Groups;
    let c = colors();
    kit::h_flex()
        .px(S)
        .pb(XS)
        .gap(S)
        .child(
            kit::text(
                Type::Label,
                c.muted,
                if group { "Group" } else { "Encounter" },
            )
            .flex_1(),
        )
        .child(
            kit::text(Type::Label, c.muted, "XP")
                .w(columns.xp)
                .text_right(),
        )
        .children((!compact).then(|| {
            kit::text(
                Type::Label,
                c.muted,
                if group { "Members" } else { "Difficulty" },
            )
            .w(if group {
                columns.members
            } else {
                columns.rating
            })
            .text_right()
        }))
        .child(div().w((kit::IconButton::SIZE + S) * if group { 2.0 } else { 3.0 } - S))
}

fn block(
    root: &mut SplatRoot,
    ledger: &Ledger,
    slot: Slot,
    at: usize,
    columns: &Columns,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let state = &root.pages.encounters;
    let layout = &state.ledger.as_ref().expect("the listed ledger").layout;
    let compact = state
        .list_width
        .get()
        .is_some_and(|w| w < theme::PANEL_MIN_WIDTH + columns.rating + columns.xp);
    let keys = ledger_keys(layout.blocks.len());
    let chosen = state.ledger_keys.active(layout.blocks.len()) == Some(at);
    let row = |name: &str, cx: &mut Context<SplatRoot>| {
        let keys = keys.clone();
        kit::Row::new(("encounters-item", at), format!("Select {name}"))
            .listed(keys.listed())
            .height(Density::Scan.row() + M)
            .grows()
            .selected(chosen)
            .on_click(cx.listener(move |root: &mut SplatRoot, _, window, cx| {
                keys.set_active(root, at);
                root.pages.encounters.ledger_keys.focus(window, cx);
                cx.notify();
            }))
    };
    let menu = |path: &str, name: &str, items, cx: &mut Context<SplatRoot>| {
        row_menu(
            ElementId::Name(format!("menu:{path}").into()),
            name,
            menu_items(items, cx),
        )
    };
    let xp = |words: &Option<String>| {
        kit::text(
            Type::Body,
            c.muted,
            words.clone().unwrap_or_else(|| "—".into()),
        )
        .text_right()
        .w(columns.xp)
        .flex_none()
    };
    match slot {
        Slot::Issues => issues_block(&ledger.issues, state.issues_open, cx)
            .unwrap_or_else(div)
            .into_any_element(),
        Slot::InProgress(count) => {
            let mut heading = kit::text::group_label("In progress", count);
            if let Some(order) = ledger.in_progress_order {
                heading = heading.child(kit::text(Type::Group, c.muted, format!("· {order}")));
            }
            div().pb(XS).child(heading).into_any_element()
        }
        Slot::InProgressReason => {
            reason(ledger.in_progress_reason.clone().unwrap_or_default()).into_any_element()
        }
        Slot::Run(i) => {
            let run = &ledger.in_progress[i];
            let key = run.path.to_string_lossy();
            let title = kit::v_flex()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .child(kit::text::lines(Type::Body, c.text, run.name.clone(), 2));
            let detail = detail_line(&run.detail, run.open.is_none())
                .id(("run-detail", i))
                .with_tooltip(run.detail.clone());
            let actions = kit::h_flex()
                .flex_none()
                .gap(S)
                .child(resume(run, "resume", cx))
                .children(run.edit.as_ref().map(|path| {
                    kit::IconButton::new(
                        ElementId::Name(format!("edit:{key}").into()),
                        icons::EDIT,
                        format!("Edit {}", run.name),
                    )
                    .on_click(act(cx, ListAction::Edit(path.clone())))
                }))
                .child(menu(&key, &run.name, run_items(run), cx));
            // In a narrow pane the save time needs the width under the actions.
            let line = kit::h_flex().gap(S).w_full();
            let content = if compact {
                kit::v_flex()
                    .w_full()
                    .child(line.child(title).child(actions))
                    .child(detail)
            } else {
                line.child(title.child(detail)).child(actions)
            };
            row(&run.name, cx).child(content).into_any_element()
        }
        Slot::UnreadFile(i) => unread_file(&ledger.unread[i]).into_any_element(),
        Slot::Divider => div().pt(S).pb(L).child(kit::rule()).into_any_element(),
        Slot::Heading => heading(layout.section, columns, compact).into_any_element(),
        Slot::Empty(words) => reason(words).into_any_element(),
        Slot::ReadyRow(i) => {
            let ready = &ledger.ready[i];
            let edit = kit::IconButton::new(
                ElementId::Name(format!("edit:{}", ready.note.path()).into()),
                icons::EDIT,
                format!("Edit {}", ready.name),
            )
            .on_click(act(cx, ListAction::Edit(ready.note.path().to_owned())));
            let mut facts = kit::v_flex()
                .flex_1()
                .min_w_0()
                .py(XS)
                .child(kit::text::lines(Type::Body, c.text, ready.name.clone(), 2))
                .child(kit::text::one_line(
                    Type::Small,
                    c.muted,
                    ready.detail.clone(),
                ));
            if let Some(planned) = &ready.planned {
                facts = facts.child(kit::text::one_line(Type::Small, c.muted, planned.clone()));
            }
            let rating = kit::body_text(ready.difficulty.unwrap_or("—"))
                .id(("ledger-rating", i))
                .w(columns.rating)
                .flex_none()
                .text_right();
            let rating = match &ready.budgets {
                Some(budgets) => kit::WithTooltip::with_tooltip(rating, budgets.clone()),
                None => rating,
            };
            let form: String = ready.form.iter().map(|(text, _)| text.as_str()).collect();
            let full = [
                ready.name.as_str(),
                &ready.detail,
                &form,
                ready.planned.as_deref().unwrap_or_default(),
            ]
            .into_iter()
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
            row(&ready.name, cx)
                .child(facts.id(("ready-detail", i)).with_tooltip(full))
                .child(xp(&ready.xp))
                .children((!compact).then_some(rating))
                .child(
                    kit::IconButton::new(
                        ElementId::Name(format!("ready-start:{}", ready.note.path()).into()),
                        icons::RUN,
                        format!("Start fight for {}", ready.name),
                    )
                    .blocked(ready.start_blocked)
                    .on_click(act(cx, ListAction::Run(ready.note.path().to_owned()))),
                )
                .child(edit)
                .child(menu(ready.note.path(), &ready.name, ready_items(ready), cx))
                .into_any_element()
        }
        Slot::Set { at, count, first } => {
            kit::group_heading(&ledger.groups[at].title, count, first).into_any_element()
        }
        Slot::Group(set, i) => {
            let group = &ledger.groups[set].rows[i];
            let title = kit::list::title(group.name.clone(), chosen, &[]);
            let mut facts = kit::v_flex()
                .flex_1()
                .min_w_0()
                .py(XS)
                .child(kit::h_flex().min_h(theme::MIN_TARGET).child(title))
                .child(kit::text::one_line(
                    Type::Small,
                    c.muted,
                    group.summary.clone(),
                ));
            if let Some(warning) = group.blocked.or(group.warning) {
                facts = facts.child(
                    kit::h_flex()
                        .gap(XS)
                        .child(small_icon(icons::WARN, c.result.warning))
                        .child(kit::text(Type::Small, c.result.warning, warning)),
                );
            }
            row(&group.name, cx)
                .child(facts)
                .child(xp(&group.xp))
                .child(
                    kit::text(Type::Small, c.text, group.members.clone())
                        .text_right()
                        .w(columns.members)
                        .flex_none(),
                )
                .child(
                    kit::IconButton::new(
                        ElementId::Name(format!("edit-group:{}", group.note.path()).into()),
                        icons::EDIT,
                        format!("Edit group {}", group.name),
                    )
                    .blocked(group.blocked)
                    .on_click(act(cx, ListAction::OpenGroup(group.note.path().to_owned()))),
                )
                .child(menu(group.note.path(), &group.name, group_items(group), cx))
                .into_any_element()
        }
        Slot::HistoryReason => {
            reason(ledger.history.reason.clone().unwrap_or_default()).into_any_element()
        }
        Slot::Session { at, count, first } => {
            kit::group_heading(&ledger.history.sessions[at].0, count, first).into_any_element()
        }
        Slot::Past(session, i) => {
            let past = &ledger.history.sessions[session].1[i];
            let key = past.path.to_string_lossy();
            row(&past.name, cx)
                .child(
                    kit::v_flex()
                        .min_w_0()
                        .flex_1()
                        .child(kit::list::title(past.name.clone(), chosen, &[]))
                        .child(kit::text::one_line(
                            Type::Small,
                            c.muted,
                            past.detail.clone(),
                        )),
                )
                .child(menu(&key, &past.name, past_items(past), cx))
                .into_any_element()
        }
        Slot::Unreadables(count) => {
            kit::group_heading("Unreadable", count, false).into_any_element()
        }
        Slot::Unreadable(i) => {
            let name = ledger.unread[i]
                .path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy();
            reason(format!("{name} · See In progress")).into_any_element()
        }
    }
}

fn resume(row: &RunRow, id: &'static str, cx: &mut Context<SplatRoot>) -> AnyElement {
    let key = row.path.to_string_lossy();
    match &row.open {
        Some(word) => kit::status_link(
            ElementId::Name(format!("{id}-open:{key}").into()),
            kit::Status::new(icons::RUN, word.clone(), colors().muted),
        )
        .on_click(act(cx, ListAction::BackToRun))
        .into_any_element(),
        None => kit::Button::primary_when(
            id == "detail-resume",
            ElementId::Name(format!("{id}:{key}").into()),
            crate::encounters::RESUME_FIGHT,
        )
        .icon(icons::RUN)
        .blocked(row.blocked)
        .on_click(act(cx, ListAction::Resume(row.path.clone())))
        .into_any_element(),
    }
}

/// Up and Down from the search move the ledger's active row. Enter acts on it.
fn search_line(words: &str, keys: &kit::Keys<SplatRoot>, cx: &mut Context<SplatRoot>) -> Div {
    let field = kit::TextField::search_for(
        "encounters-list-search",
        words.to_owned(),
        "Search encounters, groups and fights by name",
        "Find an encounter, group or fight by name…",
        cx,
        |root, words| root.pages.encounters.search = words.to_owned(),
    )
    .clearable("encounters-list-search-clear", "Clear encounter search");
    div().pb(M).child(keys.field(field, cx))
}

/// A click that does one of the list's row actions (`Encounters::list_act`).
fn act(
    cx: &mut Context<SplatRoot>,
    action: ListAction,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    let action = std::rc::Rc::new(action);
    on_page(cx, move |page, _, active, campaigns| {
        page.list_act(action.as_ref().clone(), active, campaigns)
    })
}
