//! The Timeline page: the list of events, the open event, and the file's own messages.
pub(crate) mod checks;
pub(crate) mod detail;
pub(crate) mod list;
pub(crate) mod notes;
mod pickers;
#[cfg(test)]
pub(crate) mod tests;

use crate::design::{
    DraftChoice,
    memo::{Memo, Revision},
};
use crate::gui::kit::WithTooltip as _;
use crate::gui::theme::{
    Density, HAIRLINE_WIDTH, L, LIST_MEASURE, M, PANEL_MAX_WIDTH, PANEL_MIN_WIDTH, S, XS, colors,
};
use crate::gui::{SplatRoot, icons, kit};
use crate::timeline::page::{FILTERS, Session};
use crate::timeline::{Insertion, Kind, Shape};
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
    column: Option<(Arc<Vec<usize>>, gpui::ListState)>,
    marks: list::KeptMarks,
    pub(crate) index: kit::KeptIndex,
    notes: notes::State,
    pub(crate) form: ScrollHandle,
    focus_add: bool,
    /// One directory check per draw, shared by the header, form and journey checks.
    missing_folder: Option<&'static str>,
    held: Option<Held>,
    gaps: list::Gaps,
    /// The open event, with its place if the row has a time warning. Keep the line steady
    /// while the DM types the length and from a press to its release.
    warned: Option<(String, Option<String>)>,
    menu_focus: Option<gpui::FocusHandle>,
    /// The filters that the list showed last, and the event at its top.
    last_list: Option<(timeline::page::Filters, usize)>,
    /// The draft and the file of a conflict, for this version of each.
    comparison: Option<((Revision, FileStamp), Texts)>,
    unread_draft: Memo<Revision, Arc<str>>,
    copied_draft: Option<kit::Copied<Revision>>,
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

const SEARCH: &str = "timeline-search";

fn focus_list(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let focus = root.pages.timeline.list.focus_handle(cx);
    window.focus(&focus, cx);
}

/// Leaving a field gives the keyboard to the open event's row, or to its menu.
fn leave_field(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let row = list::open_row(root).filter(|_| !root.app.timeline_page.narrow);
    if let Some(row) = row {
        list::keys(root).set_active(root, row);
        focus_list(root, window, cx);
    } else if let Some(focus) = &root.pages.timeline.menu_focus {
        window.focus(focus, cx);
    }
}

fn escape_details(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    if kit::field::typing(window) {
        leave_field(root, window, cx);
    } else {
        close_details(root, window, cx);
    }
}

fn close_details(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    root.app.timeline_page.selected = None;
    focus_list(root, window, cx);
    cx.notify();
}

/// Obsidian has no block for a day's heading, so its link works in Splat only.
pub(super) fn copy_words(done: bool, kind: Kind) -> &'static str {
    match (done, kind == Kind::Day) {
        (false, false) => "Copy link",
        (false, true) => "Copy day link for Splat",
        (true, false) => "Copied",
        (true, true) => "Copied for Splat",
    }
}

