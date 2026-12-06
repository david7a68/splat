//! The Encounters list: the header, In
//! progress, Ready to run, Groups and History, one facts column across them, and the footer.
use super::common::{detail_line, footer, on_page, reason, row_menu, small_icon};
use crate::design::memo::Revised;
use crate::gui::theme::{Density, ICON_SLOT, L, M, S, Type, TypeExt, XS, colors};
use crate::gui::{SplatRoot, icons, kit};
use gpui::{
    AnyElement, Context, Div, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use splat_encounters_ui::encounters::model::{
    Body, GroupRow, History, Ledger, LedgerFound, PastRow, ReadRun, ReadyRow, RunRow,
};
use splat_encounters_ui::encounters::{Encounters, ListAction, Story};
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
    let lines = root.app.encounters.list_footer();
    let empty = matches!(*body, Body::Empty { .. });
    let issues_open = root.pages.encounters.issues_open;
    let mut actions = Vec::new();
    if !empty {
        actions.push(
            kit::Button::secondary("encounters-new", "New encounter")
                .icon(icons::ADD)
                .blocked(header.new_blocked)
                .on_click(on_page(cx, |page, _, _, _| page.new_encounter()))
                .into_any_element(),
        );
        actions.push(
            kit::Button::quiet("encounters-new-group", "New group")
                .icon(icons::ADD)
                .blocked(header.group_blocked)
                .hint(Encounters::new_group_hint())
                .on_click(on_page(cx, |page, _, _, _| page.new_group()))
                .into_any_element(),
        );
    }
    actions.push(
        kit::Button::quiet("encounters-reload", "Reload from disk")
            .icon(icons::REFRESH)
            .blocked(header.reload_blocked)
            .hint("Read encounters and runs from disk again")
            .on_click(on_page(cx, |page, ctx, active, campaigns| {
                page.reload_from_disk(ctx, active, campaigns)
            }))
            .into_any_element(),
    );
    // The ledger scrolls in its own column, whose place the window keeps; the pane does not
    // scroll around it.
    let ledger = matches!(*body, Body::Ledger(_));
    let content: AnyElement = match &*body {
        Body::Reading => div()
            .flex()
            .flex_row()
            .items_center()
            .gap(S)
            .child(small_icon(icons::BUSY, colors().muted))
            .child(kit::text(
                Type::Body,
                colors().muted,
                "Reading this campaign…",
            ))
            .into_any_element(),
        Body::Nothing => div().into_any_element(),
        Body::Empty { issues } => div()
            .flex()
            .flex_col()
            .children(issues_block(issues, issues_open, cx))
            .child(crate::gui::pages::page_empty(
                crate::Page::Encounters,
                icons::ENCOUNTERS,
                "No encounters yet",
                None,
                Some(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(L)
                        .child(
                            kit::Button::primary("encounters-first", "New encounter")
                                .icon(icons::ADD)
                                .blocked(header.new_blocked)
                                .name("Create a first encounter")
                                .on_click(on_page(cx, |page, _, _, _| page.new_encounter())),
                        )
                        .child(
                            kit::Button::quiet("encounters-first-group", "New group")
                                .icon(icons::ADD)
                                .blocked(header.group_blocked)
                                .hint(Encounters::new_group_hint())
                                .on_click(on_page(cx, |page, _, _, _| page.new_group())),
                        )
                        .into_any_element(),
                ),
            ))
            .into_any_element(),
        Body::Ledger(ledger) => ledger_body(root, &revised, ledger, window, cx),
    };
    let scope = kit::UndoScope::new("encounters-list");
    let mut pane = kit::Pane::new("encounters-list")
        .flush()
        .scope(&scope)
        .child(content);
    if ledger {
        pane = pane.fixed();
    }
    for line in footer("encounters-list-footer", &scope, lines, cx) {
        pane = pane.footer(line);
    }
    div()
        .flex()
        .flex_col()
        .size_full()
        .max_w(super::common::measure())
        .child(kit::page_header(
            "Encounters",
            header.context.map(Into::into),
            actions,
        ))
        .child(div().flex_1().min_h_0().child(pane))
        .into_any_element()
}

/// The content issues (`content_issue_count`): a disclosure in the warning icon and colour,
/// `N content issues to repair`, closed until the DM opens it; each issue under it.
fn issues_block(issues: &[String], open: bool, cx: &mut Context<SplatRoot>) -> Option<Div> {
    (!issues.is_empty()).then(|| {
        let count = issues.len();
        let title = if count == 1 {
            "1 content issue to repair".to_owned()
        } else {
            format!("{count} content issues to repair")
        };
        div()
            .flex()
            .flex_col()
            .child(
                kit::Section::new("encounters-issues", title, open)
                    .warning()
                    .on_toggle(cx.listener(|root: &mut SplatRoot, open: &bool, _, cx| {
                        root.pages.encounters.issues_open = *open;
                        cx.notify();
                    }))
                    .children(issues.iter().map(|issue| reason(issue.clone()))),
            )
            .child(kit::gap(S))
    })
}

/// The widths the ledger's rows share: one facts column, and each list's actions column.
struct Columns {
    facts: Pixels,
    in_progress: Pixels,
    ready: Pixels,
    groups: Pixels,
    history: Pixels,
    /// The names column of a run read in place (`read_run`).
    read_names: Pixels,
}

