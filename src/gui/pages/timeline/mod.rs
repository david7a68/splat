//! The Timeline page: the whole
//! campaign in story order, apart from any one session. Its header with the count and the clock,
//! the file's problems, the Add strip, the filters, the list of events in a virtual list, and the
//! open event's form beside it (or in its place at a narrow width), with the list's results in
//! its message footer.
//!
//! The state is the page's (`root.app.timeline_page`, `TimelinePage`) and the book's
//! (`root.app.timeline`); this view calls the same methods (`row_words`, `list_messages`,
//! `footer_act`, `apply_detail`, `checks::block`, …).
pub(crate) mod checks;
pub(crate) mod detail;
pub(crate) mod list;
pub(crate) mod notes;
mod pickers;
#[cfg(test)]
pub(crate) mod tests;

use crate::design::outcome::{Choice, FaultMessage, MessageChoice, Notice};
use crate::gui::kit::WithTooltip as _;
use crate::gui::theme::{
    Density, HAIRLINE_WIDTH, L, LIST_MEASURE, M, PANEL_MAX_WIDTH, PANEL_MIN_WIDTH, S, Type, XS,
    colors,
};
use crate::gui::{SplatRoot, icons, kit};
use crate::timeline::page::{ADD_KINDS, FILTERS, ListAct, Session};
use crate::timeline::{Kind, kind_icon};
use crate::{Page, timeline};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    ScrollHandle, SharedString, Styled, Window, div, prelude::*, px,
};

/// Two columns from this width of the page; below it the open event takes the list's place.
const TWO_COLUMNS_FROM: Pixels = px(640.0);

/// This area's GPUI-only state, kept in `root.pages.timeline`.
#[derive(Default)]
pub struct State {
    /// The page was shown in the last poll: coming back reopens it (`TimelinePage::reopen`).
    shown: bool,
    /// The open form and its row show one receipt for the same event in the same file.
    copied: Option<kit::Copied<timeline::OfEvent>>,
    /// The list's keys and its virtual scroll (`kit::KeyList`).
    pub(crate) list: crate::gui::kit::KeyList,
    /// The first complete row supplies any session label above the viewport.
    first_whole: std::rc::Rc<std::cell::Cell<usize>>,
    /// The list's rows by their events, kept for the list's view (`list::index`).
    pub(crate) index: crate::gui::kit::KeptIndex,
    /// Event editors shared with the session plan.
    notes: notes::State,
    /// The open event's form's scroll.
    pub(crate) form: ScrollHandle,
    /// Ctrl+N puts the keyboard on the first Add action without writing an event.
    focus_add: bool,
    /// The menu takes Escape from a field when the list is out of view.
    menu_focus: Option<gpui::FocusHandle>,
    /// A jump to checks is useful only when their table is outside the form viewport.
    checks_visible: std::rc::Rc<std::cell::Cell<bool>>,
    /// The pinned heading takes over when the Title input is clipped.
    title_visible: std::rc::Rc<std::cell::Cell<bool>>,
    /// Height of the form above and below the note editor, without its editable lines.
    form_room: std::rc::Rc<std::cell::Cell<Pixels>>,
    /// A one-place move stopped at a hidden row. No change has been made.
    hidden_move: Option<HiddenMove>,
    /// The previous list and its filters, for keeping the same neighbourhood on a filter change.
    last_list: Option<(
        timeline::page::Filters,
        std::sync::Arc<timeline::page::ListView>,
    )>,
    /// The open event's column and its title line, as the last frame laid them out: their
    /// heights, for whether the title line scrolls with the form (`detail::render`).
    pub(crate) detail_room: std::rc::Rc<std::cell::Cell<(Pixels, Pixels)>>,
    /// The disk conflict's comparison, made again only when the book or the file changes.
    comparison: Option<Comparison>,
    // A press belongs to a single comparison, including across a page close and reopen.
    comparison_sequence: u64,
}

/// The message ends when the filters or the events that hid the neighbour change.
struct HiddenMove {
    id: String,
    revision: crate::design::memo::Revision,
    filters: timeline::page::Filters,
}

/// The draft beside the file, and what it was made from: the book's revision and the file's
/// stamp (its length and modified time).
struct Comparison {
    revision: crate::design::memo::Revision,
    stamp: Option<(u64, std::time::SystemTime)>,
    review: Review,
}

