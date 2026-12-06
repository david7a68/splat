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
mod pickers;
#[cfg(test)]
pub(crate) mod tests;

use crate::design::outcome::{Choice, FaultMessage, MessageChoice, Notice, PaneFrame};
use crate::gui::theme::{
    Density, HAIRLINE_WIDTH, L, LIST_MEASURE, M, PANEL_MAX_WIDTH, PANEL_MIN_WIDTH, READER_MEASURE,
    S, Type, TypeExt, XS, colors,
};
use crate::gui::{SplatRoot, icons, kit};
use crate::timeline::page::{ADD_KINDS, FILTERS, ListAct};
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
    /// The open event's form's scroll.
    pub(crate) form: ScrollHandle,
    /// The open event's form opens at its top in the next draw.
    pub(crate) form_top: bool,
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
    texts: Result<(String, String), String>,
}

/// Once, when the root is built.
pub(crate) fn init(_root: &mut SplatRoot, _window: &mut Window, _cx: &mut Context<SplatRoot>) {}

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
        let (fights, groups) = app.encounters.plan_names();
        app.timeline_page.plan_names = timeline::page::PlanNames::new(revision, fights, groups);
    }
    app.timeline_page.places = app
        .lookup
        .index()
        .map(|index| index.places())
        .unwrap_or_default();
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
        "timeline_detail_panel",
        kit::edge::Side::Right,
        detail_width(page),
        PANEL_MIN_WIDTH..=crate::gui::theme::PANEL_DRAG_MAX_WIDTH,
    )
    .name(kit::edge::column_words("timeline_detail_panel"))
}

