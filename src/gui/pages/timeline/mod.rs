//! The Timeline page: the list of events, the open event, and the file's own messages.
pub(crate) mod checks;
pub(crate) mod detail;
pub(crate) mod list;
pub(crate) mod notes;
mod pickers;
#[cfg(test)]
pub(crate) mod tests;

use crate::design::{DraftChoice, memo::Revision, outcome::Messages};
use crate::gui::kit::WithTooltip as _;
use crate::gui::theme::{
    Density, HAIRLINE_WIDTH, L, LIST_MEASURE, M, PANEL_MAX_WIDTH, PANEL_MIN_WIDTH, S, XS, colors,
};
use crate::gui::{SplatRoot, icons, kit};
use crate::timeline::Kind;
use crate::timeline::page::{FILTERS, Session, short_session};
use crate::{Page, timeline};
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    ScrollHandle, Styled, Window, div, prelude::*, px,
};
use std::sync::Arc;

const TWO_COLUMNS_FROM: Pixels = px(640.0);

#[derive(Default)]
pub struct State {
    shown: bool,
    copied: Option<kit::Copied<String>>,
    pub(crate) list: kit::KeyList,
    pub(crate) index: kit::KeptIndex,
    notes: notes::State,
    pub(crate) form: ScrollHandle,
    focus_add: bool,
    menu_focus: Option<gpui::FocusHandle>,
    /// The filters that the list showed last, and the event at its top.
    last_list: Option<(timeline::page::Filters, usize)>,
    /// The draft and the file of a conflict, for this version of each.
    comparison: Option<((Revision, FileStamp), Texts)>,
}

type FileStamp = Option<(u64, std::time::SystemTime)>;
type Texts = Result<(Arc<str>, Arc<str>), String>;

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

fn focus_list(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let focus = root.pages.timeline.list.focus_handle(cx, true);
    window.focus(&focus, cx);
}

/// Escape in a field gives the keyboard to the open event's row, or to its menu.
fn leave_field(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let row = list::open_row(root).filter(|_| !root.app.timeline_page.narrow);
    if let Some(row) = row {
        list::keys(root).set_active(root, row);
        focus_list(root, window, cx);
    } else if let Some(focus) = &root.pages.timeline.menu_focus {
        window.focus(focus, cx);
    }
}

fn close_details(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    root.app.timeline_page.select(None);
    focus_list(root, window, cx);
    cx.notify();
}

/// Obsidian has no block for a day's heading, so its link works in Splat only.
pub(super) fn copy_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Day => "Copy link · Splat only",
        _ => "Copy link",
    }
}

pub(super) fn copy_done(kind: Kind) -> &'static str {
    match kind {
        Kind::Day => "Copied · Splat only",
        _ => "Copied",
    }
}

pub(super) fn event_reference(root: &SplatRoot, id: &str) -> Option<String> {
    let book = &root.app.timeline;
    let at = book.position(id)?;
    let day = book.shape().days()[at];
    Some(timeline::reference(&book.events()[at], day))
}

pub(super) fn copy_event(
    root: &mut SplatRoot,
    id: &str,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if let Some(link) = event_reference(root, id) {
        let copied = kit::Copied::write(id.to_owned(), link, window, cx);
        root.pages.timeline.copied = Some(copied);
        cx.notify();
    }
}

pub(super) fn copied(root: &SplatRoot, id: &str) -> bool {
    let copied = root.pages.timeline.copied.as_ref();
    copied
        .and_then(kit::Copied::owner)
        .is_some_and(|of| of == id)
}

pub(crate) fn save_key(root: &mut SplatRoot, _: &mut Context<SplatRoot>) {
    root.app.timeline.save();
}