enum Review {
    Unavailable(String),
    Comparing(timeline::Compared),
    Confirming(timeline::PendingOverwrite),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Repair {
    ReadAgain,
    SaveAgain,
    Ask,
    Cancel,
    Overwrite,
    Reload,
}

impl Comparison {
    /// A write or reload retires the comparison, even if a refused write
    /// leaves the same length and modification time on disk.
    fn resolve(mut self, choice: Repair, book: &mut timeline::Book) -> Option<Self> {
        if self.revision != book.revision() || !book.conflict() {
            return None;
        }
        self.review = match (choice, self.review) {
            (Repair::Ask, Review::Comparing(shown)) => Review::Confirming(shown.ask_to_overwrite()),
            (Repair::Cancel, Review::Confirming(pending)) => Review::Comparing(pending.cancel()),
            (Repair::Overwrite, Review::Confirming(pending)) => {
                book.overwrite(pending);
                return None;
            }
            (Repair::Reload, Review::Comparing(_) | Review::Unavailable(_)) => {
                book.reload_keeping_undo();
                return None;
            }
            (_, review) => review,
        };
        Some(self)
    }
}

impl Review {
    fn shown(&self) -> Result<&timeline::Compared, &str> {
        match self {
            Self::Unavailable(error) => Err(error),
            Self::Comparing(compared) => Ok(compared),
            Self::Confirming(pending) => Ok(pending.compared()),
        }
    }
}

const DETAIL_KEYS: &[kit::KeyRow<()>] = &[kit::KeyRow::new(
    (),
    &[kit::Chord::Plain("escape")],
    "Close event details",
)];

pub(crate) fn key_sections() -> Vec<kit::key_table::Section> {
    vec![
        kit::key_table::Section::in_mode("In event details", "an event is open", DETAIL_KEYS),
        kit::key_table::Section::in_mode(
            "In the event list",
            "an event row has the keyboard",
            kit::key_list::ORDER_KEYS,
        ),
    ]
}

fn leave_field(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let page = &mut root.app.timeline_page;
    let row = page
        .selected
        .as_deref()
        .and_then(|id| root.app.timeline.position(id))
        .and_then(|at| page.view(&root.app.timeline).rows.binary_search(&at).ok());
    if !page.narrow
        && let Some(row) = row
    {
        list::keys(root).set_active(root, row);
        let focus = root.pages.timeline.list.focus_handle(cx, true);
        window.focus(&focus, cx);
    } else if let Some(focus) = &root.pages.timeline.menu_focus {
        window.focus(focus, cx);
    }
}

/// The pinned header takes over for controls that are no longer fully in view.
fn watch_visibility(visible: std::rc::Rc<std::cell::Cell<bool>>) -> impl IntoElement {
    kit::on_prepaint(move |bounds, window, _| {
        let shown =
            bounds.intersect(&window.content_mask().bounds).size.height >= bounds.size.height;
        if visible.replace(shown) != shown {
            window.refresh();
        }
    })
}

fn close_details(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    root.app.timeline_page.select(None);
    let focus = root.pages.timeline.list.focus_handle(cx, true);
    window.focus(&focus, cx);
    cx.notify();
}

pub(super) fn copy_label(kind: Kind) -> &'static str {
    if kind == Kind::Day {
        "Copy link · Splat only"
    } else {
        "Copy link"
    }
}

pub(super) fn copy_done(kind: Kind) -> &'static str {
    if kind == Kind::Day {
        "Copied · Splat only"
    } else {
        "Copied"
    }
}

/// A Lookup result can outlive a Timeline edit. Resolve its link and day at the press.
pub(super) fn copy_event(
    root: &mut SplatRoot,
    owner: &timeline::OfEvent,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if let Some(link) = event_reference(root, owner) {
        copy_link(root, owner, &link, window, cx);
    }
}

pub(super) fn event_reference(root: &SplatRoot, owner: &timeline::OfEvent) -> Option<String> {
    let book = &root.app.timeline;
    if owner.file != book.file() {
        return None;
    }
    let at = book.position(&owner.id)?;
    Some(timeline::reference(
        &book.events()[at],
        book.shape().days()[at],
    ))
}

fn copy_link(
    root: &mut SplatRoot,
    event: &timeline::OfEvent,
    link: &str,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    root.pages.timeline.copied = Some(kit::Copied::write(
        event.clone(),
        link.to_owned(),
        window,
        cx,
    ));
    cx.notify();
}

pub(super) fn copied(root: &SplatRoot, id: &str) -> bool {
    root.pages
        .timeline
        .copied
        .as_ref()
        .and_then(kit::Copied::owner)
        .is_some_and(|event| event.id == id && event.file == root.app.timeline.file())
}

/// Ctrl+S on this page (the root's one owner calls it, `pages::save_key`): save the Timeline now.
pub(crate) fn save_key(root: &mut SplatRoot, _: &mut Context<SplatRoot>) {
    crate::timeline::checks::settle_length(&mut root.app.timeline, None);
    root.app.timeline.save();
}

/// Once per frame, before anything draws: what the app gives the page before it draws.
pub(crate) fn poll(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let on_page = root.app.page == Page::Timeline;
    let came_back = on_page && !root.pages.timeline.shown;
    if root.pages.timeline.shown && !on_page {
        root.app.sessions.follow_play_for_events();
        root.pages.timeline.hidden_move = None;
    }
    root.pages.timeline.shown = on_page;
    if !on_page || !root.app.timeline.conflict() {
        root.pages.timeline.comparison = None;
    }
    let Some(campaign) = root.app.campaigns.active_id() else {
        return;
    };
    // Routing can reveal an event before Timeline's first draw in this campaign.
    // Retire the old selection and list together, even while another page is open.
    if root.app.timeline_page.follow_campaign(campaign) {
        root.pages.timeline.list.reset();
        root.pages.timeline.last_list = None;
        root.pages.timeline.first_whole.set(0);
    }
    if !on_page {
        return;
    }
    let modal = root.modal_open(window, cx);
    let app = &mut root.app;
    if came_back {
        app.timeline_page.reopen();
    }
    app.timeline_page.open_run = app.run_fact.as_ref().map(|fact| fact.id);
    app.timeline.run_open = app.encounters.has_run();
    let encounters = &app.encounters;
    app.timeline_page
        .set_saved_runs(encounters.saved_runs_revision(), || encounters.saved_runs());
    app.timeline_page.dated = app.sessions.current_dated();
    app.timeline_page.tables = app.lookup.index().map(|index| index.loot_sources());
    // Row 123: what a check result can offer to its session's plan, copied once for each read
    // of the campaign's encounters.
    let revision = app.encounters.plan_revision();
    if app.timeline_page.plan_names.revision != revision {
        app.timeline_page
            .plan_names
            .set_targets(revision, app.encounters.plan_kept().names);
    }
    app.timeline_page.modal = modal;
}