/// The page.
pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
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
                saved_runs: std::mem::take(&mut page.saved_runs),
                saved_runs_revision: page.saved_runs_revision,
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
    if let Some(problem) = problems(root, cx) {
        page = page.child(problem);
        if root.app.timeline.conflict() && root.app.timeline.unreadable().is_none() {
            return page
                .child(div().flex_1().min_h_0().child(comparison(root)))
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
            cx.listener(|root, pressed: &kit::messages::Pressed<()>, _, cx| {
                if pressed.take().is_some() {
                    root.app.timeline_page.play_current = true;
                    cx.notify();
                }
            }),
        )));
    }
    page = page.child(kit::gap(XS));
    let book = &root.app.timeline;
    if book.events().is_empty() && book.unreadable().is_none() {
        let open_run = root.app.timeline_page.open_run.is_some();
        let label = "Start with day 1";
        let start = if open_run {
            kit::Button::secondary("timeline-start", label)
        } else {
            kit::Button::primary("timeline-start", label)
        }
        .on_click(cx.listener(|root, _, _, cx| {
            let current = root.app.sessions.current();
            let id = root.app.timeline.add(Kind::Day, current);
            let app = &mut root.app;
            app.timeline_page.record_added(id, &mut app.timeline);
            cx.notify();
        }));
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
    let selected = root.app.timeline_page.selected.clone();
    let open = selected.clone().filter(|id| {
        root.app
            .timeline
            .events()
            .iter()
            .any(|event| event.id == *id)
    });
    if !(narrow && open.is_some()) {
        page = page.child(filters(root, page_width, cx));
    }
    page = page.child(kit::gap(XS));
    root.app
        .sessions
        .expire_event_link_undo(true, &root.app.timeline);
    if narrow {
        if let Some(id) = open {
            let back = kit::Button::quiet("timeline-back", "All events")
                .icon(icons::HISTORY_BACK)
                .line_start()
                .density(Density::Read)
                .on_click(cx.listener(|root, _, _, cx| {
                    root.app.timeline_page.select(None);
                    cx.notify();
                }));
            let form = detail::render(root, &id, page_width, window, cx);
            // Narrow, the open event's pane holds the list's footer: one scope.
            let scope = detail_scope();
            let footer = list_footer(root, Some(&id), &scope, cx);
            return page
                .child(back)
                .child(pane("timeline-detail-pane", &scope, form, footer))
                .into_any_element();
        }
        let list = list::render(root, window, cx);
        let scope = list_scope();
        let footer = list_footer(root, None, &scope, cx);
        return page
            .child(pane("timeline-list-pane", &scope, list, footer))
            .into_any_element();
    }
    let Some(id) = open else {
        let list = list::render(root, window, cx);
        let scope = list_scope();
        let footer = list_footer(root, None, &scope, cx);
        return page
            .child(div().flex_1().min_h_0().max_w(LIST_MEASURE).child(pane(
                "timeline-list-pane",
                &scope,
                list,
                footer,
            )))
            .into_any_element();
    };
    // The room the two columns share is the list's measure and the column's natural width; a
    // drag wider takes it from the list.
    let column = detail_column(page_width);
    let content = page_width.min(LIST_MEASURE + detail_width(page_width));
    let width = column.width(content, cx);
    let list = list::render(root, window, cx);
    let scope = list_scope();
    let footer = list_footer(root, Some(&id), &scope, cx);
    let form = detail::render(root, &id, width - S, window, cx);
    // The open event is a scope of its own: Ctrl+Z there never presses the list's Undo.
    let detail = detail_scope()
        .surface(div())
        .size_full()
        .pl(S)
        .border_l(HAIRLINE_WIDTH)
        .border_color(colors().hairline)
        .child(form);
    page.child(
        div()
            .flex()
            .flex_row()
            .flex_1()
            .min_h_0()
            .w(content)
            .child(div().flex_1().min_w_0().h_full().pr(S).child(pane(
                "timeline-list-pane",
                &scope,
                list,
                footer,
            )))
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
                div()
                    .flex()
                    .flex_col()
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
    let offer = open.and_then(|id| app.sessions.event_link_offer(&app.timeline, id));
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
        cx.listener(
            move |root, pressed: &kit::messages::Pressed<ListAct>, _, cx| {
                let Some(press) = pressed.take() else {
                    return;
                };
                let app = &mut root.app;
                let offer = open
                    .as_deref()
                    .and_then(|id| app.sessions.event_link_offer(&app.timeline, id));
                app.timeline_page
                    .footer_act(press, &mut app.timeline, &mut app.sessions, offer);
                cx.notify();
            },
        ),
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
        FaultMessage::new(&Changed)
            .choice(Choice::new(
                MessageChoice::Choice("Overwrite with my timeline"),
                Repair::Overwrite,
            ))
            .choice(Choice::new(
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
                "timeline-problem",
                &notices_scope(),
                vec![message.into_plain()],
                cx.listener(|root, pressed: &kit::messages::Pressed<Repair>, _, cx| {
                    let Some(press) = pressed.take() else {
                        return;
                    };
                    let book = &mut root.app.timeline;
                    match press.id {
                        Repair::ReadAgain => book.reload(),
                        Repair::SaveAgain => book.save_again(),
                        Repair::Overwrite => book.overwrite(),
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
            texts: book.conflict_comparison(),
        });
    }
    match kept.as_ref().map(|kept| &kept.texts) {
        Some(Ok((draft, disk))) => {
            let id = ElementId::Name(SharedString::from(format!(
                "timeline-conflict-{}",
                book.path()
                    .map(|path| path.display().to_string())
                    .unwrap_or_default()
            )));
            kit::DraftComparison::new(id, draft.clone(), disk.clone())
                .source()
                .into_any_element()
        }
        Some(Err(error)) => kit::Message::new(kit::Tone::Error, error.clone()).into_any_element(),
        None => div().into_any_element(),
    }
}

/// Add an event of `kind` to the session new events go to, and open it.
fn add_kind(root: &mut SplatRoot, kind: Kind) {
    let current = root.app.sessions.current();
    let book = &mut root.app.timeline;
    let id = if kind == Kind::LongRest {
        book.add_long_rest(current)
    } else {
        book.add(kind, current)
    };
    let app = &mut root.app;
    app.timeline_page.record_added(id, &mut app.timeline);
}

/// A kind's word on the Add strip. A fight here is a Timeline event with no encounter, so its
/// button says so; the plan's `Fight` picks an encounter.
fn add_word(kind: Kind) -> &'static str {
    match kind {
        Kind::Encounter => "Fight event",
        kind => kind.word(),
    }
}

/// Whether every kind of the Add strip fits on its line in `room` (`hanging_add_strip`'s fit):
/// the buttons' natural widths and the gaps between them.
fn strip_fits(window: &Window, room: Pixels) -> bool {
    use crate::gui::pages::trackers::measure;
    let buttons: Pixels = ADD_KINDS
        .iter()
        .map(|&kind| measure::button_width(window, add_word(kind), true))
        .fold(px(0.0), |a, b| a + b);
    buttons + XS * (ADD_KINDS.len() - 1) as f32 <= room
}

/// `Add` and one quiet button for each kind; blocked while the file must be repaired. Fight and
/// Long rest stay on the line; when the line has no room for every kind, the rarer kinds share
/// `More Add actions`.
fn add_strip(
    root: &SplatRoot,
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
    let label = div().ty(Type::Label).text_color(colors().text).child("Add");
    let room =
        page_width - crate::gui::pages::trackers::measure::width(window, Type::Label, "ADD") - XS;
    let fits = strip_fits(window, room);
    let shown = |kind: &Kind| fits || matches!(kind, Kind::Encounter | Kind::LongRest);
    let mut strip = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(XS)
        .pb(S)
        .child(label)
        .children(ADD_KINDS.iter().filter(|kind| shown(kind)).map(|&kind| {
            kit::Button::quiet(
                SharedString::from(format!("timeline-add-{}", kind.word())),
                add_word(kind),
            )
            .icon(kind_icon(kind))
            .name(format!("Add {}", add_word(kind)))
            .when(kind == Kind::Encounter, |button| {
                button.hint(
                    "Adds a fight to the timeline. To plan an encounter, use a session’s plan.",
                )
            })
            .density(Density::Read)
            .blocked(blocked)
            .on_click(cx.listener(move |root, _, _, cx| {
                add_kind(root, kind);
                cx.notify();
            }))
        }));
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
                    .on_click(cx.listener(move |root, _, _, cx| {
                        add_kind(root, kind);
                        cx.notify();
                    })),
            );
        }
        strip = strip.child(more);
    }
    strip
}