/// Each frame, on any page.
pub(crate) fn poll(root: &mut SplatRoot, _: &mut Window, _: &mut Context<SplatRoot>) {
    let on_page = root.app.page == Page::Timeline;
    let state = &mut root.pages.timeline;
    if state.shown && !on_page {
        root.app.sessions.follow_play_for_events();
    }
    state.shown = on_page;
    if !on_page || !root.app.timeline.conflict() {
        state.comparison = None;
    }
    let Some(campaign) = root.app.campaigns.active_id() else {
        return;
    };
    let app = &mut root.app;
    if app.timeline_page.follow_campaign(campaign) {
        state.list.reset();
        state.last_list = None;
    }
    if !on_page {
        return;
    }
    let (page, encounters) = (&mut app.timeline_page, &app.encounters);
    if let Some(id) = app.timeline.undone.take()
        && let Some(at) = app.timeline.position(&id)
    {
        page.scroll_to = Some(at);
        if page.selected.is_none() {
            page.select(Some(id));
        }
    }
    let runs = Some(encounters.saved_runs_revision());
    if page.plan_names.saved_runs_revision != runs {
        page.plan_names.saved_runs = encounters.saved_runs();
        page.plan_names.saved_runs_revision = runs;
    }
    let revision = app.encounters.plan_revision();
    if page.plan_names.revision != revision {
        page.plan_names.revision = revision;
        page.plan_names.targets = app.encounters.plan_kept().names;
    }
    page.dated = app.sessions.current_dated();
    page.tables = app.lookup.index().map(|index| index.loot_sources());
}

fn detail_width(page: Pixels) -> Pixels {
    if page >= LIST_MEASURE + S + detail::SIDE_NOTES + L + HAIRLINE_WIDTH {
        (page - LIST_MEASURE - S).min(PANEL_MAX_WIDTH + LIST_MEASURE)
    } else {
        (page * 0.36).clamp(PANEL_MIN_WIDTH, PANEL_MAX_WIDTH)
    }
}

pub(crate) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    kit::layer::scroll_room(page(root, window, cx), px(0.)).into_any_element()
}

/// Drop what the page keeps of sessions and events that are gone.
fn follow(root: &mut SplatRoot) {
    let app = &mut root.app;
    let (page, sessions) = (&mut app.timeline_page, &mut app.sessions);
    let gone = page.filters().session.is_some_and(|session| match session {
        Session::Named(id) => sessions.gv_note_of(id).is_none(),
        Session::Unassigned => sessions.gv_notes().is_empty(),
    });
    if gone {
        page.edit_filters(|filters| filters.session = None);
    }
    let open = page.selected.as_deref();
    if (page.reveal_detail.as_ref()).is_some_and(|(id, _)| open != Some(id)) {
        page.reveal_detail = None;
    }
    let listing = sessions.notes_revision();
    page.follow_choices(listing, || sessions.note_choices(), &app.timeline);
}