/// The width of a kit button with these words (`kit::Button`'s own padding, icon and edge).
fn button_width(
    window: &mut Window,
    words: &str,
    icon: bool,
    quiet: bool,
    primary: bool,
) -> Pixels {
    let ty = if primary { Type::Heading } else { Type::Strong };
    let padding = if quiet { S } else { M };
    let edge = if quiet { px(0.0) } else { px(2.0) };
    kit::measure::width(window, ty, words)
        + padding * 2.0
        + if icon { ICON_SLOT } else { px(0.0) }
        + edge
}

fn menu_width() -> Pixels {
    Density::Read.control()
}

fn spaced(widths: impl IntoIterator<Item = Pixels>) -> Pixels {
    let mut sum = px(0.0);
    let mut count = 0;
    for width in widths {
        sum += width;
        count += 1;
    }
    sum + S * (count.max(1) - 1) as f32
}

/// The facts and actions columns of the ledger (`list::ledger`): the widest facts of every list
/// (Groups and History one indent further in), and each list's widest actions.
fn columns(window: &mut Window, ledger: &Ledger) -> Columns {
    let facts = |window: &mut Window, name: &str, detail: &str, icons: usize| {
        kit::measure::width(window, Type::Strong, name)
            .max(kit::measure::width(window, Type::Small, detail) + (L * icons as f32))
    };
    let mut widest = px(0.0);
    let mut in_progress = px(0.0);
    for row in &ledger.in_progress {
        let icons = usize::from(row.open.is_none())
            + usize::from(
                row.detail
                    .contains(crate::design::save_row::SaveWord::ChangedOnDisk.words()),
            );
        widest = widest.max(facts(window, &row.name, &row.detail, icons));
        let last = match &row.open {
            Some(word) => kit::measure::width(window, Type::Small, word) + L,
            None => button_width(window, "Resume", true, false, true),
        };
        in_progress = in_progress.max(spaced([
            last,
            button_width(window, "Edit", false, true, false),
            menu_width(),
        ]));
    }
    let mut ready = px(0.0);
    for row in &ledger.ready {
        let form: String = row.form.iter().map(|(words, _)| words.as_str()).collect();
        let line = if form.is_empty() {
            row.detail.clone()
        } else {
            format!("{} · {form}", row.detail)
        };
        widest = widest.max(facts(window, &row.name, &line, 0));
        if let Some(planned) = &row.planned {
            widest = widest.max(kit::measure::width(window, Type::Small, planned));
        }
        let mut parts = vec![
            button_width(window, "Start fight", true, false, true),
            button_width(window, "Edit", false, true, false),
            menu_width(),
        ];
        if let Some(short) = row.short_reason {
            parts.insert(0, kit::measure::width(window, Type::Small, short) + L);
            if row.go_to_run {
                parts.insert(0, kit::measure::width(window, Type::Small, "Go to the run"));
            }
        }
        ready = ready.max(spaced(parts));
    }
    let mut groups = px(0.0);
    for row in ledger.groups.iter().flat_map(|set| &set.rows) {
        widest = widest.max(L + facts(window, &row.name, &row.detail, 0));
        groups = spaced([
            button_width(window, "Edit", false, true, false),
            menu_width(),
        ]);
    }
    work(|work| {
        work.measured += ledger.in_progress.len()
            + ledger.ready.len()
            + ledger
                .groups
                .iter()
                .map(|set| set.rows.len())
                .sum::<usize>()
            + ledger
                .history
                .sessions
                .iter()
                .map(|(_, runs)| runs.len())
                .sum::<usize>()
    });
    let mut history = px(0.0);
    for row in ledger.history.sessions.iter().flat_map(|(_, runs)| runs) {
        widest = widest.max(L + facts(window, &row.name, &row.detail, 0));
        history = spaced([
            button_width(window, "Close", false, true, false)
                .max(button_width(window, "Open", false, true, false)),
            menu_width(),
        ]);
    }
    let facts = widest.ceil() + px(2.0);
    let read_names = ledger
        .history
        .sessions
        .iter()
        .flat_map(|(_, runs)| runs)
        .filter_map(|run| run.read.as_ref())
        .flat_map(|read| &read.rows)
        .map(|row| kit::measure::width(window, Type::Strong, &row.name))
        .fold(px(0.0), Pixels::max)
        .ceil()
        .min((facts - L * 2.0).max(px(80.0)));
    Columns {
        // A pixel of slack per side, so rounding never cuts a last letter.
        facts,
        read_names,
        in_progress: in_progress.ceil(),
        ready: ready.ceil(),
        groups: groups.ceil(),
        history: history.ceil(),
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
    /// Groups and History open, as the blocks were listed.
    open: (bool, bool),
    /// The display's scale and rem size the widths were measured at.
    scale: (f32, Pixels),
    blocks: Rc<[Slot]>,
    columns: Rc<Columns>,
    list: gpui::ListState,
}

impl LedgerColumn {
    /// Whether the column lists a row named `name`, in view or not (for a test).
    #[cfg(test)]
    pub(crate) fn lists(&self, name: &str) -> bool {
        let Body::Ledger(ledger) = &**self.body else {
            return false;
        };
        let history = &ledger.history;
        self.blocks.iter().any(|slot| match *slot {
            Slot::Run(at) => ledger.in_progress[at].name == name,
            Slot::ReadyRow(at) => ledger.ready[at].name == name,
            Slot::Group(set, at) => ledger.groups[set].rows[at].name == name,
            Slot::Past(session, at) => history.sessions[session].1[at].name == name,
            _ => false,
        })
    }
}

/// What the ledger's column cost, for a test: the blocks made (`made`), the rows measured
/// (`measured`), the block lists made (`listed`) and the session links made (`links`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct LedgerWork {
    pub made: usize,
    pub measured: usize,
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

fn ledger_body(
    root: &mut SplatRoot,
    body: &Revised<Arc<Body>>,
    ledger: &Ledger,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let words = root.pages.encounters.search.clone();
    // Kept by the words and the index (`Encounters::ledger_search`): a quiet frame searches nothing.
    let found = root.app.encounters.ledger_search(&words);
    // The search's words are the list's view: each search keeps its own place.
    let place = kit::PlaceKey::new("encounters-ledger", root.app.campaigns.active_id())
        .view(&words.trim().to_lowercase());
    let state = &root.pages.encounters;
    let open = (state.groups_open, state.history_open);
    let scale = (window.scale_factor(), window.rem_size());
    let kept = root.pages.encounters.ledger.as_ref();
    let same_body = kept.is_some_and(|kept| kept.body.revision() == body.revision());
    let same = same_body
        && kept.is_some_and(|kept| kept.found.revision() == found.revision() && kept.open == open);
    if !same || kept.is_some_and(|kept| kept.scale != scale) {
        let columns = match kept {
            Some(kept) if same_body && kept.scale == scale => kept.columns.clone(),
            _ => Rc::new(columns(window, ledger)),
        };
        let blocks: Rc<[Slot]> = if same {
            kept.map(|kept| kept.blocks.clone()).unwrap_or_default()
        } else {
            work(|work| work.listed += 1);
            slots(ledger, &found, open).into()
        };
        // The splice below moves the list to its top: its kept place comes back.
        root.pages.lists.rebuilt(&place);
        let list = match root.pages.encounters.ledger.take() {
            Some(kept) => {
                let old = kept.list.item_count();
                kept.list.splice(0..old, blocks.len());
                kept.list
            }
            None => gpui::ListState::new(blocks.len(), gpui::ListAlignment::Top, px(400.0)),
        };
        root.pages.encounters.ledger = Some(LedgerColumn {
            body: body.clone(),
            found: found.clone(),
            open,
            scale,
            blocks,
            columns,
            list,
        });
    }
    let kept = root
        .pages
        .encounters
        .ledger
        .as_ref()
        .expect("the ledger column was just kept");
    let (blocks, columns, list) = (kept.blocks.clone(), kept.columns.clone(), kept.list.clone());
    // The list's place in the window, by the block at its top: asked for one block on a quiet
    // frame.
    root.pages.lists.keep(&place, &list, blocks.len(), |at| {
        blocks
            .get(at)
            .map(|slot| kit::RowKey::of(&slot.block(ledger)))
    });
    let entity = cx.entity();
    let body = Arc::clone(body);
    // The search stays above the list, in view while the list scrolls.
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(search_line(&words, cx))
        .child(div().flex_1().min_h_0().child(kit::measured_column(
            "encounters-ledger",
            &list,
            move |at, window, app| {
                let (Body::Ledger(ledger), Some(slot)) = (&*body, blocks.get(at).copied()) else {
                    return div().into_any_element();
                };
                work(|work| work.made += 1);
                entity.update(app, |root, cx| {
                    block(root, ledger, slot, &columns, window, cx)
                })
            },
        )))
        .into_any_element()
}

/// A block of the ledger, by its place in the ledger's lists (`Slot::block` is its identity).
#[derive(Clone, Copy, Debug)]
enum Slot {
    Issues,
    /// In progress's heading, with the count of its rows shown.
    InProgress(usize),
    InProgressReason,
    Run(usize),
    /// A file of the run folder that does not read, beside In progress and outside its count.
    UnreadFile(usize),
    InProgressEnd,
    /// Ready to run's heading, with the count of its rows shown.
    Ready(usize),
    ReadyBlocked,
    ReadyNone(&'static str),
    ReadyRow(usize),
    ReadyEnd,
    NoGroups,
    /// Groups' heading, with the count of its rows shown.
    Groups(usize),
    Set {
        at: usize,
        count: usize,
        first: bool,
    },
    Group(usize, usize),
    GroupsEnd,
    HistoryReason,
    History {
        count: usize,
        open: bool,
    },
    Session {
        at: usize,
        count: usize,
        first: bool,
    },
    Past(usize, usize),
    /// History's Unreadable group, with the count of its files shown.
    Unreadables(usize),
    Unreadable(usize),
}

impl Slot {
    /// The block's identity, from which its row key is made.
    fn block<'a>(&self, ledger: &'a Ledger) -> Block<'a> {
        let history = &ledger.history;
        match *self {
            Self::Issues => Block::Named("issues"),
            Self::InProgress(_) => Block::Named("in-progress"),
            Self::InProgressReason => Block::Named("in-progress-reason"),
            Self::Run(at) => Block::Run(&ledger.in_progress[at].path),
            Self::UnreadFile(at) => Block::UnreadFile(&ledger.unread[at].path),
            Self::InProgressEnd => Block::Named("in-progress-end"),
            Self::Ready(_) => Block::Named("ready"),
            Self::ReadyBlocked => Block::Named("ready-blocked"),
            Self::ReadyNone(_) => Block::Named("ready-none"),
            Self::ReadyRow(at) => Block::Ready(&ledger.ready[at].path),
            Self::ReadyEnd => Block::Named("ready-end"),
            Self::NoGroups | Self::Groups(_) => Block::Named("groups"),
            Self::Set { at, .. } => Block::Set(&ledger.groups[at].title),
            Self::Group(set, at) => Block::Group(&ledger.groups[set].rows[at].path),
            Self::GroupsEnd => Block::Named("groups-end"),
            Self::HistoryReason | Self::History { .. } => Block::Named("history"),
            Self::Session { at, .. } => Block::Session(&history.sessions[at].0),
            Self::Past(session, at) => Block::Past(&history.sessions[session].1[at].path),
            Self::Unreadables(_) => Block::Named("history-unreadable"),
            Self::Unreadable(at) => Block::PastUnreadFile(&history.unreadable[at].path),
        }
    }
}