/// The page's width: the window less the rail, the side panel and the page's sides.
fn page_width(root: &SplatRoot, window: &Window, cx: &gpui::App) -> Pixels {
    root.page_width(window, cx)
}

/// The open event's column beside the list (`design::side_panel_width`).
fn detail_width(page: Pixels) -> Pixels {
    if page >= LIST_MEASURE + S + detail::SIDE_NOTES + L + HAIRLINE_WIDTH {
        (page - LIST_MEASURE - S).min(PANEL_MAX_WIDTH + LIST_MEASURE)
    } else {
        (page * 0.36).clamp(PANEL_MIN_WIDTH, PANEL_MAX_WIDTH)
    }
}

/// The open event's column (`Column::panel("timeline_detail_panel", …)`): its natural width the
/// page's share, with room for a separate editor on wide displays. The DM drags its
/// edge; the width is kept with the other columns' (`kit::edge`), here and after a restart, and
/// Home on its splitter gives the natural width back.
fn detail_column(page: Pixels) -> kit::EdgeColumn {
    kit::EdgeColumn::new(
        kit::edge::TIMELINE,
        kit::edge::Side::Right,
        detail_width(page),
        PANEL_MIN_WIDTH..=crate::gui::theme::PANEL_DRAG_MAX_WIDTH,
    )
}

/// The page.
pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    // The Add strip sits above the panes, beside Lookup.
    kit::layer::scroll_room(page(root, window, cx), px(0.)).into_any_element()
}