pub(super) fn event_reference(root: &SplatRoot, id: &str) -> Option<String> {
    let book = &root.app.timeline;
    let at = book.position(id)?;
    let day = book.shape().days[at];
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

pub(crate) fn poll(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    let on_page = root.app.page == Page::Timeline;
    let state = &mut root.pages.timeline;
    if state.shown && !on_page {
        root.app.sessions.follow_play_for_events();
    }
    state.shown = on_page;
    list::follow_drag(root, window, cx);
    let state = &mut root.pages.timeline;
    let Some(campaign) = root.app.campaigns.active_id() else {
        return;
    };
    let app = &mut root.app;
    if app.timeline_page.follow_campaign(campaign) {
        state.list.reset();
        state.last_list = None;
    }
    if !kit::menu::any_open(window, cx) {
        state.held = None;
    } else if !kit::menu::is_open(&KINDS.into(), window, cx)
        && !kit::menu::is_open(&FIRST_DAY.into(), window, cx)
    {
        let picker = app.timeline_page.selected.as_ref().filter(|id| {
            on_page && kit::menu::is_open(&detail::part(id, "place-after"), window, cx)
        });
        if let Some(id) = picker {
            state.held.get_or_insert_with(|| Held {
                order: app.timeline.shape(),
                source: Source::Picker(id.clone()),
            });
        } else {
            state.held = None;
        }
    }
    if !on_page {
        return;
    }
    refresh_plan_names(app);
    app.timeline_page.tables = app.lookup.index().map(|index| index.loot_sources());
}

fn refresh_plan_names(app: &mut crate::Splat) {
    let encounters = &mut app.encounters;
    app.timeline_page.plan_names = timeline::page::PlanNames {
        revision: encounters.plan_revision(),
        targets: encounters.plan_kept().names,
        saved_runs: encounters.saved_runs(),
        saved_runs_revision: Some(encounters.saved_runs_revision()),
    };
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
    kit::pane_step::list_home(root.pages.timeline.list.focus_handle(cx), window, cx);
    kit::layer::scroll_room(page(root, window, cx), px(0.)).into_any_element()
}

/// Drop what the page keeps of sessions and events that are gone.
fn follow(root: &mut SplatRoot) {
    let app = &mut root.app;
    let (page, sessions) = (&mut app.timeline_page, &mut app.sessions);
    let gone = page.filters.session.is_some_and(|session| match session {
        Session::Named(id) => sessions.gv_note_of(id).is_none(),
        Session::Unassigned => sessions.gv_notes().is_empty(),
    });
    if gone || app.timeline.events().is_empty() {
        page.filters.session = None;
    }
    let open = page.selected.as_deref();
    if (page.reveal_detail.as_ref()).is_some_and(|(id, _)| open != Some(id)) {
        page.reveal_detail = None;
    }
    let listing = sessions.notes_revision();
    page.follow_choices(
        listing,
        || sessions.note_choices(),
        &app.timeline,
        &root.ctx,
    );
    root.pages.timeline.missing_folder = if page.session_choices.is_empty() {
        sessions.absent_folder_warning()
    } else {
        None
    };
}

fn open_event(root: &SplatRoot) -> Option<String> {
    let id = root.app.timeline_page.selected.as_ref()?;
    root.app.timeline.position(id).map(|_| id.clone())
}

fn page(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) -> AnyElement {
    if root.app.campaigns.active_campaign().is_none() {
        return div().into_any_element();
    }
    let width = root.page_width(window, cx);
    follow(root);
    let target = list::take_target(root);
    let open = root.app.timeline_page.selected.as_deref();
    root.app.timeline.acts.open(open.unwrap_or_default());
    let context = root.app.timeline_page.header_context(&root.app.timeline);
    let header = kit::Header::new("Timeline")
        .count((!context.is_empty()).then_some(context))
        .draw(width, window, cx);
    let mut page = kit::tabs::scope_with(div(), "Timeline", "timeline-filter")
        .flex()
        .flex_col()
        .size_full()
        .on_key_down(cx.listener(|root, event: &gpui::KeyDownEvent, window, cx| {
            let key = &event.keystroke;
            if key.key == "escape" && cx.stop_active_drag(window) {
                cx.stop_propagation();
                cx.notify();
                return;
            }
            let ctrl = key.modifiers.secondary(cx);
            if kit::key_table::find(DETAIL_KEYS, &key.key, key.modifiers, ctrl).is_some()
                && root.app.timeline_page.selected.is_some()
                && !root.modal_open(window, cx)
            {
                escape_details(root, window, cx);
                cx.stop_propagation();
            }
        }))
        .child(header);
    let book = &root.app.timeline;
    if let Some(why) = book.unreadable() {
        let message = unread_message(root, why, cx);
        page = page.child(div().pb(L).child(message));
        if let Some(words) = book.waiting_draft() {
            let kept = &mut root.pages.timeline.unread_draft;
            let draft = kept.get_or(book.revision(), || words.into());
            let review = kit::TextEditor::new("timeline-waiting-draft", draft.clone())
                .name("Your timeline draft")
                .read_only(true)
                .mono()
                .fill();
            return page
                .child(kit::group_heading("Your draft", 0, true))
                .child(div().flex_1().min_h_0().child(review))
                .into_any_element();
        }
    } else if book.conflict() {
        let refusal = root
            .app
            .timeline
            .acts
            .refusal()
            .map(|why| kit::Message::new(kit::Tone::Error, why.to_owned()));
        return page
            .children(refusal)
            .child(conflict(root, cx))
            .into_any_element();
    }
    let empty = book.events().is_empty() && book.unreadable().is_none();
    page = page.child(add_controls(root, empty, width, window, cx));
    page = page.child(kit::gap(XS));
    if empty {
        let footer = list_footer(root, None, cx);
        let pane = kit::Pane::new("timeline-empty").fixed();
        return page.child(pane.messages(footer)).into_any_element();
    }
    let narrow = width < TWO_COLUMNS_FROM;
    root.app.timeline_page.narrow = narrow;
    let details = kit::pane_step::form(Default::default(), kit::on_window_act(cx, escape_details));
    let open = open_event(root);
    if narrow && let Some(id) = &open {
        let back = kit::Button::quiet("timeline-back", "Events")
            .name("All events")
            .icon(icons::HISTORY_BACK)
            .density(Density::Read)
            .on_click(cx.listener(|root, _, window, cx| close_details(root, window, cx)));
        let mut footer = detail_footer(root, id, window, cx);
        footer.extend(list_footer(root, Some(id), cx));
        let form = detail::render(root, id, width, window, cx);
        let pane = kit::Pane::new("timeline-detail-pane").fixed();
        return page
            .child(
                details
                    .flex_1()
                    .min_h_0()
                    .child(kit::button::flush_toolbar(back))
                    .child(pane.child(form).messages(footer)),
            )
            .into_any_element();
    }
    let rows = list::render(root, target, window, cx);
    let footer = list_footer(root, open.as_deref(), cx);
    let list = kit::Pane::new("timeline-list-pane").fixed();
    let rows = kit::v_flex()
        .size_full()
        .children(clock_repair(root, cx))
        .child(div().flex_1().min_h_0().child(rows));
    let list = list.child(rows).messages(footer);
    let with_filters = |room| {
        page.child(filters(root, room, window, cx))
            .child(kit::gap(XS))
    };
    let Some(id) = open else {
        return with_filters(width)
            .child(div().flex_1().min_h_0().child(list))
            .into_any_element();
    };
    let natural = detail_width(width);
    let measure = (width - S - natural).clamp(LIST_MEASURE, LIST_MEASURE * 2.);
    let page = with_filters(width.min(measure));
    let content = width.min(measure + S + natural);
    let column = kit::EdgeColumn::new(
        kit::edge::TIMELINE,
        kit::edge::Side::Right,
        natural,
        PANEL_MIN_WIDTH..=crate::gui::theme::PANEL_DRAG_MAX_WIDTH,
    );
    let side = column.width(content, cx);
    let footer = detail_footer(root, &id, window, cx);
    kit::results::beside_editor(content - side, window, cx);
    let form = detail::render(root, &id, side - L - HAIRLINE_WIDTH, window, cx);
    let pane = kit::Pane::new("timeline-detail-pane").fixed();
    let detail = details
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

/// What the Timeline's file needs from the DM, for each page that shows its events.
pub(super) fn file_messages(root: &SplatRoot, cx: &Context<SplatRoot>) -> Vec<AnyElement> {
    use kit::Tone;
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
            let links = kit::OpenFile::links("timeline-flag", path);
            message = links.into_iter().fold(message, kit::Message::action);
        }
        messages.push(message);
    }
    if let Some(copy) = &book.duplicate {
        let words = "Another timeline file exists. Compare its events with Timeline.md before removing either file.";
        let message = kit::Message::new(Tone::Warning, words);
        let links = kit::OpenFile::links("timeline-copy", copy);
        messages.push(links.into_iter().fold(message, kit::Message::action));
    }
    messages
        .into_iter()
        .map(IntoElement::into_any_element)
        .collect()
}

