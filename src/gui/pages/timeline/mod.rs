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

use crate::design::outcome::{Choice, FaultMessage, MessageChoice, Notice, PaneFrame};
use crate::gui::kit::WithTooltip as _;
use crate::gui::theme::{
    Density, HAIRLINE_WIDTH, L, LIST_MEASURE, M, PANEL_MAX_WIDTH, PANEL_MIN_WIDTH, S, Type, XS,
    colors,
};
use crate::gui::{SplatRoot, icons, kit};
use crate::timeline::page::{ADD_KINDS, FILTERS};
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
    /// The list's keys and its virtual scroll (`kit::KeyList`).
    pub(crate) list: crate::gui::kit::KeyList,
    /// The list's rows by their events, kept for the list's view (`list::index`).
    pub(crate) index: crate::gui::kit::KeptIndex,
    /// Event editors shared with the session plan.
    notes: notes::State,
    /// The open event's form's scroll.
    pub(crate) form: ScrollHandle,
    /// The form's `Link text` section is open.
    pub(crate) link_open: bool,
    /// The open event's column and its title line, as the last frame laid them out: their
    /// heights, for whether the title line scrolls with the form (`detail::render`).
    pub(crate) detail_room: std::rc::Rc<std::cell::Cell<(Pixels, Pixels)>>,
    /// The disk conflict's comparison, made again only when the book or the file changes.
    comparison: Option<Comparison>,
}

/// The draft beside the file, and what it was made from: the book's revision and the file's
/// stamp (its length and modified time).
struct Comparison {
    revision: crate::design::memo::Revision,
    stamp: Option<(u64, std::time::SystemTime)>,
    // A new control identity prevents a mouse-down on one version from
    // approving a different one on mouse-up.
    sequence: u64,
    texts: Result<timeline::Compared, String>,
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
    root.pages.timeline.shown = on_page;
    if !on_page || !root.app.timeline.conflict() {
        root.pages.timeline.comparison = None;
    }
    if !on_page || root.app.campaigns.active_campaign().is_none() {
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
    (page * 0.36).clamp(PANEL_MIN_WIDTH, PANEL_MAX_WIDTH)
}

/// The open event's column (`Column::panel("timeline_detail_panel", …)`): its natural width the
/// page's share, at least `PANEL_MIN_WIDTH` and at most `PANEL_DRAG_MAX_WIDTH`. The DM drags its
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
    // Menus above the panes (and above a single open event) stay clear of Lookup.
    div()
        .relative()
        .size_full()
        .child(kit::layer::room_start(px(0.0)))
        .child(page(root, window, cx))
        .child(kit::layer::room_end())
        .into_any_element()
}