/// The ledger's blocks in order, for the search's result `found` and the open sections
/// (`open`: Groups, History). Listed once per change of either (`LedgerColumn`).
fn slots(
    ledger: &Ledger,
    found: &LedgerFound,
    (groups_open, history_open): (bool, bool),
) -> Vec<Slot> {
    let mut slots = Vec::new();
    if !ledger.issues.is_empty() {
        slots.push(Slot::Issues);
    }
    let runs: Vec<usize> = (0..ledger.in_progress.len())
        .filter(|&at| found.keeps_run(&ledger.in_progress[at].path))
        .collect();
    slots.push(Slot::InProgress(runs.len()));
    if ledger.in_progress_reason.is_some() {
        slots.push(Slot::InProgressReason);
    }
    slots.extend(runs.into_iter().map(Slot::Run));
    // Beside the rows and outside their count: a file of the run folder that does not read,
    // whose fight may be unfinished (#1165).
    slots.extend(
        (0..ledger.unread.len())
            .filter(|&at| found.keeps_run(&ledger.unread[at].path))
            .map(Slot::UnreadFile),
    );
    slots.push(Slot::InProgressEnd);
    let ready: Vec<usize> = (0..ledger.ready.len())
        .filter(|&at| found.keeps_encounter(&ledger.ready[at].path))
        .collect();
    slots.push(Slot::Ready(ready.len()));
    if ledger.ready_blocked.is_some() {
        slots.push(Slot::ReadyBlocked);
    }
    if ledger.ready.is_empty() {
        slots.push(Slot::ReadyNone("None ready. Select New encounter."));
    } else if ready.is_empty() {
        slots.push(Slot::ReadyNone("No encounter name holds these words."));
    }
    slots.extend(ready.into_iter().map(Slot::ReadyRow));
    slots.push(Slot::ReadyEnd);
    if ledger.groups.is_empty() {
        slots.push(Slot::NoGroups);
    } else {
        let sets: Vec<Vec<usize>> = ledger
            .groups
            .iter()
            .map(|set| {
                (0..set.rows.len())
                    .filter(|&at| found.keeps_group(&set.rows[at].path))
                    .collect()
            })
            .collect();
        slots.push(Slot::Groups(if found.searching() {
            sets.iter().map(Vec::len).sum()
        } else {
            ledger.group_count
        }));
        if groups_open {
            let mut first = true;
            for (at, rows) in sets.into_iter().enumerate() {
                if rows.is_empty() {
                    continue;
                }
                slots.push(Slot::Set {
                    at,
                    count: rows.len(),
                    first: std::mem::take(&mut first),
                });
                slots.extend(rows.into_iter().map(|row| Slot::Group(at, row)));
            }
        }
    }
    slots.push(Slot::GroupsEnd);
    history_slots(&ledger.history, found, history_open, &mut slots);
    slots
}