fn page(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) -> AnyElement {
    if root.app.campaigns.active_campaign().is_none() {
        return div().into_any_element();
    }
    let width = root.page_width(window, cx);
    follow(root);
    let context = root.app.timeline_page.header_context(&root.app.timeline);
    let context = (!context.is_empty()).then(|| context.into());
    let mut page = kit::tabs::scope_with(div(), "Timeline", "timeline-filter")
        .flex()
        .flex_col()
        .size_full()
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
        .child(kit::page_header("Timeline", context, Vec::new()));
    let unreadable = root.app.timeline.unreadable().is_some();
    if unreadable {
        page = page.children(unread_message(root, cx));
    } else if root.app.timeline.conflict() {
        return page.child(conflict(root, cx)).into_any_element();
    }
    let empty = root.app.timeline.events().is_empty() && !unreadable;
    page = page.child(add_controls(root, empty, width, window, cx));
    if let Some(words) = root.app.timeline_page.dated.clone() {
        let play = kit::Button::secondary("timeline-play-dated", "Play this one")
            .density(Density::Read)
            .on_click(kit::clicked(cx, |root| {
                root.app.timeline_page.play_current = true;
            }));
        page = page.child(
            div()
                .pb(S)
                .child(kit::Message::new(kit::Tone::Warning, words).action(play)),
        );
    }
    page = page.child(kit::gap(XS));
    if empty {
        let footer = list_footer(root, None, cx);
        let pane = kit::Pane::form("timeline-empty", &list_scope()).fixed();
        return page.child(pane.messages(footer)).into_any_element();
    }
    let narrow = width < TWO_COLUMNS_FROM;
    let state = &mut root.app.timeline_page;
    if !std::mem::replace(&mut state.opened, true) && state.scroll_to.is_none() {
        state.scroll_to = root.app.timeline.events().len().checked_sub(1);
    }
    state.narrow = narrow;
    let open = state.selected.clone();
    let open = open.filter(|id| root.app.timeline.position(id).is_some());
    if narrow && let Some(id) = &open {
        let back = kit::Button::quiet("timeline-back", "Events")
            .name("All events")
            .icon(icons::HISTORY_BACK)
            .density(Density::Read)
            .on_click(cx.listener(|root, _, window, cx| close_details(root, window, cx)));
        let mut footer = detail_footer(root, id, window, cx);
        footer.extend(list_footer(root, Some(id), cx));
        let form = detail::render(root, id, width, window, cx);
        let pane = kit::Pane::form("timeline-detail-pane", &detail_scope()).fixed();
        return page
            .child(kit::button::inset_toolbar(back))
            .child(pane.child(form).messages(footer))
            .into_any_element();
    }
    page = page
        .child(filters(root, width, window, cx))
        .child(kit::gap(XS));
    let measure = (width - S - detail_width(width)).clamp(LIST_MEASURE, LIST_MEASURE * 2.);
    let content = width.min(measure + S + detail_width(width));
    let column = kit::EdgeColumn::new(
        kit::edge::TIMELINE,
        kit::edge::Side::Right,
        detail_width(width),
        PANEL_MIN_WIDTH..=crate::gui::theme::PANEL_DRAG_MAX_WIDTH,
    );
    let side = column.width(content, cx);
    let list_width = match open {
        Some(_) => content - side - S,
        None => width.min(measure),
    };
    let rows = list::render(root, list_width, cx);
    let footer = list_footer(root, open.as_deref(), cx);
    let list = kit::Pane::form("timeline-list-pane", &list_scope()).fixed();
    let list = list.child(rows).messages(footer);
    let Some(id) = open else {
        let list = div().flex_1().min_h_0().max_w(measure).child(list);
        return page.child(list).into_any_element();
    };
    let footer = detail_footer(root, &id, window, cx);
    let form = detail::render(root, &id, side - L - HAIRLINE_WIDTH, window, cx);
    let pane = kit::Pane::form("timeline-detail-pane", &detail_scope()).fixed();
    let detail = kit::v_flex()
        .size_full()
        .pl(L)
        .border_l(HAIRLINE_WIDTH)
        .border_color(colors().hairline)
        .child(pane.child(form).messages(footer));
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

fn list_scope() -> kit::UndoScope {
    kit::UndoScope::new("timeline-list")
}

fn detail_scope() -> kit::UndoScope {
    kit::UndoScope::new("timeline-detail")
}

fn file_link(id: String, file: kit::OpenFile) -> kit::Link {
    let name = file.path().file_name().unwrap_or_default();
    let name = name.to_string_lossy().into_owned();
    file.footer_link(ElementId::Name(id.into()), &name)
}

/// What the Timeline's file needs from the DM, for each page that shows its events.
pub(super) fn file_messages(root: &SplatRoot, cx: &Context<SplatRoot>) -> Vec<AnyElement> {
    use kit::{OpenFile, Tone};
    let book = &root.app.timeline;
    let mut messages = Vec::new();
    let error = book.error.as_ref();
    if let Some(error) = error.filter(|_| !book.conflict() && book.unreadable().is_none()) {
        let again = kit::Button::secondary("timeline-save-again", "Try to save again")
            .density(Density::Read)
            .on_click(kit::clicked(cx, |root| root.app.timeline.retry_save()));
        messages.push(kit::Message::new(Tone::Error, error.clone()).action(again));
    }
    for (at, flag) in book.flags.iter().enumerate() {
        let mut message = kit::Message::new(Tone::Warning, flag.message.clone());
        if let Some(path) = book.path().filter(|_| at + 1 == book.flags.len()) {
            message = message
                .action(file_link(
                    "timeline-flag-edit".into(),
                    OpenFile::Edit(path.into()),
                ))
                .action(file_link(
                    "timeline-flag-show".into(),
                    OpenFile::Show(path.into()),
                ));
        }
        messages.push(message);
    }
    if let Some(copy) = &book.duplicate {
        let words = "Another timeline file exists. Compare its events with Timeline.md before removing either file.";
        messages.push(
            kit::Message::new(Tone::Warning, words)
                .action(file_link(
                    "timeline-copy-edit".into(),
                    OpenFile::Edit(copy.clone()),
                ))
                .action(file_link(
                    "timeline-copy-show".into(),
                    OpenFile::Show(copy.clone()),
                )),
        );
    }
    messages
        .into_iter()
        .map(IntoElement::into_any_element)
        .collect()
}

/// The results of the acts on the events that `shown` picks.
pub(super) fn acts(
    root: &SplatRoot,
    id: &'static str,
    scope: &kit::UndoScope,
    shown: impl Fn(&crate::design::acts::Act<timeline::Book>) -> bool,
    cx: &Context<SplatRoot>,
) -> Vec<AnyElement> {
    let acts = root.app.timeline.acts.newest_first();
    let acts = acts.filter(|act| shown(act));
    kit::acts(
        id,
        scope,
        acts,
        cx,
        |root| &mut root.app.timeline,
        |book| &mut book.acts,
    )
}

fn list_footer(
    root: &mut SplatRoot,
    open: Option<&str>,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let scope = match root.app.timeline_page.narrow && open.is_some() {
        true => detail_scope(),
        false => list_scope(),
    };
    let mut messages = file_messages(root, cx);
    let others = |act: &crate::design::acts::Act<_>| open != Some(act.object.as_str());
    messages.extend(acts(root, "timeline-acts", &scope, others, cx));
    messages
}

/// An act on the session notes that link to the open event.
#[derive(Clone)]
enum NoteAct {
    UndoLinks,
    UpdateLinks,
    UndoPlanLine,
}

fn detail_footer(
    root: &mut SplatRoot,
    id: &str,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let scope = detail_scope();
    let of_event = |act: &crate::design::acts::Act<_>| act.object == id;
    let mut footer = acts(root, "timeline-event-acts", &scope, of_event, cx);
    let app = &mut root.app;
    let history = kit::messages::Footer::new("timeline-event-footer", window, cx);
    let frame = &history.frame;
    let mut messages = Messages::new();
    for line in app
        .sessions
        .plan_line_lines(frame, frame, NoteAct::UndoPlanLine)
    {
        messages.kept(line);
    }
    if let Some(offer) = app.sessions.shown_link_offer(&app.timeline, id) {
        messages.outcome(offer.notice(NoteAct::UpdateLinks));
    }
    if let Some(line) = app.sessions.event_link_line(id, frame, NoteAct::UndoLinks) {
        messages.kept(line);
    }
    if let Some(problem) = app.sessions.event_link_problem(id) {
        let words = timeline::page::as_sentence(problem);
        messages.outcome(crate::design::outcome::Outcome::Refused(words));
    }
    let lines = messages.into_plain();
    let owner = id.to_owned();
    let press = kit::messages::handler(cx, move |root, press, _, cx| {
        let (sessions, book) = (&mut root.app.sessions, &root.app.timeline);
        match (press.id, press.ticket) {
            (NoteAct::UndoLinks, Some(ticket)) => sessions.undo_event_link_update(ticket),
            (NoteAct::UndoPlanLine, Some(ticket)) => sessions.undo_plan_line(ticket),
            (NoteAct::UpdateLinks, _) => {
                if let Some(offer) = sessions.event_link_offer(book, &owner) {
                    sessions.accept_event_link_offer(offer);
                }
            }
            _ => {}
        }
        cx.notify();
    });
    footer.extend(kit::messages::lines(history, &scope, lines, press));
    footer.extend(notes::footer(root, id, window, cx));
    footer
}

fn unread_message(root: &SplatRoot, cx: &Context<SplatRoot>) -> Option<AnyElement> {
    let book = &root.app.timeline;
    let again = kit::Button::secondary("timeline-read-again", "Try again")
        .density(Density::Read)
        .on_click(kit::clicked(cx, |root| root.app.timeline.retry_read()));
    let mut message =
        kit::Message::new(kit::Tone::Error, book.unreadable()?.to_owned()).action(again);
    if book.gone() {
        let words = "Save this timeline there again";
        message = message.action(
            kit::Button::secondary("timeline-write-again", words)
                .density(Density::Read)
                .on_click(kit::clicked(cx, |root| root.app.timeline.save_again())),
        );
    }
    Some(div().pb(L).child(message).into_any_element())
}

/// The file changed under unsaved events: both versions, and the choice.
fn conflict(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let book = &root.app.timeline;
    let path = book.path().unwrap_or(std::path::Path::new(""));
    let stamp = std::fs::metadata(path).ok();
    let stamp = stamp.and_then(|meta| Some((meta.len(), meta.modified().ok()?)));
    let key = (book.revision(), stamp);
    let kept = &mut root.pages.timeline.comparison;
    if kept.as_ref().is_none_or(|(of, _)| *of != key) {
        *kept = Some((key, book.compared()));
    }
    let Some((_, Ok((draft, disk)))) = kept else {
        let error = kept.as_ref().and_then(|(_, texts)| texts.as_ref().err());
        let words = error.cloned().unwrap_or_default();
        let reload = kit::Button::secondary("timeline-reload", crate::design::RELOAD_DRAFT)
            .density(Density::Read)
            .on_click(kit::clicked(cx, |root| root.app.timeline.use_disk()));
        let message = kit::Message::new(kit::Tone::Error, words).action(reload);
        return message.into_any_element();
    };
    let id = ElementId::Name(format!("timeline-conflict-{}", path.display()).into());
    let texts = kit::DraftComparison::new(id, draft.clone(), disk.clone()).source();
    let (draft, disk) = (draft.clone(), disk.clone());
    let message = kit::Message::new(
        kit::Tone::Warning,
        "Timeline.md changed on disk. Choose the version to keep. You can undo your choice.",
    )
    .copy_draft("timeline-copy-draft", draft.clone())
    .draft_choices(
        ("timeline-overwrite", "Overwrite with my draft"),
        ("timeline-reload", crate::design::RELOAD_DRAFT),
        kit::outcome::DraftRisk::ConfirmNext,
        kit::on_edit(cx, move |root, choice| match choice {
            DraftChoice::Keep => root.app.timeline.overwrite(&draft, disk.clone()),
            DraftChoice::Discard => root.app.timeline.use_disk(),
        }),
    );
    kit::v_flex()
        .flex_1()
        .min_h_0()
        .child(div().pb(L).child(message))
        .child(div().flex_1().min_h_0().child(texts))
        .into_any_element()
}

pub(super) fn new_item(root: &mut SplatRoot) {
    let book = &root.app.timeline;
    root.pages.timeline.focus_add = !book.conflict() && book.unreadable().is_none();
}

/// Show an event that the DM just added, with its result.
fn added(root: &mut SplatRoot, id: Option<String>) {
    let Some(id) = id else {
        return;
    };
    let app = &mut root.app;
    app.timeline_page.reveal_new(&id, &app.timeline);
    let at = app.timeline.position(&id);
    let to = at.and_then(|at| app.timeline.events()[at].own_session());
    let to = to.and_then(|id| pickers::session_words(root, id));
    let app = &mut root.app;
    let runs = &app.timeline_page.plan_names.saved_runs;
    let to = to.as_deref().map(short_session);
    app.timeline.record_added(&id, to, runs);
}

fn add_kind(root: &mut SplatRoot, kind: Kind) {
    let session = root.app.sessions.timeline_destination();
    let id = root.app.timeline.add(kind, session);
    added(root, Some(id));
}

/// The session of new events, with the way back to the one that plays.
fn destination(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    if root.app.timeline_page.session_choices.is_empty() {
        let new = kit::Link::new("timeline-create-session", "New session…")
            .name("New session")
            .on_click(kit::clicked(cx, |root| {
                root.app.sessions.gv_start_new_session()
            }));
        let none = kit::secondary_text("No sessions yet");
        return kit::h_flex()
            .gap(S)
            .child(none)
            .child(new)
            .into_any_element();
    }
    let sessions = &mut root.app.sessions;
    let (current, playing) = (sessions.timeline_destination(), sessions.gv_list_playing());
    let name = |id: Option<uuid::Uuid>| {
        let words = id.and_then(|id| pickers::session_words(root, id));
        words.map_or("No session".to_owned(), |words| {
            short_session(&words).to_owned()
        })
    };
    let picker = pickers::one_session(
        "timeline-new-events-session",
        "Session for new events",
        |root, chosen| root.app.sessions.send_next_event_to(chosen),
        cx,
    )
    .clear("No session")
    .width(px(crate::design::tokens::READER_MEASURE / 4.0))
    .chosen(name(current), current.map(Session::Named));
    let back = (current != playing).then(|| {
        kit::link("timeline-return-to-play", format!("Use {}", name(playing))).on_click(
            kit::clicked(cx, |root| root.app.sessions.follow_play_for_events()),
        )
    });
    kit::h_flex()
        .id("timeline-destination")
        .flex_none()
        .with_tooltip(
            "New events go here until you leave Timeline. Play stays in the same session.",
        )
        .gap(S)
        .child(kit::secondary_text("Add to"))
        .child(picker)
        .children(back)
        .into_any_element()
}

fn add_controls(
    root: &mut SplatRoot,
    empty: bool,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    const FIGHT_HELP: &str = "Saves an event. Plan fights in Session.";
    let id = |kind: Kind| ElementId::Name(format!("timeline-add-{}", kind.word()).into());
    let day = kit::focus::own_handle(&id(Kind::Day), window, cx);
    if std::mem::take(&mut root.pages.timeline.focus_add) {
        window.focus(&day, cx);
    }
    let unread = root.app.timeline.unreadable().is_some();
    let blocked = unread.then_some("The timeline file must be repaired first.");
    let button = |kind: Kind| {
        let (label, name) = match crate::rests::Rest::of_kind(kind) {
            _ if kind == Kind::Encounter => ("Record fight", "Record fight".to_owned()),
            Some(rest) => (kind.word(), rest.record_label().to_owned()),
            None => (kind.word(), format!("Add {}", kind.word())),
        };
        let (label, name) = match kind {
            Kind::Day if empty => ("Day 1", "Start with day 1".to_owned()),
            _ => (label, name),
        };
        kit::Button::primary_when(empty && kind == Kind::Day, id(kind), label)
            .icon(icons::ADD)
            .name(name)
            .when(kind == Kind::Day, |button| button.track(&day))
            .when(kind == Kind::Encounter, |button| button.hint(FIGHT_HELP))
            .density(Density::Read)
            .blocked(blocked)
            .on_click(kit::clicked(cx, move |root| add_kind(root, kind)))
    };
    let buttons = Kind::ALL.map(button);
    let buttons = div().flex().flex_wrap().gap(XS).children(buttons);
    let destination = destination(root, cx);
    if empty {
        return super::page_empty(
            Page::Timeline,
            icons::TIMELINE,
            "Nothing on the timeline yet",
            Some("The first day starts the clock. Fights you run appear here automatically."),
            kit::v_flex()
                .items_start()
                .gap(S)
                .child(buttons)
                .child(destination),
        );
    }
    let row = kit::wrapping_row().w(width).gap(M).pb(S);
    row.child(destination).child(buttons)
}

fn filters(
    root: &mut SplatRoot,
    width: Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    const SESSION_WIDTH: Pixels = px(150.0);
    let keys = list::keys(root);
    let page = &root.app.timeline_page;
    let filters = page.filters();
    let labels = FILTERS.map(|(label, _)| label);
    let tabs = kit::Segmented::new("timeline-filter", labels, filters.kind).on_select(
        kit::on_edit(cx, |root, index: &usize| {
            let page = &mut root.app.timeline_page;
            page.edit_filters(|filters| filters.kind = *index);
        }),
    );
    let search_width = px(160.0).min(width - S - SESSION_WIDTH);
    let search = kit::TextField::new("timeline-search", filters.search.clone())
        .search()
        .clearable("timeline-clear", "Clear timeline search")
        .placeholder("Find an event…")
        .name("Search the timeline")
        .width(search_width)
        .on_change(kit::on_edit(cx, |root, words: &str| {
            let page = &mut root.app.timeline_page;
            page.edit_filters(|filters| filters.search = words.to_owned());
        }));
    let listed = filters.session;
    let listed = listed.and_then(|key| Some((page.session_choices.get(&key)?.words, key)));
    let (words, key) = listed.map_or(("All sessions".to_owned(), None), |(words, key)| {
        (words, Some(key))
    });
    let session = (!page.session_choices.is_empty()).then(|| {
        let sessions = pickers::sessions();
        kit::Picker::new("timeline-session-filter", "Show one session", sessions, cx)
            .search_name("Find a session")
            .clear("All sessions")
            .width(SESSION_WIDTH)
            .chosen(words, key)
            .on_pick(|root, pick, _, cx| {
                let session = match pick {
                    kit::Pick::Row(id) => Some(id),
                    kit::Pick::Clear | kit::Pick::Create(_) => None,
                };
                let page = &mut root.app.timeline_page;
                page.edit_filters(|filters| filters.session = session);
                cx.notify();
                kit::Answer::Took
            })
    });
    let controls = kit::h_flex()
        .gap(S)
        .child(keys.field(search, cx))
        .children(session);
    let line = match tabs.width(window) + L + search_width + S + SESSION_WIDTH <= width {
        true => kit::h_flex().gap(L),
        false => kit::v_flex().gap(S),
    };
    line.child(tabs).child(controls)
}