fn page(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) -> AnyElement {
    if root.app.campaigns.active_campaign().is_none() {
        return div().into_any_element();
    }
    let page_width = page_width(root, window, cx);
    {
        let app = &mut root.app;
        let page = &mut app.timeline_page;
        // A filter by a session with no note (deleted, or gone in a sync) shows every session:
        // the filter and its control read this one value, so they never disagree.
        if page
            .list_filters()
            .session
            .is_some_and(|session| match session {
                Session::Named(id) => app.sessions.gv_note_of(id).is_none(),
                Session::Unassigned => app.sessions.gv_notes().is_empty(),
            })
        {
            page.edit_filters(|filters| filters.session = None);
        }
        // A pending reveal is its event's: a changed selection drops it before any draw.
        if page
            .reveal_detail
            .as_ref()
            .is_some_and(|(journey, _)| page.selected.as_deref() != Some(journey.as_str()))
        {
            page.reveal_detail = None;
        }
        // The pickers' sessions and events, made again only where what they list changed.
        let sessions = &app.sessions;
        app.timeline_page.follow_choices(
            sessions.notes_revision(),
            || sessions.note_choices(),
            &app.timeline,
        );
    }
    let context = root.app.timeline_page.header_context(&root.app.timeline);
    let narrow = page_width < TWO_COLUMNS_FROM;
    let top = if root.app.timeline.conflict() || narrow && root.app.timeline_page.selected.is_some()
    {
        None
    } else {
        list::top_session(root)
    };
    let header = kit::page_header(
        "Timeline",
        (!context.is_empty()).then(|| context.into()),
        top.map(|words| kit::secondary_text(words).truncate().into())
            .into_iter()
            .collect(),
    );
    // The kinds' tabs head the page (`kit::tabs::scope`).
    let mut page = kit::tabs::scope_with(div(), "Timeline", "timeline-filter")
        .flex()
        .flex_col()
        .size_full()
        // A field can use Escape first, for example to clear a search.
        .on_key_down(cx.listener(|root, event: &gpui::KeyDownEvent, window, cx| {
            let key = &event.keystroke;
            let ctrl = key.modifiers.secondary(cx);
            if kit::key_table::find(DETAIL_KEYS, &key.key, key.modifiers, ctrl).is_some()
                && root.app.timeline_page.selected.is_some()
                && !root.modal_open(window, cx)
            {
                if kit::field::typing(window) {
                    leave_field(root, window, cx);
                } else {
                    close_details(root, window, cx);
                }
                cx.stop_propagation();
            }
        }))
        .child(header);
    // The buttons and the two columns must use the same read of the file.
    let compared = (root.app.timeline.conflict() && root.app.timeline.unreadable().is_none())
        .then(|| comparison(root));
    if let Some(problem) = problems(root, cx) {
        page = page.child(problem);
        if let Some(compared) = compared {
            return page
                .child(div().flex_1().min_h_0().child(compared))
                .into_any_element();
        }
    }
    let empty = root.app.timeline.events().is_empty() && root.app.timeline.unreadable().is_none();
    page = page.child(add_controls(root, empty, page_width, window, cx));
    if root.app.timeline_page.can_restore_filters() {
        page = page.child(
            kit::h_flex()
                .gap(S)
                .child(kit::secondary_text("Filters changed to show this event."))
                .child(
                    kit::link("timeline-restore-filters", "Restore filters").on_click(cx.listener(
                        |root, _, window, cx| {
                            let page = &mut root.app.timeline_page;
                            if page.restore_filters() {
                                if page.narrow {
                                    close_details(root, window, cx);
                                }
                                cx.notify();
                            }
                        },
                    )),
                ),
        );
    }
    if let Some(words) = root.app.timeline_page.dated.clone() {
        let notice = Notice::warning(timeline::page::as_sentence(&words))
            .choice(Choice::new(MessageChoice::Choice("Play this one"), ()));
        page = page.child(div().pb(S).children(kit::messages::lines(
            "timeline-dated",
            &notices_scope(),
            vec![notice.into_plain()],
            kit::messages::handler(cx, |root, _, _, cx| {
                root.app.timeline_page.play_current = true;
                cx.notify();
            }),
        )));
    }
    page = page.child(kit::gap(XS));
    if empty {
        let scope = list_scope();
        let (footer, _) = footers(root, None, page_width, window, cx);
        return page
            .child(pane(
                "timeline-empty",
                &scope,
                div().into_any_element(),
                None,
                footer,
            ))
            .into_any_element();
    }
    {
        let page_state = &mut root.app.timeline_page;
        if !std::mem::replace(&mut page_state.opened, true) && page_state.scroll_to.is_none() {
            page_state.scroll_to = root.app.timeline.events().len().checked_sub(1);
        }
    }
    root.app.timeline_page.narrow = narrow;
    let open = root
        .app
        .timeline_page
        .selected
        .as_ref()
        .filter(|id| root.app.timeline.position(id).is_some())
        .cloned();
    if !(narrow && open.is_some()) {
        page = page.child(filters(root, page_width, window, cx));
    }
    page = page.child(kit::gap(XS));
    if narrow && let Some(id) = open.as_deref() {
        let back = kit::Button::quiet("timeline-back", "Events")
            .name("All events")
            .icon(icons::HISTORY_BACK)
            .density(Density::Read)
            .on_click(cx.listener(|root, _, window, cx| close_details(root, window, cx)));
        let form = detail::render(root, id, page_width, window, cx);
        // Narrow, the open event's pane holds the list's footer: one scope.
        let scope = detail_scope();
        let (list, mut footer) = footers(root, Some(id), page_width, window, cx);
        footer.extend(notes::footer(root, id, window, cx));
        footer.extend(list);
        return page
            .child(kit::button::inset_toolbar(back))
            .child(pane("timeline-detail-pane", &scope, form, None, footer))
            .into_any_element();
    }
    // Wider rows have a separate column for the first line of the note.
    let measure =
        (page_width - S - detail_width(page_width)).clamp(LIST_MEASURE, LIST_MEASURE * 2.);
    let content = page_width.min(measure + S + detail_width(page_width));
    let column = detail_column(page_width);
    let width = column.width(content, cx);
    let list_width = if open.is_some() {
        content - width - S
    } else {
        page_width.min(measure)
    };
    let body = list::render(root, list_width, cx);
    let scope = list_scope();
    let form_width = width - L - HAIRLINE_WIDTH;
    let (footer, mut event_footer) = footers(root, open.as_deref(), form_width, window, cx);
    let height = list::height(root.app.timeline_page.view(&root.app.timeline).rows.len());
    let list = pane("timeline-list-pane", &scope, body, height, footer);
    if narrow {
        return page.child(list).into_any_element();
    }
    let Some(id) = open else {
        return page
            .child(div().flex_1().min_h_0().max_w(measure).child(list))
            .into_any_element();
    };
    // The two columns share the list's measure and the detail's natural width. Dragging
    // the detail wider takes room from the list.
    let form = detail::render(root, &id, form_width, window, cx);
    event_footer.extend(notes::footer(root, &id, window, cx));
    let detail = kit::v_flex()
        .size_full()
        .pl(L)
        .border_l(HAIRLINE_WIDTH)
        .border_color(colors().hairline)
        .child(pane(
            "timeline-detail-pane",
            &detail_scope(),
            form,
            None,
            event_footer,
        ));
    page.child(
        kit::flex_row()
            .flex_1()
            .min_h_0()
            .w(content)
            .child(div().flex_1().min_w_0().h_full().pr(S).child(list))
            .child(column.render(content, detail, window, cx)),
    )
    .into_any_element()
}

/// The scope of the page's notices above the panes: they have no Undo, and no surface.
fn notices_scope() -> kit::UndoScope {
    kit::UndoScope::new("timeline-notices")
}

/// The Undo scope of the event list (`kit::undo_key`).
fn list_scope() -> kit::UndoScope {
    kit::UndoScope::new("timeline-list")
}

/// The Undo scope of the open event's column (`kit::undo_key`).
pub(super) fn detail_scope() -> kit::UndoScope {
    kit::UndoScope::new("timeline-detail")
}

/// A column with its body and its message footer under it, the surface of `scope`.
fn pane(
    id: &'static str,
    scope: &kit::UndoScope,
    body: AnyElement,
    body_height: Option<Pixels>,
    footer: Vec<AnyElement>,
) -> impl IntoElement {
    scope
        .surface(div().id(id))
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .h_full()
        .child(
            div()
                .flex_1()
                .min_h_0()
                .when_some(body_height, |area, height| area.max_h(height))
                .child(body),
        )
        .children(kit::panes::message_footer(id, footer))
}