/// History's blocks: its heading, then each session's heading and runs while it is open (a run
/// read in place opens it), then the files it cannot read.
fn history_slots(history: &History, found: &LedgerFound, open: bool, slots: &mut Vec<Slot>) {
    if history.reason.is_some() {
        slots.push(Slot::HistoryReason);
        return;
    }
    let forced = history
        .sessions
        .iter()
        .flat_map(|(_, runs)| runs)
        .any(|run| run.read.is_some());
    let open = open || forced;
    let kept: Vec<Vec<usize>> = history
        .sessions
        .iter()
        .map(|(_, runs)| {
            (0..runs.len())
                .filter(|&at| found.keeps_run(&runs[at].path))
                .collect()
        })
        .collect();
    let count = if found.searching() {
        kept.iter().map(Vec::len).sum()
    } else {
        history.count
    };
    slots.push(Slot::History { count, open });
    if !open {
        return;
    }
    // Each session's heading and each run (with its read rows when open) is a block of its own,
    // so the window keeps the run at the top by its file.
    let mut first = true;
    for (at, runs) in kept.into_iter().enumerate() {
        if runs.is_empty() {
            continue;
        }
        slots.push(Slot::Session {
            at,
            count: runs.len(),
            first: std::mem::take(&mut first),
        });
        slots.extend(runs.into_iter().map(|run| Slot::Past(at, run)));
    }
    let unread: Vec<usize> = (0..history.unreadable.len())
        .filter(|&at| found.keeps_run(&history.unreadable[at].path))
        .collect();
    if !unread.is_empty() {
        slots.push(Slot::Unreadables(unread.len()));
        slots.extend(unread.into_iter().map(Slot::Unreadable));
    }
}