pub(super) fn acts<'a>(
    id: &'static str,
    acts: impl IntoIterator<Item = &'a crate::design::acts::Act<timeline::Book>>,
    cx: &Context<SplatRoot>,
) -> Vec<AnyElement> {
    kit::acts(
        id,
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
    let mut messages = file_messages(root, cx);
    let others = (root.app.timeline.acts).shown(|owner| open != Some(owner));
    messages.extend(acts("timeline-acts", others, cx));
    messages
}

fn detail_footer(
    root: &mut SplatRoot,
    id: &str,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Vec<AnyElement> {
    let of_event = root.app.timeline.acts.shown(|owner| owner == id);
    let mut footer = acts("timeline-event-acts", of_event, cx);
    let app = &mut root.app;
    let offer = app.sessions.event_link_offer(&app.timeline, id);
    footer.extend(offer.map(|offer| {
        let owner = id.to_owned();
        let update = kit::Button::secondary("timeline-update-links", offer.label)
            .density(Density::Read)
            .on_click(kit::clicked(cx, move |root| {
                let app = &mut root.app;
                app.sessions.update_event_links(&app.timeline, &owner);
            }));
        let message = kit::Message::new(kit::Tone::Info, offer.words);
        message.action(update).into_any_element()
    }));
    let key = crate::sessions::page::event_key(id);
    let acts = &root.app.sessions.acts;
    let planned = acts.of(crate::sessions::page::road_key(id));
    footer.extend(kit::acts(
        "timeline-link-acts",
        acts.shown(|owner| owner == key).chain(planned),
        cx,
        |root| &mut root.app.sessions,
        |sessions| &mut sessions.acts,
    ));
    footer.extend(notes::footer(root, id, window, cx));
    footer
}

fn unread_message(root: &SplatRoot, why: &str, cx: &Context<SplatRoot>) -> kit::Message {
    let book = &root.app.timeline;
    let again = kit::Button::secondary("timeline-read-again", "Try again")
        .density(Density::Read)
        .on_click(kit::clicked(cx, |root| root.app.timeline.retry_read()));
    let mut words = match &book.error {
        Some(error) if book.gone() => format!("Timeline.md is missing. {error}"),
        _ => why.to_owned(),
    };
    // A waiting draft takes the place of the panes that usually show the refusal.
    if book.waiting_draft().is_some()
        && let Some(reason) = book.acts.refusal()
    {
        words.push(' ');
        words.push_str(reason);
    }
    let mut message = kit::Message::new(kit::Tone::Error, words).action(again);
    if book.not_saved() {
        // Events can still be edited when the file is gone. Render the whole file only on Copy.
        let copied = root.pages.timeline.copied_draft.as_ref();
        let copy = kit::Button::secondary("timeline-copy-draft", "Copy my draft")
            .density(Density::Read)
            .copied(copied.and_then(kit::Copied::owner) == Some(&book.revision()))
            .on_click(cx.listener(|root, _, window, cx| {
                let book = &root.app.timeline;
                let receipt = kit::Copied::write(book.revision(), book.draft_text(), window, cx);
                root.pages.timeline.copied_draft = Some(receipt);
            }));
        message = message.action(copy);
    }
    if let Some(path) = book.invalid_file() {
        for link in kit::OpenFile::links("timeline-invalid", path) {
            message = message.action(link);
        }
    }
    if book.gone() {
        let words = "Save this timeline there again";
        message = message.action(
            kit::Button::secondary("timeline-write-again", words)
                .density(Density::Read)
                .on_click(kit::clicked(cx, |root| root.app.timeline.save_again())),
        );
    }
    message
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
    let texts = kit::DraftComparison::new(id, draft.clone(), disk.clone())
        .note_file()
        .source();
    let (draft, disk) = (draft.clone(), disk.clone());
    let message = kit::Message::new(
        kit::Tone::Warning,
        "Timeline.md changed on disk. Choose the version to keep.",
    )
    .copy_draft("timeline-copy-draft", draft.clone())
    .draft_choices(
        ("timeline-overwrite", "Overwrite with my draft"),
        ("timeline-reload", crate::design::RELOAD_DRAFT),
        kit::message::DraftRisk::Write,
        kit::on_edit(cx, move |root, choice| match choice {
            DraftChoice::Keep => root.app.timeline.overwrite(&draft, &disk),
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
    let book = &mut root.app.timeline;
    match book.add_blocked() {
        Some(why) => book.acts.refuse(why),
        None => root.pages.timeline.focus_add = true,
    }
}

/// Show an event that the DM just added, with its result.
fn added(root: &mut SplatRoot, id: String) {
    let app = &mut root.app;
    app.timeline_page.reveal_new(&id, &mut app.timeline);
    let at = app.timeline.position(&id);
    let to = at.and_then(|at| app.timeline.events()[at].session);
    let to = app.sessions.added_to_name(to);
    let runs = &app.timeline_page.plan_names.saved_runs;
    app.timeline.record_added(&id, to.as_deref(), runs);
    app.timeline.offer_full_hp(&id);
}

fn destination_id(root: &mut SplatRoot, after: Option<&str>) -> Option<uuid::Uuid> {
    let app = &mut root.app;
    let session = match (app.timeline_page.filters.session, after) {
        (Some(session), _) => session.id(),
        (None, Some(id)) => app.timeline.events()[app.timeline.position(id)?].session,
        (None, None) => app.sessions.timeline_destination(),
    };
    session.filter(|id| app.sessions.gv_note_of(*id).is_some())
}

fn ready(root: &mut SplatRoot, gap: Option<(&Shape, Option<&str>)>) -> bool {
    let book = &mut root.app.timeline;
    book.read_if_changed();
    if let Some(why) = book.add_blocked() {
        book.acts.refuse(why);
    } else if let Some((drawn, after)) = gap
        && let Err(why) = book.check_gap(drawn, after)
    {
        book.acts.refuse(why);
    } else {
        return true;
    }
    false
}

fn place(root: &mut SplatRoot, id: &str, after: Option<&str>, order: &Shape) {
    if !ready(root, Some((order, after))) {
        return;
    }
    let book = &mut root.app.timeline;
    if let Some(at) = book.position(id) {
        let before = book.events()[..at].last().map(|event| event.id.as_str());
        if after == before || after == Some(id) {
            return;
        }
    }
    if let Err(why) = book.place(id, after) {
        book.acts.refuse(why);
        return;
    }
    root.app.timeline_page.reveal(id, book);
}

fn insert(root: &mut SplatRoot, entry: Insertion<'_>, gap: Option<(&Shape, Option<&str>)>) {
    if !ready(root, gap) {
        return;
    }
    if root.app.page == Page::Sessions {
        super::sessions::with_plan(root, |sessions, _, book, plan| {
            sessions.add_event(entry, book, plan.saved_runs);
        });
        return;
    }
    let session = destination_id(root, entry.after());
    match root.app.timeline.insert(entry, session) {
        Ok(id) => added(root, id),
        Err(why) => root.app.timeline.acts.refuse(why),
    }
}

fn clock_repair(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> Option<gpui::Div> {
    let book = &root.app.timeline;
    let first = book.shape().day_mark_row(1);
    if book.unreadable().is_some() || first == Some(0) {
        return None;
    }
    let order = book.shape();
    let link = if let Some(at) = first {
        let id = book.events()[at].id.clone();
        kit::Link::new("timeline-move-clock", "Move day 1 before the first event").on_click(
            kit::clicked(cx, move |root| {
                place(root, &id, None, &order);
            }),
        )
    } else {
        kit::Link::new("timeline-start-clock", "Add day 1 before the first event").on_click(
            kit::clicked(cx, move |root| {
                insert(root, Insertion::FirstDay(None), Some((&order, None)))
            }),
        )
    };
    Some(
        kit::wrapping_row()
            .gap(S)
            .pb(S)
            .child(kit::help("The clock skips events before the first day."))
            .child(link),
    )
}

/// The order belongs to the open choice, through redraws and disk checks.
#[derive(Clone)]
pub(super) struct Held {
    order: Arc<Shape>,
    source: Source,
}

#[derive(Clone)]
enum Source {
    Picker(String),
    Row(String),
    End(Option<String>),
}

impl State {
    fn after(&self) -> Option<&str> {
        self.held.as_ref().and_then(Held::row)
    }
}

impl Held {
    fn after(id: String, book: &timeline::Book) -> Self {
        Self {
            order: book.shape(),
            source: Source::Row(id),
        }
    }

    fn end(book: &timeline::Book) -> Self {
        Self {
            order: book.shape(),
            source: Source::End(book.events().last().map(|event| event.id.clone())),
        }
    }

    fn row(&self) -> Option<&str> {
        match &self.source {
            Source::Row(id) => Some(id),
            _ => None,
        }
    }
}

const KINDS: &str = "timeline-kinds";
const FIRST_DAY: &str = "timeline-first-day";

fn choose(
    root: &mut SplatRoot,
    held: Held,
    menu: &'static str,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if let Some(id) = held.row() {
        list::focus_row(root, id, window, cx);
    }
    root.pages.timeline.held = Some(held);
    kit::menu::open_popup(menu, window, cx);
    cx.notify();
}

pub(super) fn add_kind(
    root: &mut SplatRoot,
    kind: Kind,
    held: Option<Held>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if kind == Kind::Day && root.app.timeline.needs_first_day() {
        let held = held.unwrap_or_else(|| Held::end(&root.app.timeline));
        choose(root, held, FIRST_DAY, window, cx);
    } else {
        let row = held.as_ref().and_then(Held::row);
        let gap = held
            .as_ref()
            .filter(|_| row.is_some())
            .map(|held| (held.order.as_ref(), row));
        insert(root, Insertion::Here(kind, row), gap);
        cx.notify();
    }
}

fn kinds(from: &[Kind], cx: &Context<SplatRoot>) -> Vec<kit::MenuItem> {
    from.iter()
        .copied()
        .map(|kind| {
            kit::MenuItem::new(kind.word()).on_click(cx.listener(move |root, _, window, cx| {
                let held = root.pages.timeline.held.take();
                add_kind(root, kind, held, window, cx);
            }))
        })
        .collect()
}

pub(super) fn choices(
    root: &mut SplatRoot,
    window: &Window,
    cx: &Context<SplatRoot>,
) -> Option<gpui::Div> {
    let menu = if kit::menu::is_open(&KINDS.into(), window, cx) {
        kinds(&Kind::ALL, cx)
            .into_iter()
            .fold(kit::LayerMenu::new(KINDS.into()), kit::LayerMenu::item)
    } else if kit::menu::is_open(&FIRST_DAY.into(), window, cx) {
        let day = |root: &mut SplatRoot, first: bool| {
            let Some(held) = root.pages.timeline.held.take() else {
                return;
            };
            let row = held.row();
            let (entry, after) = if first {
                (Insertion::FirstDay(row), None)
            } else {
                let after = match &held.source {
                    Source::End(last) => last.as_deref(),
                    _ => row,
                };
                (Insertion::DayHere(row), after)
            };
            insert(root, entry, Some((&held.order, after)));
        };
        kit::LayerMenu::new(FIRST_DAY.into())
            .item(
                kit::MenuItem::new("Before the first event")
                    .on_click(kit::clicked(cx, move |root| day(root, true))),
            )
            .item(
                kit::MenuItem::new("Here").on_click(kit::clicked(cx, move |root| day(root, false))),
            )
    } else {
        return None;
    };
    let after = root.pages.timeline.after().map(str::to_owned);
    let menu = if let Some(row) = &after
        && !root.app.timeline_page.session_choices.is_empty()
    {
        let session = destination_id(root, Some(row));
        let name = session_name(root, session);
        menu.top(
            div()
                .px(S)
                .py(XS)
                .child(kit::secondary_text(format!("Add to {name}"))),
        )
    } else {
        menu
    };
    let top = after
        .as_ref()
        .and_then(|row| list::below(root, row))
        .unwrap_or_default();
    Some(menu.at(gpui::point(px(0.), top)))
}

fn session_name(root: &SplatRoot, id: Option<uuid::Uuid>) -> String {
    root.app
        .sessions
        .added_to_name(id)
        .unwrap_or_else(|| "No session".to_owned())
}

const DESTINATION_WIDTH: Pixels = px(crate::design::tokens::READER_MEASURE / 4.0);

/// A shared number needs more room. Let a long choice wrap before it crowds out the search.
fn session_width(window: &Window, label: &str, minimum: Pixels, width: Pixels) -> Pixels {
    let words = kit::measure::width(window, crate::gui::theme::Type::Body, label);
    (words + crate::gui::theme::ICON_SLOT + S * 2. + XS)
        .min(width / 2.)
        .max(minimum)
}

fn no_sessions(root: &SplatRoot) -> &'static str {
    root.pages
        .timeline
        .missing_folder
        .or_else(|| root.app.sessions.folder_read_warning())
        .unwrap_or("No sessions yet")
}

/// The session of new events, with the way back to the one that plays.
fn destination(
    root: &mut SplatRoot,
    picker_width: Pixels,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    if root.app.timeline_page.session_choices.is_empty() {
        let new = root
            .pages
            .timeline
            .missing_folder
            .is_none()
            .then(|| pickers::new_session("timeline-create-session", root, cx));
        let none = kit::secondary_text(no_sessions(root));
        return kit::h_flex()
            .gap(S)
            .child(none)
            .children(new)
            .into_any_element();
    }
    let current = destination_id(root, None);
    let playing = root.app.sessions.gv_list_playing();
    let name = |id| session_name(root, id);
    if root.app.timeline_page.filters.session.is_some() {
        return kit::secondary_text(format!("Add to {}", name(current))).into_any_element();
    }
    let picker = pickers::session(
        "timeline-new-events-session",
        "Session for new events",
        false,
        |root, to| (root.app.sessions).send_next_event_to(to.and_then(Session::id)),
        cx,
    )
    .clear("No session")
    .width(picker_width)
    .chosen(name(current), current.map(Session::Named));
    let back = (current != playing).then(|| {
        kit::Link::new("timeline-return-to-play", format!("Use {}", name(playing)))
            .wrap()
            .on_click(kit::clicked(cx, |root| {
                root.app.sessions.follow_play_for_events()
            }))
    });
    kit::h_flex()
        .id("timeline-destination")
        .flex_wrap()
        .max_w_full()
        .with_tooltip(
            "New events go here until you leave Timeline. Play stays in the same session.",
        )
        .gap(S)
        .child(kit::secondary_text("Add to"))
        .child(picker)
        .children(back)
        .into_any_element()
}

/// The room of `destination` on its line.
fn destination_width(root: &mut SplatRoot, picker_width: Pixels, window: &Window) -> Pixels {
    use crate::gui::theme::Type;
    use kit::measure::width;
    if root.app.timeline_page.session_choices.is_empty() {
        if let Some(warning) = root.pages.timeline.missing_folder {
            return width(window, Type::Small, warning);
        }
        let label = super::sessions::new_label(&root.app.sessions);
        let words = format!("{}  {label}…", no_sessions(root));
        return width(window, Type::Body, &words) + S * 2.;
    }
    let current = destination_id(root, None);
    let to = width(window, Type::Small, "Add to") + S;
    if root.app.timeline_page.filters.session.is_some() {
        let name = session_name(root, current);
        return to + width(window, Type::Small, &name);
    }
    let playing = root.app.sessions.gv_list_playing();
    let back = (current != playing).then(|| {
        let back = format!("Use {}", session_name(root, playing));
        S + width(window, Type::Body, &back)
    });
    to + picker_width + back.unwrap_or_default()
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
    if std::mem::take(&mut root.pages.timeline.focus_add) {
        choose(root, Held::end(&root.app.timeline), KINDS, window, cx);
    }
    let popup = if root.pages.timeline.after().is_none() {
        choices(root, window, cx)
    } else {
        None
    };
    let blocked = root.app.timeline.add_blocked();
    let session = destination_id(root, None);
    let picker_width = session_width(
        window,
        &session_name(root, session),
        DESTINATION_WIDTH,
        width,
    );
    let destination_room = destination_width(root, picker_width, window) + M;
    let button = |kind: Kind| {
        let button = match kind {
            Kind::Day => {
                let label = root.app.timeline.start_day_label(session);
                if empty {
                    kit::Button::primary(id(kind), label)
                } else {
                    kit::Button::quiet(id(kind), label).icon(icons::ADD)
                }
            }
            Kind::Encounter => kit::Button::quiet(id(kind), "Record fight"),
            _ => {
                let name = crate::rests::Rest::of_kind(kind).map_or_else(
                    || format!("Add {}", kind.word()),
                    |rest| rest.record_label().to_owned(),
                );
                kit::Button::quiet(id(kind), kind.word()).name(name)
            }
        };
        button
            .when(kind != Kind::Day, |button| button.icon(icons::ADD))
            .when(kind == Kind::Encounter, |button| button.hint(FIGHT_HELP))
            .density(Density::Read)
            .blocked(blocked)
            .on_click(kit::once(cx.listener(move |root, _, window, cx| {
                add_kind(root, kind, None, window, cx);
            })))
    };
    // Day 1 is the first step, so the other events of an empty timeline wait in a menu. They also
    // wait there when their buttons do not fit on one line.
    // The buttons after `Start Day N` stand still when the day gets one more digit.
    let day = kit::Button::quiet(id(Kind::Day), "Start Day 999").icon(icons::ADD);
    let day = day.density(Density::Read).width(window);
    let room = |kind| {
        if kind == Kind::Day && !empty {
            day
        } else {
            px(0.)
        }
    };
    let widths = Kind::ALL.map(|kind| button(kind).width(window).max(room(kind)));
    let line: Pixels = widths.iter().sum();
    let one_menu = empty || line + destination_room > width;
    let (shown, rest) = Kind::ALL.split_at(if one_menu { 1 } else { Kind::ALL.len() });
    let more = one_menu.then(|| {
        let other = if empty {
            kit::Button::quiet("timeline-add-other", format!("Other event {}", icons::DOWN))
                .name("Add another event")
        } else {
            kit::Button::quiet("timeline-add-other", "Add event").icon(icons::ADD)
        };
        let other = other.density(Density::Read).blocked(blocked);
        let menu = kit::MenuButton::new("timeline-other-events", other);
        kinds(rest, cx)
            .into_iter()
            .fold(menu, kit::MenuButton::item)
    });
    let buttons = kit::wrapping_row()
        .relative()
        .children(
            (shown.iter()).map(|&kind| div().flex_none().min_w(room(kind)).child(button(kind))),
        )
        .children(more)
        .children(popup.map(|menu| div().absolute().bottom_0().child(menu)));
    let destination = destination(root, picker_width, cx);
    if empty {
        return super::page_empty(
            Page::Timeline,
            icons::TIMELINE,
            "Nothing on the timeline yet",
            Some(
                "Day 1 starts the story clock. Days count time in your story, not the date you play. Fights you run appear here automatically.",
            ),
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
    const SEARCH_LEAST: Pixels = px(160.0);
    let keys = list::keys(root);
    let page = &root.app.timeline_page;
    let filters = &page.filters;
    let labels = FILTERS.map(|(label, _)| label);
    let tabs = kit::Segmented::new("timeline-filter", labels, filters.kind).on_select(
        kit::on_edit(cx, |root, index: &usize| {
            root.app.timeline_page.filters.kind = *index;
        }),
    );
    let key = filters.session;
    let words = key.map_or_else(
        || "All sessions".to_owned(),
        |key| session_name(root, key.id()),
    );
    let session_width = session_width(window, &words, SESSION_WIDTH, width);
    let reserved = if page.session_choices.is_empty() {
        px(0.)
    } else {
        S + session_width
    };
    // The tabs give way to one button before the search is too short for its words.
    let (tabs, _) = tabs.fit(width - L - SEARCH_LEAST - reserved, window);
    let search = kit::TextField::new(SEARCH, filters.search.clone())
        .search()
        .clearable("timeline-clear", "Clear timeline search")
        .placeholder("Find an event…")
        .name("Search the timeline")
        .on_change(kit::on_edit(cx, |root, words: &str| {
            root.app.timeline_page.filters.search = words.to_owned();
        }));
    let session = (!page.session_choices.is_empty()).then(|| {
        pickers::session(
            "timeline-session-filter",
            "Show one session",
            true,
            |root, session| {
                root.app.timeline_page.filters.session = session;
            },
            cx,
        )
        .clear("All sessions")
        .width(session_width)
        .chosen(words, key)
    });
    let search = div().flex_1().min_w_0().child(keys.field(search, cx));
    let controls = kit::h_flex().flex_1().gap(S).child(search);
    let controls = controls.children(session);
    kit::h_flex().w(width).gap(L).child(tabs).child(controls)
}