fn page(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) -> AnyElement {
    let Some(campaign) = root.app.campaigns.active_campaign().map(|c| c.id) else {
        return div().into_any_element();
    };
    let page_width = page_width(root, window, cx);
    {
        let app = &mut root.app;
        let page = &mut app.timeline_page;
        // Only a real change: the first show can already have an event to reveal.
        if page.campaign.is_some_and(|old| old != campaign) {
            *page = timeline::page::TimelinePage {
                open_run: page.open_run,
                plan_names: std::mem::take(&mut page.plan_names),
                modal: page.modal,
                ..Default::default()
            };
        }
        page.campaign = Some(campaign);
        // A filter by a session with no note (deleted, or gone in a sync) shows every session:
        // the filter and its control read this one value, so they never disagree.
        if page
            .session
            .is_some_and(|id| app.sessions.gv_note_of(id).is_none())
        {
            page.session = None;
        }
        // A pending reveal is its journey's: a changed selection drops it before any draw.
        if page
            .reveal_checks
            .as_ref()
            .is_some_and(|(journey, _)| page.selected.as_deref() != Some(journey.as_str()))
        {
            page.reveal_checks = None;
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
    let header = kit::page_header(
        "Timeline",
        (!context.is_empty()).then(|| context.into()),
        Vec::new(),
    );
    // The kinds' tabs head the page (`kit::tabs::scope`).
    let mut page = kit::tabs::scope_with(div(), "Timeline", "timeline-filter")
        .flex()
        .flex_col()
        .size_full()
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
    page = page.child(add_strip(root, page_width, window, cx));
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
    let book = &root.app.timeline;
    if book.events().is_empty() && book.unreadable().is_none() {
        let start = kit::Button::primary("timeline-start", "Start with day 1").on_click(
            kit::clicked(cx, |root| {
                let current = root.app.sessions.take_timeline_destination();
                let id = root.app.timeline.add(Kind::Day, current);
                let app = &mut root.app;
                app.timeline_page.record_added(id, &mut app.timeline);
            }),
        );
        let body = super::page_empty(
            crate::Page::Timeline,
            icons::TIMELINE,
            "Nothing on the timeline yet",
            Some(
                "Start with the first day. Each fight you run appears here by itself, in its session.",
            ),
            Some(start),
        );
        let scope = list_scope();
        let footer = list_footer(root, None, &scope, cx);
        return page
            .child(pane(
                "timeline-empty",
                &scope,
                body.into_any_element(),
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
    let narrow = page_width < TWO_COLUMNS_FROM;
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
    root.app
        .sessions
        .expire_event_link_undo(true, &root.app.timeline);
    if narrow && let Some(id) = open.as_deref() {
        let back = kit::Button::quiet("timeline-back", "All events")
            .icon(icons::HISTORY_BACK)
            .line_start()
            .density(Density::Read)
            .on_click(kit::clicked(cx, |root| {
                root.app.timeline_page.select(None);
            }));
        let form = detail::render(root, id, page_width, window, cx);
        // Narrow, the open event's pane holds the list's footer: one scope.
        let scope = detail_scope();
        let footer = list_footer(root, Some(id), &scope, cx);
        return page
            .child(kit::h_flex().pl(back.hang()).child(back))
            .child(pane("timeline-detail-pane", &scope, form, footer))
            .into_any_element();
    }
    let content = page_width.min(LIST_MEASURE + detail_width(page_width));
    let column = detail_column(page_width);
    let width = column.width(content, cx);
    let list_width = if open.is_some() {
        content - width - S
    } else {
        page_width.min(LIST_MEASURE)
    };
    let body = list::render(root, list_width, cx);
    let scope = list_scope();
    let footer = list_footer(root, open.as_deref(), &scope, cx);
    let list = pane("timeline-list-pane", &scope, body, footer);
    if narrow {
        return page.child(list).into_any_element();
    }
    let Some(id) = open else {
        return page
            .child(div().flex_1().min_h_0().max_w(LIST_MEASURE).child(list))
            .into_any_element();
    };
    // The two columns share the list's measure and the detail's natural width. Dragging
    // the detail wider takes room from the list.
    let form = detail::render(root, &id, width - L - HAIRLINE_WIDTH, window, cx);
    let detail = detail_scope()
        .surface(div())
        .size_full()
        .pl(L)
        .border_l(HAIRLINE_WIDTH)
        .border_color(colors().hairline)
        .child(form);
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
    footer: Vec<AnyElement>,
) -> impl IntoElement {
    scope
        .surface(div().id(id))
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .h_full()
        .child(div().flex_1().min_h_0().child(body))
        .when(!footer.is_empty(), |pane| {
            pane.child(
                kit::v_flex()
                    .gap(S)
                    .pt(S)
                    .pb(S)
                    .border_t(HAIRLINE_WIDTH)
                    .border_color(colors().hairline)
                    .children(footer),
            )
        })
}

/// The list's footer (`TimelinePage::list_messages`): the link update after a rename and its
/// Undo, the open event's rest ruling, the file's notices, a removal and an add.
fn list_footer(
    root: &mut SplatRoot,
    open: Option<&str>,
    scope: &kit::UndoScope,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let app = &mut root.app;
    let offer = open.and_then(|id| app.sessions.shown_link_offer(&app.timeline, id));
    let frame = PaneFrame::new();
    let lines = app
        .timeline_page
        .list_messages(
            &frame,
            &app.timeline,
            &mut app.sessions,
            open,
            offer.as_ref(),
        )
        .into_plain();
    let open = open.map(str::to_owned);
    kit::messages::lines(
        "timeline-footer",
        scope,
        lines,
        kit::messages::handler(cx, move |root, press, _, cx| {
            let app = &mut root.app;
            let offer = open
                .as_deref()
                .and_then(|id| app.sessions.event_link_offer(&app.timeline, id));
            app.timeline_page
                .footer_act(press, &mut app.timeline, &mut app.sessions, offer);
            cx.notify();
        }),
    )
}

/// What stops the timeline from saving (`timeline::page::problems`): a file that cannot be read
/// (`Read the file again`, and for a gone file `Save this timeline there again`), or a file that
/// changed under the draft (`Overwrite with my timeline`, then `Reload and lose my timeline`).
fn problems(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Repair {
        ReadAgain,
        SaveAgain,
        Overwrite,
        Reload,
    }
    let book = &root.app.timeline;
    let comparison = root.pages.timeline.comparison.as_ref();
    let shown = comparison
        .and_then(|kept| kept.texts.as_ref().ok())
        .cloned();
    let id = comparison.map_or_else(
        || "timeline-problem".into(),
        |kept| ElementId::Name(format!("timeline-problem-{}", kept.sequence).into()),
    );
    let message = if let Some(error) = book.unreadable() {
        let mut message = FaultMessage::new(&Unread(error.to_owned())).choice(Choice::new(
            MessageChoice::Choice("Read the file again"),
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
        let mut message = FaultMessage::new(&Changed);
        if shown.is_some() {
            message = message.choice(Choice::new(
                MessageChoice::Choice("Overwrite with my timeline"),
                Repair::Overwrite,
            ));
        }
        message.choice(Choice::new(
            MessageChoice::Lose("Reload and lose my timeline"),
            Repair::Reload,
        ))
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
                    let book = &mut root.app.timeline;
                    match press.id {
                        Repair::ReadAgain => book.reload(),
                        Repair::SaveAgain => book.save_again(),
                        Repair::Overwrite => {
                            if let Some(shown) = &shown {
                                book.overwrite(shown);
                                // A stale press must show a new comparison even if
                                // the file kept its length and modification time.
                                root.pages.timeline.comparison = None;
                            }
                        }
                        Repair::Reload => book.reload_keeping_undo(),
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
struct Changed;

impl crate::design::outcome::Fault for Changed {
    fn severity(&self) -> crate::design::outcome::Severity {
        crate::design::outcome::Severity::NeedsFixing
    }
    fn cause(&self) -> crate::design::outcome::Sentence {
        timeline::page::as_sentence(crate::timeline::CHANGED_UNDER_DRAFT)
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
    let kept = &mut root.pages.timeline.comparison;
    if kept
        .as_ref()
        .is_none_or(|kept| kept.revision != revision || kept.stamp != stamp)
    {
        *kept = Some(Comparison {
            revision,
            stamp,
            sequence: kept.as_ref().map_or(1, |last| last.sequence + 1),
            texts: book.conflict_comparison(),
        });
    }
    match kept.as_ref().map(|kept| &kept.texts) {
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
        Some(Err(error)) => kit::Message::new(kit::Tone::Error, error.clone()).into_any_element(),
        None => div().into_any_element(),
    }
}

/// Add an event of `kind` to the session new events go to, and open it.
fn add_kind(root: &mut SplatRoot, kind: Kind) {
    let current = root.app.sessions.take_timeline_destination();
    let id = root.app.timeline.add(kind, current);
    let app = &mut root.app;
    app.timeline_page.record_added(id, &mut app.timeline);
}

/// A kind's word on the Add strip. A fight here is a Timeline event with no encounter, so its
/// button says so; the plan's `Fight` picks an encounter.
fn add_word(kind: Kind) -> &'static str {
    if let Some(rest) = crate::rests::Rest::of_kind(kind) {
        return rest.record_label();
    }
    match kind {
        Kind::Encounter => "Fight event",
        kind => kind.word(),
    }
}

const ADD_TO: &str = "Add to";
const DESTINATION_WIDTH: Pixels = px(crate::design::tokens::READER_MEASURE / 4.0);

/// Where the next manual entry goes. This belongs to Add even when the detail replaces the list.
fn destination(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> impl IntoElement {
    let current = root.app.sessions.timeline_destination();
    let mut new_events = kit::Picker::new(
        "timeline-new-events-session",
        "Next Timeline entry",
        pickers::Sessions,
        cx,
    )
    .search_name("Find a session")
    .clear("No session")
    .width(DESTINATION_WIDTH);
    new_events = match current.and_then(|id| Some((id, pickers::session_words(root, id)?))) {
        Some((id, words)) => {
            new_events.chosen(timeline::page::short_session(&words).to_owned(), Some(id))
        }
        None => new_events.chosen("No session", None),
    };
    kit::h_flex()
        .id("timeline-destination")
        .flex_none()
        .with_tooltip(
            "Choose a session for the next Timeline entry. Play stays in the same session.",
        )
        .gap(S)
        .child(kit::secondary_text(ADD_TO))
        .child(new_events.on_pick(|root, pick, _, cx| {
            let chosen = match pick {
                kit::Pick::Row(id) => Some(id),
                kit::Pick::Clear | kit::Pick::Create(_) => None,
            };
            root.app.sessions.send_next_event_to(chosen);
            cx.notify();
            kit::Answer::Took
        }))
}

/// The destination and one quiet button for each kind; blocked while the file must be repaired. Fight and
/// Long rest stay on the line; when the line has no room for every kind, the rarer kinds share
/// `More Add actions`.
fn add_strip(
    root: &mut SplatRoot,
    page_width: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> impl IntoElement {
    let blocked = root
        .app
        .timeline
        .unreadable()
        .is_some()
        .then_some("The timeline file must be repaired first.");
    let buttons = ADD_KINDS.map(|kind| {
        let button = kit::Button::quiet(
            SharedString::from(format!("timeline-add-{}", kind.word())),
            add_word(kind),
        )
        .when(
            page_width >= px(crate::design::tokens::READER_MEASURE),
            |button| button.icon(kind_icon(kind)),
        )
        .name(if let Some(rest) = crate::rests::Rest::of_kind(kind) {
            rest.record_label().to_owned()
        } else {
            format!("Add {}", add_word(kind))
        })
        .when(kind == Kind::Encounter, |button| {
            button.hint("Adds a fight to the timeline. To plan an encounter, use a session’s plan.")
        })
        .density(Density::Read)
        .blocked(blocked);
        (kind, button)
    });
    let destination_width =
        kit::measure::width(window, Type::Small, ADD_TO) + S + DESTINATION_WIDTH;
    let buttons_width = buttons
        .iter()
        .fold(px(0.0), |sum, (_, button)| sum + button.width(window))
        + XS * (ADD_KINDS.len() - 1) as f32;
    let fits = destination_width + M + buttons_width <= page_width;
    let shown = |kind: &Kind| fits || matches!(kind, Kind::Encounter | Kind::LongRest);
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
            .map(|&kind| add_word(kind))
            .collect::<Vec<_>>()
            .join(", ");
        let mut more = kit::MenuButton::new(
            "timeline-add-more",
            kit::Button::quiet("timeline-add-more-button", "")
                .icon(icons::EXPAND)
                .name("More Add actions")
                .hint(hint)
                .density(Density::Read),
        );
        for kind in rest {
            more = more.item(
                kit::MenuItem::new(add_word(kind))
                    .icon(kind_icon(kind))
                    .blocked(blocked)
                    .on_click(kit::clicked(cx, move |root| {
                        add_kind(root, kind);
                    })),
            );
        }
        strip = strip.child(more);
    }
    kit::wrapping_row()
        .gap(M)
        .pb(S)
        .child(destination(root, cx))
        .child(strip)
}

/// Keep the two list filters together when they wrap below the kinds.
fn filters(
    root: &SplatRoot,
    page_width: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    const SESSION_WIDTH: Pixels = px(150.0);
    let search_width = px(160.0).min(page_width - S - SESSION_WIDTH);
    let page = &root.app.timeline_page;
    let chosen = FILTERS
        .iter()
        .position(|(filter, _)| *filter == page.filter)
        .unwrap_or(0);
    let tabs = kit::Segmented::new("timeline-filter", FILTERS.map(|(_, words)| words), chosen)
        .on_select(cx.listener(|root, index: &usize, _, cx| {
            if let Some((filter, _)) = FILTERS.get(*index) {
                root.app.timeline_page.filter = *filter;
                cx.notify();
            }
        }));
    let search = kit::TextField::new("timeline-search", page.search.clone())
        .search()
        .placeholder("Search")
        .name("Search the timeline")
        .width(search_width)
        .on_change(cx.listener(|root, words: &str, _, cx| {
            // A filter or a search changes the list, not the open event.
            root.app.timeline_page.search = words.to_owned();
            cx.notify();
        }));
    let mut session = kit::Picker::new(
        "timeline-session-filter",
        "Show one session",
        pickers::Sessions,
        cx,
    )
    .search_name("Find a session")
    .clear("All sessions")
    .width(SESSION_WIDTH);
    session = match page.session {
        None => session.chosen("All sessions", None),
        Some(id) => match pickers::session_words(root, id) {
            Some(words) => session.chosen(words, Some(id)),
            None => session.chosen("All sessions", None),
        },
    };
    let session = session.on_pick(|root, pick, _, cx| {
        root.app.timeline_page.session = match pick {
            kit::Pick::Row(id) => Some(id),
            kit::Pick::Clear | kit::Pick::Create(_) => None,
        };
        cx.notify();
        kit::Answer::Took
    });
    let controls = kit::h_flex().gap(S).child(search).child(session);
    if tabs.width(window) + L + search_width + S + SESSION_WIDTH <= page_width {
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