/// The block `slot` of the ledger, made when it comes into view.
fn block(
    root: &mut SplatRoot,
    ledger: &Ledger,
    slot: Slot,
    columns: &Columns,
    _window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let history = &ledger.history;
    match slot {
        Slot::Issues => issues_block(&ledger.issues, root.pages.encounters.issues_open, cx)
            .unwrap_or_else(div)
            .into_any_element(),
        Slot::InProgress(count) => {
            let mut heading = kit::label("In progress", count);
            if let Some(order) = ledger.in_progress_order {
                heading = heading.child(kit::text(Type::Label, c.muted, format!("· {order}")));
            }
            div().pb(XS).child(heading).into_any_element()
        }
        Slot::InProgressReason => ledger.in_progress_reason.clone().map_or_else(
            || div().into_any_element(),
            |words| reason(words).into_any_element(),
        ),
        Slot::Run(at) => run_row(&ledger.in_progress[at], columns, cx).into_any_element(),
        // Its words were made at the folder's read.
        Slot::UnreadFile(at) => unread_file(&ledger.unread[at]).into_any_element(),
        Slot::InProgressEnd | Slot::ReadyEnd | Slot::GroupsEnd => kit::gap(L).into_any_element(),
        Slot::Ready(count) => div()
            .pb(XS)
            .child(kit::label("Ready to run", count))
            .into_any_element(),
        Slot::ReadyBlocked => ledger.ready_blocked.map_or_else(
            || div().into_any_element(),
            |words| reason(words).into_any_element(),
        ),
        Slot::ReadyNone(words) => reason(words).into_any_element(),
        Slot::ReadyRow(at) => ready_row(&ledger.ready[at], columns, cx).into_any_element(),
        Slot::NoGroups => div()
            .child(div().pb(XS).child(kit::label("Groups", 0)))
            .child(reason("No groups yet. Select New group."))
            .into_any_element(),
        Slot::Groups(count) => section_heading(
            "encounters-groups-section",
            "Groups",
            count,
            root.pages.encounters.groups_open,
            cx.listener(|root: &mut SplatRoot, _, _, cx| {
                root.pages.encounters.groups_open ^= true;
                cx.notify();
            }),
        )
        .into_any_element(),
        Slot::Set { at, count, first } => div()
            .pl(L)
            .child(kit::heading(
                kit::Heading::Group {
                    title: &ledger.groups[at].title,
                    count,
                },
                first,
            ))
            .into_any_element(),
        Slot::Group(set, at) => div()
            .pl(L)
            .child(group_row(&ledger.groups[set].rows[at], columns, cx))
            .into_any_element(),
        Slot::HistoryReason => div()
            .flex()
            .flex_col()
            .child(div().pb(XS).child(kit::label("History", 0)))
            .children(history.reason.clone().map(reason))
            .into_any_element(),
        Slot::History { count, open } => section_heading(
            "encounters-history-section",
            "History",
            count,
            open,
            cx.listener(|root: &mut SplatRoot, _, _, cx| {
                root.pages.encounters.history_open ^= true;
                cx.notify();
            }),
        )
        .into_any_element(),
        Slot::Session { at, count, first } => div()
            .pl(L)
            .child(kit::heading(
                kit::Heading::Group {
                    title: &history.sessions[at].0,
                    count,
                },
                first,
            ))
            .into_any_element(),
        Slot::Past(session, at) => {
            let run = &history.sessions[session].1[at];
            let mut block = div()
                .flex()
                .flex_col()
                .pl(L)
                .child(past_row(run, columns, cx));
            if let Some(read) = &run.read {
                block = block
                    .child(read_run(read, run, columns.read_names, cx))
                    .child(kit::gap(L));
            }
            block.into_any_element()
        }
        Slot::Unreadables(count) => div()
            .pl(L)
            .child(kit::heading(
                kit::Heading::Group {
                    title: &format!("Unreadable {count}"),
                    count: 0,
                },
                false,
            ))
            .into_any_element(),
        Slot::Unreadable(at) => div()
            .pl(L)
            .child(reason(SharedString::from(
                history.unreadable[at].words.clone(),
            )))
            .into_any_element(),
    }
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
    if let Some(url) = file.url.clone() {
        message = message.action(
            kit::Link::new(unread_id(file, "show"), "Show file")
                .hint(SharedString::from(file.shown.clone()))
                .on_click(move |_, _, cx| cx.open_url(&url)),
        );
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

/// A section heading that opens and closes (`design::section_opened`): a caret, then the words.
fn section_heading(
    id: &'static str,
    words: &str,
    count: usize,
    open: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let c = colors();
    let toggle = div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .gap(XS)
        .min_h(crate::gui::theme::MIN_TARGET)
        .cursor_pointer()
        .child(small_icon(
            if open { icons::DOWN } else { icons::NEXT },
            c.text,
        ))
        .child(kit::label(words.to_owned(), count))
        .on_click(on_click);
    kit::target(toggle, format!("{words} section"))
}

/// One ledger row: its facts in the shared facts column, `L`, then its actions at the end of its
/// list's actions column.
fn ledger_row(
    id: ElementId,
    indent: Pixels,
    columns: &Columns,
    actions_width: Pixels,
    facts: Div,
    actions: Vec<AnyElement>,
) -> Div {
    let _ = id;
    div()
        .flex()
        .flex_row()
        .items_center()
        .min_h(Density::Scan.row() + S)
        .child(
            div()
                .flex_shrink(1.0)
                .min_w_0()
                .w((columns.facts - indent).max(px(0.0)))
                .child(facts),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .flex_none()
                .items_center()
                .justify_end()
                .ml(L)
                .gap(S)
                .min_w(actions_width)
                .children(actions),
        )
}

fn facts(name: &str, line: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .child(kit::text::one_line(
            Type::Strong,
            colors().text,
            name.to_owned(),
        ))
        .child(line)
}

fn run_row(row: &RunRow, columns: &Columns, cx: &mut Context<SplatRoot>) -> Div {
    let key = row.path.to_string_lossy().to_string();
    let mut items = Vec::new();
    if let Some((path, blocked)) = &row.start_another {
        let path = path.clone();
        items.push(
            kit::MenuItem::new("Start another fight")
                .blocked(*blocked)
                .on_click(act(cx, ListAction::Run(path))),
        );
    }
    if let Some(blocked) = row.delete {
        items.push(
            kit::MenuItem::new("Delete the saved run")
                .icon(icons::REMOVE)
                .blocked(blocked)
                .on_click(act(cx, ListAction::Delete(row.path.clone()))),
        );
    }
    let mut actions: Vec<AnyElement> = Vec::new();
    match &row.open {
        Some(word) => actions.push(
            kit::status_link(
                ElementId::Name(format!("run-open:{key}").into()),
                kit::Status::new(icons::RUN, word.clone(), colors().muted),
            )
            .on_click(act(cx, ListAction::BackToRun))
            .into_any_element(),
        ),
        None => {
            let id = ElementId::Name(format!("resume:{key}").into());
            let button = if row.resume_primary {
                kit::Button::primary(id, "Resume")
            } else {
                kit::Button::secondary(id, "Resume")
            };
            actions.push(
                button
                    .icon(icons::RUN)
                    .blocked(row.blocked)
                    .on_click(act(cx, ListAction::Resume(row.path.clone())))
                    .into_any_element(),
            );
        }
    }
    let edit_slot = button_slot();
    actions.push(match &row.edit {
        Some(path) => edit_slot
            .child(
                kit::Button::quiet(ElementId::Name(format!("edit:{key}").into()), "Edit")
                    .on_click(act(cx, ListAction::Edit(path.clone()))),
            )
            .into_any_element(),
        None => edit_slot.into_any_element(),
    });
    actions.push(
        row_menu(
            ElementId::Name(format!("menu:{key}").into()),
            &row.name,
            items,
        )
        .into_any_element(),
    );
    ledger_row(
        ElementId::Name(format!("run-row:{key}").into()),
        px(0.0),
        columns,
        columns.in_progress,
        facts(&row.name, detail_line(&row.detail, row.open.is_none())),
        actions,
    )
}

/// The In progress row's Edit slot: as wide where the row has no Edit, so Resume keeps its place.
fn button_slot() -> Div {
    div().flex().flex_row().justify_end().min_w(px(44.0))
}

fn ready_row(row: &ReadyRow, columns: &Columns, cx: &mut Context<SplatRoot>) -> Div {
    let c = colors();
    let key = row.path.clone();
    let mut line = div()
        .id(ElementId::Name(format!("ready-line:{key}").into()))
        .flex()
        .flex_row()
        .items_baseline()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .ty(Type::Small)
        .text_color(c.muted)
        .child(row.detail.clone());
    if !row.form.is_empty() {
        line = line.child(" · ");
        for (words, word) in &row.form {
            line = line.child(
                div()
                    .text_color(if *word { c.text } else { c.muted })
                    .child(words.clone()),
            );
        }
    }
    if let Some(budgets) = row.budgets.clone() {
        line = kit::WithTooltip::with_tooltip(line, budgets);
    }
    let mut items = vec![
        kit::MenuItem::new("Edit encounter").on_click(act(cx, ListAction::Edit(row.path.clone()))),
    ];
    items.push(
        kit::MenuItem::new("Duplicate").on_click(act(cx, ListAction::Duplicate(row.path.clone()))),
    );
    // Where Remove cannot act, it says why in its place (T6).
    items.push(
        kit::MenuItem::new("Remove")
            .icon(icons::REMOVE)
            .blocked(row.remove_blocked)
            .on_click(act(cx, ListAction::RemoveEncounter(row.path.clone()))),
    );
    let mut actions: Vec<AnyElement> = Vec::new();
    if let Some(short) = row.short_reason {
        if row.go_to_run {
            actions.push(
                kit::Button::quiet(
                    ElementId::Name(format!("go-to-run:{key}").into()),
                    "Go to the run",
                )
                .plain()
                .on_click(act(cx, ListAction::BackToRun))
                .into_any_element(),
            );
        }
        actions.push(reason(short).whitespace_nowrap().mr(S).into_any_element());
    }
    let id = ElementId::Name(format!("start:{key}").into());
    let start = if row.start_primary {
        kit::Button::primary(id, "Start fight")
    } else {
        kit::Button::secondary(id, "Start fight")
    };
    actions.push(
        start
            .icon(icons::RUN)
            .blocked(row.start_blocked)
            .on_click(act(cx, ListAction::Run(row.path.clone())))
            .into_any_element(),
    );
    actions.push(
        kit::Button::quiet(ElementId::Name(format!("edit:{key}").into()), "Edit")
            .on_click(act(cx, ListAction::Edit(row.path.clone())))
            .into_any_element(),
    );
    actions.push(
        row_menu(
            ElementId::Name(format!("menu:{key}").into()),
            &row.name,
            items,
        )
        .into_any_element(),
    );
    ledger_row(
        ElementId::Name(format!("ready-row:{key}").into()),
        px(0.0),
        columns,
        columns.ready,
        ready_facts(row, line, cx),
        actions,
    )
}

/// A Ready row's facts: its name opens the encounter on one click, as a Library or Party row
/// opens, in the text colour and underlined while the pointer is on it. Its keyboard path is the
/// row's `Edit`.
fn ready_facts(row: &ReadyRow, line: impl IntoElement, cx: &mut Context<SplatRoot>) -> Div {
    let to = kit::markdown::link_index_of(cx).map(|index| index.note_link(&row.path, None));
    let name = kit::Link::object(
        ElementId::Name(format!("ready-name:{}", row.path).into()),
        row.name.clone(),
        to,
    )
    .cut()
    .name(format!("Open {}", row.name))
    .on_click(act(cx, ListAction::Edit(row.path.clone())));
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .child(name)
        .child(line)
        .children(
            row.planned
                .as_ref()
                .map(|planned| kit::text(Type::Small, colors().muted, planned.clone()).truncate()),
        )
}

/// The list's search: it keeps the rows whose names hold its words, in every list. `Clear`
/// beside it while it has words; Escape in it clears them too.
fn search_line(words: &str, cx: &mut Context<SplatRoot>) -> Div {
    let mut line = div().flex().flex_row().items_center().gap(S).pb(L).child(
        div().flex_1().child(
            kit::TextField::new("encounters-list-search", words.to_owned())
                .search()
                .name("Search encounters, groups and runs by name")
                .placeholder("Find an encounter, group or run by name…")
                .on_change(cx.listener(|root: &mut SplatRoot, words: &str, _, cx| {
                    root.pages.encounters.search = words.to_owned();
                    cx.notify();
                }))
                .on_escape(super::editor::on_key(cx, |root: &mut SplatRoot| {
                    root.pages.encounters.search.clear();
                })),
        ),
    );
    if !words.is_empty() {
        line = line.child(
            kit::Button::quiet("encounters-list-search-clear", "Clear")
                .density(Density::Read)
                .on_click(cx.listener(|root: &mut SplatRoot, _, _, cx| {
                    root.pages.encounters.search.clear();
                    cx.notify();
                })),
        );
    }
    line
}

fn group_row(row: &GroupRow, columns: &Columns, cx: &mut Context<SplatRoot>) -> Div {
    let key = row.path.clone();
    let items = vec![
        kit::MenuItem::new("Remove")
            .icon(icons::REMOVE)
            .blocked(row.blocked)
            .on_click(act(cx, ListAction::RemoveGroup(row.path.clone()))),
    ];
    let actions = vec![
        kit::Button::quiet(ElementId::Name(format!("edit-group:{key}").into()), "Edit")
            .name(format!("Edit group {}", row.name))
            .blocked(row.blocked)
            .on_click(act(cx, ListAction::OpenGroup(row.path.clone())))
            .into_any_element(),
        row_menu(
            ElementId::Name(format!("menu:{key}").into()),
            &row.name,
            items,
        )
        .into_any_element(),
    ];
    let mut block = div().flex().flex_col().child(ledger_row(
        ElementId::Name(format!("group-row:{key}").into()),
        L,
        columns,
        columns.groups,
        facts(&row.name, detail_line(&row.detail, false)),
        actions,
    ));
    if !row.faults.is_empty() {
        block = block.child(reason("Cannot join"));
    }
    for (index, (fault, packages)) in row.faults.iter().enumerate() {
        let (label, repair): (&str, Repair) = if *packages {
            (
                "Campaign → Packages",
                Box::new(|root: &mut SplatRoot| {
                    root.ctx.set(crate::requests::OPEN_CAMPAIGN_PACKAGES, true);
                }),
            )
        } else {
            let path = row.path.clone();
            (
                "Edit group",
                Box::new(move |root: &mut SplatRoot| {
                    super::common::with_page(root, |page, _, active, campaigns| {
                        page.list_act(ListAction::OpenGroup(path.clone()), active, campaigns)
                    });
                }),
            )
        };
        // The list fits a fault's single repair beside its words, as a framed button
        // (`BodyMessage::row_repair`); it wraps under them only when the line has no room.
        block = block.child(
            div()
                .mt(XS)
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(S)
                .child(div().min_w_0().child(
                    kit::Message::new(kit::messages::tone(fault.tone), fault.words.clone()).small(),
                ))
                .child(
                    kit::Button::secondary(
                        ElementId::Name(format!("group-fault:{key}:{index}").into()),
                        label,
                    )
                    .density(Density::Read)
                    .on_click(cx.listener(move |root, _, _, cx| {
                        repair(root);
                        cx.notify();
                    })),
                ),
        );
    }
    for problem in &row.problems {
        block = block.child(kit::Message::new(kit::Tone::Warning, problem.clone()).small());
    }
    block
}

/// A group fault's repair: Campaign → Packages, or the group's editor.
type Repair = Box<dyn Fn(&mut SplatRoot)>;

fn past_row(row: &PastRow, columns: &Columns, cx: &mut Context<SplatRoot>) -> Div {
    let key = row.path.to_string_lossy().to_string();
    let mut items = vec![
        kit::MenuItem::new("Delete the saved run")
            .icon(icons::REMOVE)
            .blocked(row.delete_blocked)
            .on_click(act(cx, ListAction::Delete(row.path.clone()))),
    ];
    if let Some((path, blocked)) = &row.template {
        items.push(
            kit::MenuItem::new("Start fight")
                .blocked(*blocked)
                .on_click(act(cx, ListAction::Run(path.clone()))),
        );
        items.push(kit::MenuItem::new("Edit").on_click(act(cx, ListAction::Edit(path.clone()))));
    }
    let opened = row.read.is_some();
    let word = if opened { "Close" } else { "Open" };
    let actions = vec![
        kit::Button::quiet(ElementId::Name(format!("history-open:{key}").into()), word)
            .name(format!("{word} the run of {}, {}", row.name, row.label))
            .on_click(act(cx, ListAction::ReadHistory(row.path.clone())))
            .into_any_element(),
        row_menu(
            ElementId::Name(format!("menu:{key}").into()),
            &row.name,
            items,
        )
        .into_any_element(),
    ];
    ledger_row(
        ElementId::Name(format!("past-row:{key}").into()),
        L,
        columns,
        columns.history,
        facts(&row.name, detail_line(&row.detail, false)),
        actions,
    )
}

/// An ended fight read in place (`list::history_summary`).
fn read_run(read: &ReadRun, row: &PastRow, names: Pixels, cx: &mut Context<SplatRoot>) -> Div {
    let c = colors();
    let key = row.path.to_string_lossy().to_string();
    let mut block = div()
        .flex()
        .flex_col()
        .pl(L)
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_baseline()
                .gap(S)
                .child(kit::status(&kit::Status::new(
                    icons::READ_ONLY,
                    "Read-only",
                    c.document.read_only,
                )))
                .child(kit::text(Type::Small, c.muted, read.end_reason.clone())),
        )
        .child(kit::gap(S));
    block = match &read.not_last {
        Some(words) => block.child(reason(words.clone())),
        None => block.child(
            div().flex().child(
                kit::Button::secondary(
                    ElementId::Name(format!("continue:{key}").into()),
                    "Continue fight",
                )
                .icon(icons::RUN)
                .blocked(read.continue_blocked)
                .on_click(act(cx, ListAction::ContinueFight(row.path.clone()))),
            ),
        ),
    };
    block = block.child(kit::heading(
        kit::Heading::Group {
            title: "Final state",
            count: 0,
        },
        false,
    ));
    for final_row in &read.rows {
        let mut values = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_baseline()
            .gap(M)
            .ty(Type::Small)
            .child(div().text_color(c.text).child(final_row.hp.clone()));
        if let Some(temp) = &final_row.temp {
            values = values.child(div().text_color(c.hp.temp).child(temp.clone()));
        }
        if !final_row.rest.is_empty() {
            let mut rest = div().flex().flex_row().flex_wrap().items_baseline();
            for (index, (words, color)) in final_row.rest.iter().enumerate() {
                if index > 0 {
                    rest = rest.child(div().text_color(c.muted).child(" · "));
                }
                rest = rest.child(
                    div()
                        .text_color(crate::gui::theme::color(*color))
                        .child(words.clone()),
                );
            }
            values = values.child(rest);
        }
        block = block.child(
            div()
                .flex()
                .flex_row()
                .items_baseline()
                .gap(M)
                .child(div().w(names).flex_none().child(kit::text(
                    Type::Strong,
                    c.text,
                    final_row.name.clone(),
                )))
                .child(values),
        );
    }
    block = block.child(kit::heading(
        kit::Heading::Group {
            title: "Combat log",
            count: 0,
        },
        false,
    ));
    for line in &read.log {
        block = block.child(reason(line.clone()));
    }
    block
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