/// Put results in the same keyboard scope as the controls that produced them.
/// A deletion stays with the list, even if another event is open.
fn footers(
    root: &mut SplatRoot,
    open: Option<&str>,
    form_width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (Vec<AnyElement>, Vec<AnyElement>) {
    let app = &mut root.app;
    let offer = open.and_then(|id| app.sessions.shown_link_offer(&app.timeline, id));
    let history = kit::messages::Footer::new("timeline-footer", window, cx);
    let detail = kit::messages::Footer::new("timeline-event-footer", window, cx);
    let lines = app
        .timeline_page
        .list_messages(
            &history.frame,
            &detail.frame,
            &app.timeline,
            &mut app.sessions,
            open,
            offer.as_ref(),
        )
        .into_plain();
    let (mut list, mut event, mut older) = (Vec::new(), Vec::new(), Vec::new());
    for line in lines {
        let press = line.press_undo().or_else(|| line.press_choice(0));
        let target = match press {
            Some(press) => match press.id {
                ListAct::UndoAdd | ListAct::UndoPlace => {
                    let shown = press
                        .ticket
                        .as_ref()
                        .and_then(|ticket| app.timeline.results.acts.get_by(ticket));
                    let owner = shown.as_ref().map(|shown| shown.value().id());
                    if owner.is_some() && owner == open {
                        &mut event
                    } else if press.id == ListAct::UndoAdd
                        && (open.is_some() || owner.is_some_and(|id| !app.timeline.latest_add(id)))
                    {
                        &mut older
                    } else {
                        &mut list
                    }
                }
                ListAct::UndoRemove | ListAct::File(_) => &mut list,
                _ if open.is_some() => &mut event,
                _ => &mut list,
            },
            None => &mut list,
        };
        target.push(line);
    }
    let handle = || {
        let open = open.map(str::to_owned);
        kit::messages::handler(cx, move |root, press, _, cx| {
            let app = &mut root.app;
            let offer = open
                .as_deref()
                .filter(|_| press.id == ListAct::UpdateLinks)
                .and_then(|id| app.sessions.event_link_offer(&app.timeline, id));
            app.timeline_page
                .footer_act(press, &mut app.timeline, &mut app.sessions, offer);
            cx.notify();
        })
    };
    let list_scope = if app.timeline_page.narrow && open.is_some() {
        detail_scope()
    } else {
        list_scope()
    };
    let mut main = kit::messages::lines(history, &list_scope, list, handle());
    if let Some(pending) = &root.pages.timeline.hidden_move {
        if pending.revision == app.timeline.revision()
            && &pending.filters == app.timeline_page.list_filters()
        {
            let id = pending.id.clone();
            let action = kit::link("timeline-move-show-all", "Show all events").on_click(
                kit::clicked(cx, move |root| {
                    let app = &mut root.app;
                    app.timeline_page.show_all();
                    app.timeline_page.scroll_to = app.timeline.position(&id);
                    root.pages.timeline.hidden_move = None;
                }),
            );
            main.insert(
                0,
                kit::Message::new(
                    kit::Tone::Info,
                    "The next event is hidden. Clear the filters to move one place.",
                )
                .action(action)
                .into_any_element(),
            );
        } else {
            root.pages.timeline.hidden_move = None;
        }
    }
    main.extend(kit::messages::older_lines(
        "timeline-older",
        &list_scope,
        older,
        handle(),
    ));
    // A field owns Ctrl+Z until the mouse goes down on Undo. Reserve
    // the key's width so the button cannot wrap away before mouse up.
    let event = kit::messages::panel_lines(
        detail,
        &detail_scope(),
        event,
        window,
        kit::panes::footer_width(form_width),
        handle(),
    );
    (main, event)
}

/// What stops the timeline from saving (`timeline::page::problems`): a file that cannot be read
/// (`Try again`, and for a gone file `Save this timeline there again`), or a file that
/// changed under the draft (keep the file or confirm replacing the compared version).
fn problems(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let book = &root.app.timeline;
    let comparison = root.pages.timeline.comparison.as_ref();
    let sequence = root.pages.timeline.comparison_sequence;
    let id = comparison.map_or_else(
        || "timeline-problem".into(),
        |_| ElementId::Name(format!("timeline-problem-{sequence}").into()),
    );
    let resolve = move |root: &mut SplatRoot, choice: Repair| {
        let state = &mut root.pages.timeline;
        if sequence == state.comparison_sequence {
            state.comparison = state
                .comparison
                .take()
                .and_then(|kept| kept.resolve(choice, &mut root.app.timeline));
        }
    };
    let message = if let Some(error) = book.unreadable() {
        let mut message = FaultMessage::new(&Unread(error.to_owned())).choice(Choice::new(
            MessageChoice::Choice("Try again"),
            Repair::ReadAgain,
        ));
        if book.gone() {
            message = message.choice(Choice::new(
                MessageChoice::Choice("Save this timeline there again"),
                Repair::SaveAgain,
            ));
        }
        message
    } else if book.conflict() {
        let review = &comparison?.review;
        if let Review::Comparing(shown) = review {
            let choose = kit::on_edit(cx, move |root, choice| {
                resolve(
                    root,
                    match choice {
                        crate::design::DraftChoice::Keep => Repair::Ask,
                        crate::design::DraftChoice::Discard => Repair::Reload,
                    },
                )
            });
            let message = kit::Message::new(
                kit::Tone::Warning,
                crate::design::outcome::fault_words(&Changed(false)).to_string(),
            )
            .copy_draft("timeline-copy-draft", shown.texts().0.clone())
            .draft_choices(
                ("timeline-overwrite", "Overwrite with my draft…"),
                ("timeline-reload", crate::design::RELOAD_DRAFT),
                kit::outcome::DraftRisk::ConfirmNext,
                choose,
            );
            return Some(div().pb(L).child(message).into_any_element());
        }
        let confirming = matches!(review, Review::Confirming(_));
        let mut message = FaultMessage::new(&Changed(confirming));
        if confirming {
            message = message
                .choice(Choice::new(MessageChoice::Choice("Cancel"), Repair::Cancel))
                .choice(Choice::new(
                    MessageChoice::Lose(crate::design::OVERWRITE_DRAFT),
                    Repair::Overwrite,
                ));
        } else {
            message = message.choice(Choice::new(
                MessageChoice::Choice(crate::design::RELOAD_DRAFT),
                Repair::Reload,
            ));
        }
        message
    } else {
        return None;
    };
    Some(
        div()
            .pb(L)
            .children(kit::messages::lines(
                id,
                &notices_scope(),
                vec![message.into_plain()],
                kit::messages::handler(cx, move |root, press, _, cx| {
                    match press.id {
                        Repair::ReadAgain => root.app.timeline.retry_read(),
                        Repair::SaveAgain => root.app.timeline.save_again(),
                        choice => resolve(root, choice),
                    }
                    cx.notify();
                }),
            ))
            .into_any_element(),
    )
}

/// `Timeline.md` cannot be read: the book's words.
struct Unread(String);

impl crate::design::outcome::Fault for Unread {
    fn severity(&self) -> crate::design::outcome::Severity {
        crate::design::outcome::Severity::CannotRead
    }
    fn cause(&self) -> crate::design::outcome::Sentence {
        timeline::page::as_sentence(&self.0)
    }
}

/// `Timeline.md` changed on disk under the DM's unsaved edit.
struct Changed(bool);

impl crate::design::outcome::Fault for Changed {
    fn severity(&self) -> crate::design::outcome::Severity {
        crate::design::outcome::Severity::NeedsFixing
    }
    fn cause(&self) -> crate::design::outcome::Sentence {
        if self.0 {
            crate::sentence!("Replace Timeline.md with your draft? You cannot undo this.")
        } else {
            crate::sentence!(
                "Timeline.md changed on disk. Choose “Use disk version” to reload the file. You can undo the reload."
            )
        }
    }
}

/// The draft and the file side by side while the file changed under the draft
/// (`design::draft_comparison_styled`): aligned line by line, each difference marked, in the
/// source's monospace. The file is read again only when the book or the file's stamp changes.
fn comparison(root: &mut SplatRoot) -> AnyElement {
    let book = &root.app.timeline;
    let revision = book.revision();
    let stamp = book
        .path()
        .and_then(|path| std::fs::metadata(path).ok())
        .and_then(|meta| Some((meta.len(), meta.modified().ok()?)));
    let state = &mut root.pages.timeline;
    let kept = &mut state.comparison;
    if kept
        .as_ref()
        .is_none_or(|kept| kept.revision != revision || kept.stamp != stamp)
    {
        state.comparison_sequence += 1;
        *kept = Some(Comparison {
            revision,
            stamp,
            review: match book.conflict_comparison() {
                Ok(shown) => Review::Comparing(shown),
                Err(error) => Review::Unavailable(error),
            },
        });
    }
    match kept.as_ref().map(|kept| kept.review.shown()) {
        Some(Ok(shown)) => {
            let (draft, disk) = shown.texts();
            let id = ElementId::Name(SharedString::from(format!(
                "timeline-conflict-{}",
                book.path()
                    .map(|path| path.display().to_string())
                    .unwrap_or_default()
            )));
            kit::DraftComparison::new(id, draft, disk)
                .source()
                .into_any_element()
        }
        Some(Err(error)) => {
            kit::Message::new(kit::Tone::Error, error.to_owned()).into_any_element()
        }
        None => div().into_any_element(),
    }
}

/// A new event needs a kind. The first button is always visible.
pub(super) fn new_item(root: &mut SplatRoot) {
    let book = &root.app.timeline;
    root.pages.timeline.focus_add = !book.conflict() && book.unreadable().is_none();
}

/// Add an event of `kind` to the session new events go to, and open it.
fn add_kind(root: &mut SplatRoot, kind: Kind) {
    let current = root.app.sessions.timeline_destination();
    let id = root.app.timeline.add(kind, current);
    let app = &mut root.app;
    app.timeline_page.record_added(id, &mut app.timeline);
}

const ADD_TO: &str = "Add to";
const UNTIL_LEAVING: &str = "Until you leave Timeline";
const RECORD_FIGHT: &str = "Record fight";
const FIGHT_HELP: &str = "Saves an event. Plan fights in Session.";
const DESTINATION_WIDTH: Pixels = px(crate::design::tokens::READER_MEASURE / 4.0);

/// Where the next manual entry goes. This belongs to Add even when the detail replaces the list.
fn destination(
    root: &mut SplatRoot,
    back: Option<String>,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    if root.app.timeline_page.session_choices.is_empty() {
        return kit::h_flex()
            .gap(S)
            .child(kit::secondary_text("No sessions yet"))
            .child(
                kit::Link::new("timeline-create-session", "New session…")
                    .name("New session")
                    .on_click(cx.listener(|root, _, _, cx| {
                        root.app.sessions.gv_start_new_session();
                        cx.notify();
                    })),
            )
            .into_any_element();
    }
    let current = root.app.sessions.timeline_destination();
    let mut new_events = kit::Picker::new(
        "timeline-new-events-session",
        "Session for new events",
        pickers::sessions().excluding(Session::Unassigned),
        cx,
    )
    .search_name("Find a session")
    .clear("No session")
    .width(DESTINATION_WIDTH);
    new_events = match current.and_then(|id| Some((id, pickers::session_words(root, id)?))) {
        Some((id, words)) => new_events.chosen(
            timeline::page::short_session(&words).to_owned(),
            Some(Session::Named(id)),
        ),
        None => new_events.chosen("No session", None),
    };
    kit::h_flex()
        .id("timeline-destination")
        .flex_none()
        .with_tooltip(
            "New events go here until you leave Timeline. Play stays in the same session.",
        )
        .gap(S)
        .child(kit::secondary_text(ADD_TO))
        .child(new_events.on_pick(|root, pick, _, cx| {
            let chosen = match pick {
                kit::Pick::Row(session) => session.id(),
                kit::Pick::Clear | kit::Pick::Create(_) => None,
            };
            root.app.sessions.send_next_event_to(chosen);
            cx.notify();
            kit::Answer::Took
        }))
        .when_some(back, |row, name| {
            row.child(
                kit::v_flex()
                    .items_start()
                    .child(kit::secondary_text(UNTIL_LEAVING))
                    .child(
                        kit::link("timeline-return-to-play", name)
                            .on_click(kit::clicked(cx, |root| {
                                root.app.sessions.follow_play_for_events()
                            })),
                    ),
            )
        })
        .into_any_element()
}

/// The first entry can precede the clock. Keep every kind available without
/// showing the populated list's whole strip in the empty state.
fn add_controls(
    root: &mut SplatRoot,
    empty: bool,
    page_width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let focus_add = std::mem::take(&mut root.pages.timeline.focus_add);
    let blocked = root
        .app
        .timeline
        .unreadable()
        .is_some()
        .then_some("The timeline file must be repaired first.");
    let playing = root.app.sessions.gv_list_playing();
    let back = (root.app.sessions.timeline_destination() != playing).then(|| {
        if playing.is_some() && playing == root.app.sessions.gv_explicit_play() {
            return "Use playing session".into();
        }
        let name = playing.and_then(|id| pickers::session_words(root, id));
        let name = name
            .as_deref()
            .map(timeline::page::short_session)
            .unwrap_or("No session");
        format!("Use {name}")
    });
    let id = |kind: Kind| ElementId::Name(format!("timeline-add-{}", kind.word()).into());
    let day = kit::focus::own_handle(&id(Kind::Day), window, cx);
    if focus_add {
        window.focus(&day, cx);
    }
    let label = |kind: Kind| {
        if kind == Kind::Encounter {
            RECORD_FIGHT
        } else {
            kind.word()
        }
    };
    let menu = |mut menu: kit::MenuButton, kinds: Vec<Kind>| {
        for kind in kinds {
            let mut item = kit::MenuItem::new(label(kind));
            if kind == Kind::Encounter {
                item = item.detail(FIGHT_HELP);
            }
            menu = menu.item(
                item.icon(kind_icon(kind))
                    .blocked(blocked)
                    .on_click(kit::clicked(cx, move |root| add_kind(root, kind))),
            );
        }
        menu
    };
    if empty {
        let first = kit::Button::primary(id(Kind::Day), "Day 1")
            .icon(icons::ADD)
            .name("Start with day 1")
            .track(&day)
            .on_click(kit::clicked(cx, |root| add_kind(root, Kind::Day)));
        let other = menu(
            kit::MenuButton::new(
                "timeline-first-kinds",
                kit::Button::quiet("timeline-first-other", "Other events").icon_after(icons::DOWN),
            ),
            ADD_KINDS
                .into_iter()
                .filter(|&kind| kind != Kind::Day)
                .collect(),
        );
        return super::page_empty(
            crate::Page::Timeline,
            icons::TIMELINE,
            "Nothing on the timeline yet",
            Some("The first day starts the clock. Fights you run appear here automatically."),
            kit::v_flex()
                .items_start()
                .gap(S)
                .child(kit::empty::steps([first]).child(other))
                .child(destination(root, back, cx)),
        );
    }
    // On the list, Day and Long rest stay on the line. Use any remaining
    // room before sharing `More actions for adding events`.
    let buttons = ADD_KINDS.map(|kind| {
        let button = kit::Button::quiet(id(kind), label(kind))
            .icon(icons::ADD)
            .when(kind == Kind::Day, |button| button.track(&day))
            .name(if kind == Kind::Encounter {
                RECORD_FIGHT.to_owned()
            } else if let Some(rest) = crate::rests::Rest::of_kind(kind) {
                rest.record_label().to_owned()
            } else {
                format!("Add {}", kind.word())
            })
            .when(kind == Kind::Encounter, |button| button.hint(FIGHT_HELP))
            .density(Density::Read)
            .blocked(blocked);
        (kind, button)
    });
    let destination_width = if root.app.timeline_page.session_choices.is_empty() {
        kit::measure::width(window, Type::Small, "No sessions yet")
            + S
            + kit::measure::width(window, Type::Body, "New session…")
            + S
    } else {
        kit::measure::width(window, Type::Small, ADD_TO) + S + DESTINATION_WIDTH
    };
    let buttons_width = buttons
        .iter()
        .fold(px(0.0), |sum, (_, button)| sum + button.width(window))
        + XS * (ADD_KINDS.len() - 1) as f32;
    let return_width = back.as_ref().map_or(px(0.), |name| {
        S + kit::measure::width(window, Type::Body, name).max(kit::measure::width(
            window,
            Type::Small,
            UNTIL_LEAVING,
        ))
    });
    let room = page_width - destination_width - return_width - M;
    let fits = buttons_width <= room;
    let mut remaining = room - kit::IconButton::SIZE;
    let mut visible = Vec::new();
    for kind in [
        Kind::Day,
        Kind::LongRest,
        Kind::Travel,
        Kind::ShortRest,
        Kind::Encounter,
        Kind::Event,
    ] {
        let width = buttons
            .iter()
            .find(|(k, _)| *k == kind)
            .expect("every kind")
            .1
            .width(window)
            + XS;
        // Keep a prefix of the priority order. Otherwise a shorter button (Fight)
        // can appear when the window shrinks and disappear again as it grows.
        if !fits && !matches!(kind, Kind::Day | Kind::LongRest) && width > remaining {
            break;
        }
        visible.push(kind);
        remaining -= width;
    }
    let shown = |kind: &Kind| visible.contains(kind);
    let mut strip = kit::h_flex().gap(XS).flex_none().children(
        buttons
            .into_iter()
            .filter(|(kind, _)| shown(kind))
            .map(|(kind, button)| {
                button.on_click(kit::clicked(cx, move |root| add_kind(root, kind)))
            }),
    );
    if !fits {
        let rest: Vec<Kind> = ADD_KINDS
            .iter()
            .copied()
            .filter(|kind| !shown(kind))
            .collect();
        let hint = rest
            .iter()
            .map(|&kind| label(kind))
            .collect::<Vec<_>>()
            .join(", ");
        strip = strip.child(menu(
            kit::MenuButton::icon(
                "timeline-add-more",
                kit::IconButton::more("timeline-add-more-button", "adding events").hint(hint),
            ),
            rest,
        ));
    }
    kit::wrapping_row()
        .gap(M)
        .pb(S)
        .child(destination(root, back, cx))
        .child(strip)
}

/// Keep the two list filters together when they wrap below the kinds.
fn filters(
    root: &mut SplatRoot,
    page_width: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let keys = list::keys(root);
    const SESSION_WIDTH: Pixels = px(150.0);
    let search_width = px(160.0).min(page_width - S - SESSION_WIDTH);
    let page = &root.app.timeline_page;
    let chosen = FILTERS
        .iter()
        .position(|(filter, _)| *filter == page.list_filters().kind)
        .unwrap_or(0);
    let tabs = kit::Segmented::new("timeline-filter", FILTERS.map(|(_, words)| words), chosen)
        .on_select(cx.listener(|root, index: &usize, _, cx| {
            if let Some((filter, _)) = FILTERS.get(*index) {
                root.app
                    .timeline_page
                    .edit_filters(|filters| filters.kind = *filter);
                cx.notify();
            }
        }));
    let search = kit::TextField::new("timeline-search", page.list_filters().search.clone())
        .search()
        .clearable("timeline-clear", "Clear timeline search")
        .placeholder("Find an event…")
        .name("Search the timeline")
        .width(search_width)
        .on_change(cx.listener(|root, words: &str, _, cx| {
            // A filter or a search changes the list, not the open event.
            root.app
                .timeline_page
                .edit_filters(|filters| filters.search = words.to_owned());
            cx.notify();
        }));
    let mut session = kit::Picker::new(
        "timeline-session-filter",
        "Show one session",
        pickers::sessions(),
        cx,
    )
    .search_name("Find a session")
    .clear("All sessions")
    .width(SESSION_WIDTH);
    session = match page.list_filters().session {
        None => session.chosen("All sessions", None),
        Some(key) => match page.session_choices.get(&key) {
            Some(row) => session.chosen(row.words, Some(key)),
            None => session.chosen("All sessions", None),
        },
    };
    let session = session.on_pick(|root, pick, _, cx| {
        root.app.timeline_page.edit_filters(|filters| {
            filters.session = match pick {
                kit::Pick::Row(id) => Some(id),
                kit::Pick::Clear | kit::Pick::Create(_) => None,
            };
        });
        cx.notify();
        kit::Answer::Took
    });
    let choices = !page.session_choices.is_empty();
    let controls = kit::h_flex()
        .gap(S)
        .child(keys.field(search, cx))
        .children(choices.then_some(session));
    let session_width = if choices { S + SESSION_WIDTH } else { px(0.0) };
    if tabs.width(window) + L + search_width + session_width <= page_width {
        kit::h_flex()
            .gap(L)
            .child(tabs)
            .child(controls)
            .into_any_element()
    } else {
        kit::v_flex()
            .gap(S)
            .child(tabs)
            .child(controls)
            .into_any_element()
    }
}