/// The filters: the kinds, the search, the session shown, and where new events go. At a width
/// under `LIST_MEASURE` the kinds take a row of their own.
fn filters(root: &SplatRoot, page_width: Pixels, cx: &mut Context<SplatRoot>) -> AnyElement {
    let c = colors();
    let page = &root.app.timeline_page;
    let current = root.app.sessions.current();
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
        .width(px(160.0))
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
    .width(px(150.0));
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
    let mut new_events = kit::Picker::new(
        "timeline-new-events-session",
        "Session for new events",
        pickers::Sessions,
        cx,
    )
    .search_name("Find a session")
    .clear("No session")
    .width(READER_MEASURE / 4.0);
    new_events = match current.and_then(|id| Some((id, pickers::session_words(root, id)?))) {
        Some((id, words)) => {
            new_events.chosen(timeline::page::short_session(&words).to_owned(), Some(id))
        }
        None => new_events.chosen("No session", None),
    };
    let adds_to = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(S)
        .child(kit::text(Type::Small, c.muted, "Adds to"))
        .child(new_events.on_pick(|root, pick, _, cx| {
            let chosen = match pick {
                kit::Pick::Row(id) => Some(id),
                kit::Pick::Clear | kit::Pick::Create(_) => None,
            };
            if chosen != root.app.sessions.current() {
                root.app.timeline_page.new_events_to = Some(chosen);
            }
            cx.notify();
            kit::Answer::Took
        }));
    let wide = page_width >= LIST_MEASURE;
    let row = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(S)
        .when(wide, |row| row.child(tabs_box(tabs.into_any_element())))
        .child(search)
        .child(session)
        .child(adds_to);
    if wide {
        row.into_any_element()
    } else {
        let tabs = kit::Segmented::new("timeline-filter", FILTERS.map(|(_, words)| words), chosen)
            .on_select(cx.listener(|root, index: &usize, _, cx| {
                if let Some((filter, _)) = FILTERS.get(*index) {
                    root.app.timeline_page.filter = *filter;
                    cx.notify();
                }
            }));
        div()
            .flex()
            .flex_col()
            .gap(S)
            .child(tabs)
            .child(row)
            .into_any_element()
    }
}

fn tabs_box(tabs: AnyElement) -> impl IntoElement {
    div().flex_none().mr(M).child(tabs)
}
