//! Lookup's panel: its title line, the search field, the results and what the reader shows.
use crate::gui::kit::{self, Button, IconButton, Link, Message, Row, TextField, Tone};
use crate::gui::pages::world::{panes::open_note, reader};
use crate::gui::pages::{canvas, encounters::add_to, filters, screen::placement, timeline};
use crate::gui::theme::{Density, L, M, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons};
use crate::history::Step;
use crate::lookup::card::Destination;
use crate::lookup::filters::{Kind, Op};
use crate::lookup::panel_view::{RESULTS_LISTED, Results, SEARCH_HINT, Showing, Shown};
use crate::lookup::{GeneratedCard, Lookup, NoteFile, SearchFocus, WrittenIn};
use crate::world::WorldType;
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    Window, div, prelude::*,
};
use splat_content_ui::npc_generator::Reroll;
use splat_encounters_ui::encounters::Roster;

const RESULT_ROW: gpui::Pixels = gpui::px(40.0);

const GENERATED: &str = "LookupGeneratedNpc";

pub(crate) fn generated_focused(window: &Window) -> bool {
    kit::field::in_context(GENERATED, window)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Host {
    Panel,
    Tile { open_line: bool, rows: usize },
}

impl Host {
    fn search(self) -> filters::Host {
        match self {
            Self::Panel => filters::Host::Lookup,
            Self::Tile { .. } => filters::Host::Tile,
        }
    }

    fn single_row_tile(self) -> bool {
        matches!(self, Self::Tile { rows: 1, .. })
    }

    /// A draft and its repair choices share the reader. Keep one match at
    /// minimum height and split any extra height between results and reader.
    fn panel_rows(lookup: &Lookup, height: gpui::Pixels) -> usize {
        if lookup.results_shown()
            && let Showing::Entry(at) = lookup.showing()
            && let Some(index) = lookup.index()
            && let Some(item) = index.items.get(at)
            && let Some(copies) = index.duplicate_copies(item)
            && lookup.reader.unsaved(copies[0].id())
        {
            let extra = height - gpui::px(crate::gui::WINDOW_MIN_SIZE.1);
            return (1 + (extra / (RESULT_ROW * 2.)) as usize).min(RESULTS_LISTED);
        }
        RESULTS_LISTED
    }

    pub(crate) fn tile_rows(lookup: &Lookup, height: gpui::Pixels) -> usize {
        let room = (f32::from(height) / f32::from(RESULT_ROW * 2.0)) as usize;
        if room < RESULTS_LISTED && lookup.here.highlight.is_some() && !lookup.here.seen.show_all {
            1
        } else {
            room.clamp(1, RESULTS_LISTED)
        }
    }
}

pub(crate) fn history_button(
    step: Step,
    tile: bool,
    owns_keys: bool,
    available: bool,
) -> IconButton {
    let (id, name, key, none) = match step {
        Step::Back => ("back", "Back in Lookup", " (Alt+Left)", "earlier"),
        Step::Forward => ("forward", "Forward in Lookup", " (Alt+Right)", "later"),
    };
    let place = if tile { "lookup-tile" } else { "lookup" };
    let id = SharedString::from(format!("{place}-{id}"));
    IconButton::history(id, step, name)
        .blocked((!available).then(|| format!("No {none} entry in Lookup.")))
        .hint(format!("{name}{}", if owns_keys { key } else { "" }))
}

pub(crate) fn view(
    root: &mut SplatRoot,
    host: Host,
    width: gpui::Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    root.pages.lookup.room = width;
    let owns_keys = super::has_keyboard(root, window, cx);
    let form = root.app.page == crate::Page::Screen && root.pages.screen.form.is_some();
    let lookup = &mut root.app.lookup;
    let query = lookup.refresh_matches();
    let mut focus = if form {
        SearchFocus::Keep
    } else {
        std::mem::take(&mut lookup.focus_search)
    };
    if focus == SearchFocus::Reader {
        focus = if owns_keys {
            super::focus_shown(root, window, cx)
        } else {
            SearchFocus::Keep
        };
    }
    let page = match host {
        Host::Panel => Host::panel_rows(&root.app.lookup, window.viewport_size().height),
        Host::Tile { rows, .. } => rows,
    };
    // A new copy or a shorter window can put the open file below the results.
    let reveal =
        focus == SearchFocus::Selected || (host == Host::Panel && page < root.pages.lookup.listed);
    let keys = result_keys(root, page, reveal);
    let recent = Recent::of(root);
    // A link marks its row, but Enter in the search still asks for the best match.
    let search_keys = keys.clone().keeps_enter(|root| {
        let lookup = &mut root.app.lookup;
        if lookup.here.highlight.is_none() || lookup.has_found_row() {
            return false;
        }
        if lookup.accept_search() {
            lookup.focus_search = SearchFocus::Reader;
        }
        true
    });
    let listed = if root.app.lookup.results_shown() {
        Some(&search_keys)
    } else {
        recent.as_ref().and_then(|recent| recent.keys.as_ref())
    };
    let column = kit::v_flex().size_full().gap(XS).bg(colors().page);
    let (mut column, open_line) = match host {
        Host::Tile { open_line, .. } => (column, open_line),
        Host::Panel => {
            let (title, open_line) = title_line(root, width, owns_keys, window, cx);
            (column.p(M).child(title), open_line)
        }
    };
    column = column.child(search_line(root, host, width, focus, listed, window, cx));
    let lookup = &root.app.lookup;
    if let Some(error) = &lookup.error {
        let retry = kit::clicked(cx, |root: &mut SplatRoot| {
            root.app.lookup.read_again();
        });
        column = column.child(
            Message::new(
                Tone::Error,
                format!("Lookup could not read the content: {error}"),
            )
            .action(Button::secondary("lookup-retry", "Try again").on_click(retry)),
        );
    }
    let Some(index) = lookup.index() else {
        let busy = kit::reading("Reading content…");
        return column
            .children(lookup.error.is_none().then_some(busy))
            .into_any_element();
    };
    if let Some(first) = index.broken_world.first() {
        let count = crate::design::count(index.broken_world.len(), "note", "notes");
        let path = first.0.clone();
        let fault = kit::Status::new(
            icons::ERROR,
            format!("{count} cannot be read"),
            colors().result.error,
        );
        let show =
            Link::new("lookup-broken-show", "Show").on_click(kit::clicked(cx, move |root| {
                root.app.repair_in_world(&path);
            }));
        column = column.child(
            kit::wrapping_row()
                .gap(S)
                .child(kit::status(&fault))
                .child(show),
        );
    }
    let on_card = lookup.generated_on_screen();
    if let Some(error) = &lookup.here.create_error
        && !(on_card && crate::world::entry_name_error(error.message()))
    {
        column = column.child(Message::new(Tone::Error, error.message().to_owned()));
    }
    column = column.children(kit::acts(
        "lookup-npc-result",
        lookup.acts.newest_first(),
        cx,
        |root| &mut root.app.lookup,
        |lookup| &mut lookup.acts,
    ));
    if lookup.offers_results() && lookup.match_count() > 1 {
        let count = crate::design::count(lookup.match_count(), "result", "results");
        column = column.child(kit::button::flush_line([Button::quiet(
            "lookup-show-results",
            format!("Show {count}"),
        )
        .name("Show the results")
        .density(Density::Read)
        .on_click(kit::clicked(cx, move |root| {
            root.app.lookup.open_results();
            if host.single_row_tile() {
                root.app.lookup.here.seen.show_all = true;
            }
        }))]));
    }
    let has_words = !lookup.query().is_empty();
    // Beside results, the last line of the list offers a new note.
    let creates = has_words && lookup.match_count() == 0;
    let pending = lookup.search_pending();
    if !pending && !lookup.results_shown() {
        root.pages.lookup.listed = 0;
    }
    if pending {
        let line = Density::Read.control();
        let room = match root.pages.lookup.listed {
            0 => line,
            rows => kit::KeyList::height_for_rows(RESULT_ROW, rows) + line,
        };
        column = column.child(div().min_h(room).child(kit::searching()));
    } else if lookup.results_shown() {
        column = column.child(results(root, host, &keys, page, width, window, cx));
    } else if matches!(lookup.showing(), Showing::Entry(_) | Showing::Written(_))
        && lookup.here.highlight.is_none()
        && crate::lookup::filters::Query::parse(lookup.query()).filtered()
    {
        column = column.child(kit::secondary_text("Outside these results"));
    } else if let Some(recent) = recent {
        root.pages.lookup.creating = false;
        column = column.children(recent.draw(root, window, cx));
    }
    if creates {
        column = column.children(creation(root, window, cx));
    }
    let rest = div().flex_1().min_h_0();
    if on_card {
        let name = focus == SearchFocus::Reader;
        let card = card(root, (generated_focused(window), name), cx);
        return column
            .child(rest.key_context(GENERATED).child(card))
            .into_any_element();
    }
    column = column.child(kit::rule());
    if open_line {
        column = column.children(open_action(&root.app, true, cx));
    }
    column = column.children(super::super::screen::placement::section_pins(root, cx));
    if let Some(npc) = root.app.lookup.generated() {
        let show = Link::new("lookup-unsaved-show", "Show");
        let show = show.on_click(kit::clicked(cx, |root| root.app.lookup.show_generated()));
        column = column.child(kit::pane_step::held_row(
            crate::world::UNSAVED_NPC,
            &npc.name,
            show,
        ));
    }
    let showing = root.app.lookup.showing();
    let rest = rest.when(
        matches!(showing, Showing::Entry(_) | Showing::Written(_)),
        |rest| kit::panes::on_read(rest, cx, |root| root.app.lookup.finish_search()),
    );
    let body = match showing {
        Showing::Written(at) => written(root, at, &query, cx),
        Showing::Entry(position) => super::entry::render(root, position, window, cx),
        Showing::Generated | Showing::Choice | Showing::Nothing => {
            let choices = reader::link_choices(root, reader::Host::Lookup, &index, cx);
            let starts = query.is_empty() && choices.is_none();
            let help = starts.then(|| {
                let mut words = match root.app.lookup.campaign() {
                    Some(_) => crate::lookup::SEARCH_HELP.to_owned(),
                    None => crate::lookup::SEARCH_HELP_ALONE.to_owned(),
                };
                if host == Host::Panel {
                    words = format!("{words} {}", crate::lookup::PANEL_CLOSES);
                }
                kit::help(words).pt(S)
            });
            let generate = starts.then(|| generate(root, cx)).flatten();
            kit::Pane::new("lookup-nothing")
                .children(choices)
                .children(help)
                .children(generate.map(|act| kit::button::flush_line([act]).pt(S)))
                .messages(super::entry::results(root, None, Vec::new(), cx))
                .into_any_element()
        }
    };
    column.child(rest.child(body)).into_any_element()
}

fn title_line(
    root: &SplatRoot,
    width: gpui::Pixels,
    owns_keys: bool,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> (gpui::Div, bool) {
    let lookup = &root.app.lookup;
    let open_line = opens(&root.app).is_some_and(|(words, _)| {
        let title = kit::measure::width(window, Type::Heading, "Lookup");
        let buttons = (Density::Read.control() + XS) * 3.0;
        open_action_width(window, words) + title + buttons + L + XS > width
    });
    let open = if open_line {
        None
    } else {
        open_action(&root.app, false, cx)
    };
    let history = [Step::Back, Step::Forward].map(|step| {
        history_button(step, false, owns_keys, lookup.can_step(step)).on_click(
            cx.listener(move |root, _, window, cx| super::press_step(root, step, window, cx)),
        )
    });
    let close = IconButton::new("lookup-close", icons::CLOSE, "Close Lookup")
        .on_click(kit::clicked(cx, |root| root.app.lookup.close()));
    let line = kit::h_flex()
        .gap(XS)
        .min_h(Density::Read.control())
        .child(kit::text(Type::Heading, colors().text, "Lookup"))
        .children(history)
        .child(div().flex_1())
        .children(open)
        .child(close);
    (line, open_line)
}

fn search_line(
    root: &mut SplatRoot,
    host: Host,
    width: gpui::Pixels,
    focus: SearchFocus,
    keys: Option<&kit::Keys<SplatRoot>>,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let lookup = &root.app.lookup;
    let find = &root.pages.lookup.jump.find;
    let showing = lookup.showing();
    let reads = matches!(showing, Showing::Entry(_) | Showing::Written(_));
    if find.is_open() && (focus != SearchFocus::Keep || !reads) {
        find.leave();
    }
    if find.is_open() {
        let note = matches!(showing, Showing::Written(_));
        return kit::FindBar::new("lookup-find", find)
            .in_header()
            .placeholder(if note {
                "Find in note"
            } else {
                "Find in entry"
            })
            .into_any_element();
    }
    let host = host.search();
    // With no campaign there is no place to be in and no note to mention.
    let ops: &'static [Op] = match lookup.campaign() {
        Some(_) => &Op::ALL,
        None => &[Op::Type],
    };
    let field = TextField::search_for(
        host.id("search"),
        lookup.query().to_owned(),
        crate::lookup::SEARCH_NAME,
        SEARCH_HINT,
        cx,
        |root, words| root.app.lookup.set_query(words),
    )
    .focus_selected(focus == SearchFocus::Selected)
    .clearable("lookup-search-clear", "Clear")
    .keeps_on_escape()
    .on_enter(kit::on_window_act(cx, |root, window, cx| {
        if root.app.lookup.accept_search() {
            super::focus_reader(root, window, cx);
        }
        cx.notify();
    }));
    // The folded list has no row for the keys yet.
    let field = match keys {
        Some(_) => field,
        None => field.list_keys(unfolds(cx)),
    };
    if !lookup.offers_results() || lookup.match_count() != 1 {
        return filters::search(host, ops, field, keys, width, window, cx).into_any_element();
    }
    let width = width - IconButton::SIZE - XS;
    let search = filters::search(host, ops, field, keys, width, window, cx);
    let show = IconButton::new("lookup-show-results", icons::DOWN, "Show the results")
        .hint("Show the result and its actions")
        .on_click(kit::clicked(cx, |root| root.app.lookup.open_results()));
    kit::h_flex()
        .items_start()
        .gap(XS)
        .child(div().flex_1().min_w_0().child(search))
        .child(show)
        .into_any_element()
}

/// Down in the search opens the results or the Recent that the open entry folded.
fn unfolds(
    cx: &Context<SplatRoot>,
) -> impl Fn(&gpui::KeyDownEvent, &mut Window, &mut gpui::App) + 'static {
    let root = cx.weak_entity();
    move |event, _, cx| {
        let key = &event.keystroke;
        if key.modifiers.modified() || key.key != "down" {
            return;
        }
        let _ = root.update(cx, |root, cx| {
            if root.app.lookup.offers_results() {
                root.app.lookup.open_results();
            } else if Recent::of(root).is_some_and(|recent| !recent.shown.is_empty()) {
                root.pages.lookup.expanded_recent = Some(root.app.lookup.showing());
                if let Some(keys) = Recent::of(root).and_then(|recent| recent.keys) {
                    keys.set_active(root, 0);
                }
            } else {
                return;
            }
            cx.stop_propagation();
            cx.notify();
        });
    }
}

/// The party member whose note Lookup shows.
fn member(app: &crate::Splat) -> Option<String> {
    let shown = matches!(app.lookup.showing(), Showing::Entry(_));
    let note = app.lookup.current_id().filter(|_| shown)?;
    Some(app.party.member_of(note)?.1)
}

/// The page that has what the reader shows, as the words of its button, and why it cannot open.
pub(crate) fn opens(app: &crate::Splat) -> Option<(&'static str, Option<String>)> {
    let shown = app.lookup.showing();
    let note = app.lookup.current_id();
    page_of(app, shown, note)
}

/// The same for an entry or a note of the results.
fn page_of(
    app: &crate::Splat,
    shown: Showing,
    note: Option<uuid::Uuid>,
) -> Option<(&'static str, Option<String>)> {
    let note = note.filter(|_| matches!(shown, Showing::Entry(_)));
    if note.and_then(|note| app.party.member_of(note)).is_some() {
        return Some(("Open in Party", None));
    }
    let label = app.lookup.open_label(shown)?;
    Some((label, app.lookup.open_reason(label)))
}

/// Opens what the reader shows on its own page. Its reader takes the keyboard, and Back shows this
/// page with Lookup beside it again.
fn open_shown(root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
    cx.notify();
    let panel = root.app.lookup.open;
    let shown = root.app.lookup.visit();
    open_page(root, cx);
    if root.app.lookup.open {
        return;
    }
    if panel {
        root.places.left_lookup(shown);
    }
    match root.app.page {
        crate::Page::World => root.pages.world.jump.find.focus_reader(window, cx),
        crate::Page::Library => root.pages.library.to_reader = true,
        _ => {}
    }
}

fn open_page(root: &mut SplatRoot, cx: &mut Context<SplatRoot>) {
    if let Some(id) = member(&root.app) {
        root.app.lookup.close();
        crate::gui::pages::party::open_member(root, id, cx);
        return;
    }
    let state = &mut root.pages.lookup;
    let lookup = &root.app.lookup;
    if let Some((place, excerpt)) =
        lookup.written_to_open(|note| super::WrittenView::source(state, lookup, note))
    {
        return root.app.open_written(place, excerpt.as_ref());
    }
    let Some(mut open) = root.app.lookup.entry_to_open() else {
        return;
    };
    if let Some(found) = state.jump.find.current_match() {
        if let Some(campaign) = root.app.campaigns.active_id()
            && let Some(bytes) = found.source.clone()
            && let Some(snapshot) = root.app.world_notes.snapshot(campaign, open.file.id)
        {
            open.passage = crate::world::Passage::found(&snapshot.words, bytes);
        }
        open.find = Some(found);
    }
    root.app.open_from_lookup(open);
}

pub(crate) fn open_action(
    app: &crate::Splat,
    own_line: bool,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let (words, blocked) = opens(app)?;
    let action = Button::quiet("lookup-open", words)
        .density(Density::Read)
        .blocked(blocked)
        .on_click(cx.listener(|root, _, window, cx| open_shown(root, window, cx)));
    Some(if own_line {
        kit::button::flush_line([action]).into_any_element()
    } else {
        action.icon(icons::OPEN_OUT).into_any_element()
    })
}

pub(crate) fn open_action_width(window: &Window, words: &'static str) -> gpui::Pixels {
    Button::quiet("lookup-open", words)
        .density(Density::Read)
        .icon(icons::OPEN_OUT)
        .width(window)
}

fn results(
    root: &mut SplatRoot,
    host: Host,
    keys: &kit::Keys<SplatRoot>,
    page: usize,
    width: gpui::Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let count = root.app.lookup.result_count();
    if count == 0 {
        let lookup = &root.app.lookup;
        let index = lookup.index();
        if let Some(words) = filters::next_step(lookup.query(), index.as_deref()) {
            return kit::text(Type::Body, colors().muted, words).into_any_element();
        }
        let field = host.search().id("search");
        return kit::NoMatches::new(field, "entries or notes", lookup.query()).into_any_element();
    }
    let list = keys.list(
        "lookup_results",
        "Results",
        root,
        RESULT_ROW,
        |root, at, window, _| result_row(root, at, window),
        cx,
    );
    let room = &mut root.pages.lookup.listed;
    *room = count.max(*room).min(page);
    let room = kit::KeyList::height_for_rows(RESULT_ROW, *room);
    let list = div().min_h(room).child(list);
    let lookup = &root.app.lookup;
    let one = host.single_row_tile() && count > 1 && !lookup.here.seen.show_all;
    let more = one || count < lookup.match_count();
    let all = more.then(|| {
        let words = format!("Show all {}", lookup.match_count());
        Button::quiet("lookup-show-all", words)
            .hint("List every match, without more typing")
            .density(Density::Read)
            .on_click(kit::clicked(cx, |root| {
                root.app.lookup.here.seen.show_all = true
            }))
    });
    // A small tile keeps its room for the results.
    let kinds = if host.single_row_tile() {
        &[]
    } else {
        lookup.kinds()
    };
    let creating = root.pages.lookup.creating;
    let create = lookup.new_name().map(|_| {
        Button::quiet("lookup-create", "New note")
            .name("Create a new note")
            .density(Density::Read)
            .icon_after(if creating { icons::DOWN } else { icons::NEXT })
            .on_click(kit::clicked(cx, move |root| {
                root.pages.lookup.creating = !creating;
            }))
    });
    // During a repair the choices can use the space of an empty action line.
    let reserve = host != Host::Panel || page == RESULTS_LISTED;
    let line = (reserve || all.is_some() || !kinds.is_empty() || create.is_some())
        .then(|| result_line(all, kinds, create, width, window, cx));
    let form = creating.then(|| creation(root, window, cx)).flatten();
    kit::v_flex()
        .child(list)
        .children(line)
        .children(form)
        .into_any_element()
}

/// The line under the results: `first`, each kind with its count, then `last`. It keeps its height, so
/// the entry under it stays in its place while the DM types. The kinds that do not fit are in a menu.
fn result_line(
    first: Option<Button>,
    kinds: &[(Kind, usize)],
    mut last: Option<Button>,
    width: gpui::Pixels,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> gpui::Div {
    let mut acts: Vec<Button> = first.into_iter().collect();
    let more = |shown| {
        let words = if shown { "More" } else { "Kinds" };
        Button::quiet("lookup-more-kinds", words)
            .name("Other kinds")
            .icon_after(icons::DOWN)
            .density(Density::Read)
    };
    let mut room = width - M * 2.0;
    for act in acts.iter().chain(&last) {
        room -= act.width(window);
    }
    let mut menu = None;
    for (at, &(kind, count)) in kinds.iter().enumerate() {
        let words = format!("{} {count}", kind.label());
        let id = SharedString::from(format!("lookup-kind-{}", kind.label()));
        let show = kit::clicked(cx, move |root: &mut SplatRoot| {
            root.app.lookup.show_kind(kind)
        });
        let button = Button::quiet(id.clone(), words.clone())
            .hint("Show only these")
            .density(Density::Read);
        room -= button.width(window);
        // The last kind needs no room for the menu.
        let kept = if at + 1 == kinds.len() {
            gpui::px(0.0)
        } else {
            more(true).width(window)
        };
        if menu.is_none() && room >= kept {
            acts.push(button.on_click(show));
            continue;
        }
        let rest = menu.unwrap_or_else(|| kit::MenuButton::new("lookup-kinds", more(at > 0)));
        menu = Some(rest.item(kit::MenuItem::keyed(id, words).on_click(show)));
    }
    if menu.is_none() {
        acts.extend(last.take());
    }
    let line = div().min_w_0().child(kit::button::flush_line(acts));
    kit::h_flex()
        .min_h(Density::Read.control())
        .gap(S)
        .child(line)
        .children(menu)
        .children(last)
}

/// The marks of its faults stay beside the title when a narrow row cuts the detail.
fn result_row(root: &mut SplatRoot, at: usize, window: &mut Window) -> Option<Row> {
    let c = colors();
    let row = root.app.lookup.result_row_with_member(at, |item| {
        crate::gui::pages::party::member_result(root, item)
    })?;
    let to = row.file.clone().map(|file| Destination::Object {
        id: file.id,
        path: file.path,
        heading: file.heading,
    });
    let whole = row.note.filter(|note| canvas::takes(root, note));
    let whole = whole.map(|note| {
        let ghost = kit::drag::Ghost::new(icons::LIBRARY, row.title.clone());
        (kit::drag::WholeNote(note), ghost)
    });
    let drag = row.file.map(|file| {
        let clue = placement::file_clue(root, file.id);
        let name = crate::library::presentation::list_subtitle(&row.title, clue.as_deref());
        let count = add_to::count(root, add_to::From::Lookup, file.id);
        let label = match (add_target(root, &file), count) {
            (Some((_, (_, destination))), Ok(n)) => {
                let copies = crate::encounters::times(n);
                format!("{copies}{name} → {destination}")
            }
            _ => name,
        };
        (file, kit::drag::Ghost::new(icons::LIBRARY, label))
    });
    let mut line = kit::flex_row()
        .items_baseline()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .child(
            // A long name gives way to the kind, which tells two results of one name apart.
            kit::marked(Type::Body, c.text, row.title.clone(), &row.terms).min_w_0(),
        );
    let mut rest = row.detail.clone();
    for (mark, tone) in [
        (icons::WARN, c.result.warning),
        (icons::ERROR, c.result.error),
    ] {
        if rest.contains(mark) {
            rest = rest.replace(&format!("{mark} "), "");
            line = line.child(kit::icon(mark, Type::Small, tone).pl(XS));
        }
    }
    if !rest.is_empty() {
        let (kind, more) = rest.split_once(" · ").unwrap_or((&rest, ""));
        let kind = kit::secondary_text(format!(" · {kind}")).truncate();
        line = line.child(kind.flex_none().max_w_1_2());
        if !more.is_empty() {
            let more = kit::secondary_text(format!(" · {more}")).truncate();
            line = line.child(more.flex_1().min_w_0());
        }
    }
    let said = [&row.title, &row.detail].into_iter().chain(&row.line);
    let said = said.filter(|words| !words.is_empty()).map(String::as_str);
    let said = said.collect::<Vec<_>>().join(" · ");
    let excerpt = row.line.map(|line| match row.folder {
        true => kit::text::path_line(Type::Small, c.muted, line),
        false => kit::marked(Type::Small, c.muted, line, &row.terms),
    });
    Some(
        Row::new(("lookup-result", at), said)
            .only_words(true)
            .selected(row.selected)
            .object(
                to.filter(|_| !row.selected),
                &root.pages.lookup.result_keys,
                None,
                window,
            )
            .drags(drag)
            .drags_note(whole)
            .child(
                kit::v_flex()
                    .min_w_0()
                    .flex_1()
                    .child(line)
                    .children(excerpt),
            ),
    )
}

/// The first step with nothing open, and the last act beside something that is.
fn generate(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> Option<Button> {
    root.app.lookup.offers_generate().then(|| {
        Button::quiet("lookup-generate", "Generate NPC")
            .icon(icons::DICE)
            .density(Density::Read)
            .on_click(kit::clicked(cx, |root| root.app.lookup.generate()))
    })
}

/// What stands under a search with no words.
struct Recent {
    shown: Vec<(Shown, String, String)>,
    /// The keys of the open list, also from the search. None while it is folded or empty.
    keys: Option<kit::Keys<SplatRoot>>,
}

impl Recent {
    fn of(root: &SplatRoot) -> Option<Self> {
        let lookup = &root.app.lookup;
        let reads = lookup.index().is_none() || lookup.search_pending();
        if reads || !lookup.query().is_empty() || lookup.generated_on_screen() {
            return None;
        }
        let shown = lookup.recent();
        let showing = lookup.showing();
        let folded =
            showing != Showing::Nothing && root.pages.lookup.expanded_recent != Some(showing);
        let keys = (!folded && !shown.is_empty()).then(|| {
            let ids = shown
                .iter()
                .map(|(place, ..)| Some(format!("{place:?}").into()));
            let index = std::rc::Rc::new(kit::RowIndex::new(ids));
            let places: Vec<_> = shown.iter().map(|(place, ..)| place.clone()).collect();
            kit::Keys::new(
                shown.len(),
                shown.len(),
                |root: &mut SplatRoot| &mut root.pages.lookup.recent_keys,
                move |_| index.clone(),
                move |root: &mut SplatRoot, row, window, cx| {
                    root.pages.lookup.expanded_recent = None;
                    // The next Enter in the search is not for this row.
                    root.pages.lookup.recent_keys.reset();
                    root.app.lookup.open_recent(&places[row]);
                    super::focus_reader(root, window, cx);
                    cx.notify();
                    true
                },
            )
        });
        Some(Self { shown, keys })
    }

    fn draw(
        self,
        root: &mut SplatRoot,
        window: &mut Window,
        cx: &mut Context<SplatRoot>,
    ) -> Option<AnyElement> {
        let Self { shown, keys } = self;
        let showing = root.app.lookup.showing();
        // With nothing open it stands under the help.
        let generate = generate(root, cx).filter(|_| showing != Showing::Nothing);
        let fold = |id, words: String, to| {
            Button::quiet(id, words)
                .density(Density::Read)
                .on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
                    root.pages.lookup.expanded_recent = to;
                }))
        };
        if shown.is_empty() {
            return generate.map(|action| kit::button::flush_line([action]).into_any_element());
        }
        let Some(keys) = keys else {
            let open = format!("Recent ({})", shown.len());
            let open = fold("lookup-recent-open", open, Some(showing));
            return Some(
                kit::button::flush_line([open].into_iter().chain(generate)).into_any_element(),
            );
        };
        let titles: Vec<_> = shown.iter().map(|(_, title, _)| title.clone()).collect();
        let index = root.app.lookup.index();
        let rows = shown
            .into_iter()
            .enumerate()
            .map(|(at, (place, title, detail))| {
                let shared = titles.iter().filter(|other| **other == title).count() > 1;
                // The other creature can still be open, or have fallen out of Recent.
                let file = match (&index, place) {
                    (Some(index), Shown::Entry(file)) => index
                        .position(file.id)
                        .is_some_and(|at| index.items[at].creature_file.is_some()),
                    _ => false,
                };
                let detail = (shared || file).then_some(detail);
                let name = match &detail {
                    Some(detail) => format!("{title} · {detail}"),
                    None => title.clone(),
                };
                let line = kit::flex_row()
                    .items_baseline()
                    .gap(XS)
                    .min_w_0()
                    .child(kit::text(Type::Body, colors().text, title).flex_none())
                    .children(detail.map(|detail| kit::secondary_text(detail).truncate()));
                Row::new(("lookup-recent", at), name)
                    .only_words(true)
                    .bind(&keys, at, cx.weak_entity())
                    .height(Density::Read.row())
                    .child(line)
                    .into()
            });
        let rows = rows.collect();
        let heading = if showing == Showing::Nothing {
            kit::group_heading("Recent", 0, true).into_any_element()
        } else {
            let close = fold("lookup-recent-close", "Hide recent".into(), None);
            kit::button::flush_line([close]).into_any_element()
        };
        let list = keys.column("lookup-recent-keys", "Recent", root, rows, window, cx);
        let column = kit::v_flex().pt(S).child(heading).child(list);
        let generate = generate.map(|action| kit::button::flush_line([action]));
        Some(column.children(generate).into_any_element())
    }
}

impl kit::RowIds<SplatRoot> for Results {
    fn id(&self, row: usize) -> Option<SharedString> {
        (row < self.count).then(|| format!("{}-{row}", self.made).into())
    }

    fn row_of(&self, id: &str) -> Option<usize> {
        let (made, row) = id.split_once('-')?;
        let row = row.parse().ok()?;
        (made.parse() == Ok(self.made) && row < self.count).then_some(row)
    }
}

fn result_keys(root: &mut SplatRoot, page: usize, reveal: bool) -> kit::Keys<SplatRoot> {
    let lookup = &mut root.app.lookup;
    let requested = std::mem::take(&mut lookup.here.requested) || reveal;
    let shown = lookup.results();
    let state = &mut root.pages.lookup;
    let replace = state.result_index.replace(shown) != Some(shown) || requested;
    let row = lookup.here.highlight.filter(|&row| row < shown.count);
    let linked = row.is_some() && !lookup.has_found_row();
    let rows = std::rc::Rc::new(shown);
    let keys = kit::Keys::new(
        shown.count,
        page,
        |root: &mut SplatRoot| &mut root.pages.lookup.result_keys,
        move |_| rows.clone(),
        move |root: &mut SplatRoot, row, window, cx| {
            let opened = root.app.lookup.open_result(shown, row);
            if opened {
                super::focus_reader(root, window, cx);
                cx.notify();
            }
            opened
        },
    )
    .opens_as_it_moves(
        lookup.match_count(),
        move |root: &mut SplatRoot, row, _, cx| {
            if root.app.lookup.preview_result(shown, row) {
                cx.notify();
            }
        },
    )
    .commands(move |root, id| match kit::RowIds::row_of(&shown, id) {
        Some(row) if root.app.lookup.results() == shown => result_commands(root, shown, id, row),
        _ => Vec::new(),
    });
    if replace {
        if linked {
            state.result_keys.reset();
            keys.suggest(root, row, requested);
        } else {
            let row = row.map(|row| (row, kit::RowIds::id(&shown, row)));
            state.result_keys.replace_results(row, requested);
        }
    }
    keys
}

/// What the reader offers for the same entry, then the acts on the row.
fn result_commands(
    root: &mut SplatRoot,
    shown: Results,
    id: &str,
    at: usize,
) -> Vec<kit::RowCommand<SplatRoot>> {
    let row = root.app.lookup.result_row(at);
    let mut commands = Vec::new();
    let opens = root.app.lookup.result_opens(at);
    if let Some((label, blocked)) = opens.and_then(|(to, id)| page_of(&root.app, to, id)) {
        let open = move |root: &mut SplatRoot, window: &mut Window, cx: &mut Context<_>| {
            let changed = root.app.lookup.here.highlight != Some(at);
            if root.app.lookup.preview_result(shown, at) {
                if changed {
                    root.pages.lookup.jump.find.leave();
                }
                open_shown(root, window, cx);
            }
        };
        commands.push(kit::RowCommand::menu(label, open).blocked(blocked));
    }
    let entry = row.as_ref().and_then(|row| row.file.clone());
    if let Some(file) = entry
        && let Some(pin) = placement::file_command(root, &file)
    {
        commands.push(pin);
        if let Some((fight, blocked)) = fight_adds(root, &file) {
            let add = fight.addition(file.id);
            let label = match add {
                Some(_) => "Add to fight",
                None => "Add to fight…",
            };
            let join = kit::RowCommand::menu(label, move |root: &mut SplatRoot, _, cx| {
                let lookup = &mut root.app.lookup;
                if let Some(add) = &add {
                    let ask = crate::requests::Ask::AddToFight(*add);
                    lookup.reader.asks.push(ask);
                } else if lookup.open_result(shown, at) {
                    // The form of a person with no stat block is in the reader.
                    lookup.press_fight();
                }
                cx.notify();
            });
            commands.push(join.blocked(blocked));
        }
    }
    let (file, note, event) = row.map_or((None, None, None), |row| (row.file, row.note, row.event));
    let link = if let Some((event, kind)) =
        event.and_then(|id| event_kind(root, &id).map(|kind| (id, kind)))
    {
        let words = timeline::copy_words(false, kind);
        timeline::event_reference(root, &event).map(|link| (words, link))
    } else {
        file.as_ref().and_then(|file| {
            let index = root.app.lookup.index()?;
            let context = splat_note_editor::LinkContext::Prose;
            let link = crate::gui::links::written_entry_link(&index, file, context).ok()?;
            Some(("Copy link", link.text().to_owned()))
        })
    };
    let key = SharedString::from(id.to_owned());
    commands.push(match link {
        None => kit::RowCommand::unavailable_link(),
        Some((label, link)) => kit::RowCommand::keyed(
            kit::RowAction::CopyLink,
            label,
            move |root: &mut SplatRoot, window, cx| {
                let keys = &mut root.pages.lookup.result_keys;
                keys.copy_link(key.clone(), link.clone(), window, cx);
            },
        ),
    });
    if let Some(note) = file.as_ref().or(note.as_ref())
        && let Some(add) = canvas::Add::of_entry(root, note)
    {
        let destination = add.destination().to_owned();
        let press = move |root: &mut SplatRoot, window: &mut Window, cx: &mut Context<_>| {
            add.press(root, window, cx);
            cx.notify();
        };
        commands.push(kit::RowCommand::menu("Add to canvas", press).detail(destination));
    }
    let Some(file) = file else { return commands };
    let id = file.id;
    let from = add_to::From::Lookup;
    let label = |words: &str| add_to::menu_label(root, from, id, words);
    let offered = root.app.lookup.index().is_some_and(|index| {
        index
            .at_entry_file(&file)
            .ok()
            .is_some_and(|at| add_to::offered(root, &index, at))
    });
    if let Some((roster, destination)) = add_target(root, &file) {
        let words = label(&format!("Add to {}", destination.1));
        let add = kit::RowCommand::menu(words, move |root: &mut SplatRoot, _, cx| {
            if add_target(root, &file).as_ref() == Some(&(roster, destination.clone())) {
                add_to::drop_entry(root, roster, &file);
                cx.notify();
            }
        });
        commands.push(add.blocked(add_to::miscounted(root, from, id)));
    } else if offered && let Some((_, name)) = root.app.encounters.library_destination() {
        let add = kit::RowCommand::menu(
            label(&format!("Add to {name}")),
            move |root: &mut SplatRoot, _, cx| {
                add_to::press(root, id, from, cx);
            },
        );
        commands.push(add.blocked(add_to::direct_blocked(root, from, id)));
    }
    if offered {
        let ask =
            kit::RowCommand::menu(label(add_to::LABEL), move |root: &mut SplatRoot, _, cx| {
                add_to::ask(root, id, from, cx);
            });
        commands.push(ask.blocked(add_to::blocked(root, from, id)));
    }
    commands
}

/// What the reader adds to the open fight for the same entry, and why it waits.
fn fight_adds(
    root: &SplatRoot,
    file: &kit::drag::Entry,
) -> Option<(crate::world::StartFight, Option<String>)> {
    root.app.campaigns.active_id()?;
    let run = root.app.encounters.run()?;
    let index = root.app.lookup.index()?;
    let item = &index.items[index.at_entry_file(file).ok()?];
    let fight = root.app.lookup.reader.title_facts(item, &index).fight?;
    let creature = fight.creature.map(|id| index.one_file(id)).transpose();
    let blocked = match creature {
        Err(why) => Some(why),
        Ok(at) => at.and_then(|at| run.add_to_fight_reason(&index.items[at].entry)),
    };
    Some((fight, blocked))
}

fn event_kind(root: &SplatRoot, id: &str) -> Option<crate::timeline::Kind> {
    let book = &root.app.timeline;
    Some(book.events()[book.position(id)?].kind)
}

fn add_target(root: &SplatRoot, file: &kit::drag::Entry) -> Option<(Roster, (uuid::Uuid, String))> {
    let encounters = &root.app.encounters;
    let roster = match root.app.page {
        crate::Page::Encounters if encounters.editor_open() && encounters.builder_open() => {
            Roster::Encounter
        }
        crate::Page::Encounters if encounters.editor_open() => Roster::Group,
        _ => return None,
    };
    encounters.drop_adds(roster, file).ok()?;
    Some((roster, encounters.library_destination()?))
}

fn creation(
    root: &SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let lookup = &root.app.lookup;
    let name = lookup.new_name().filter(|_| !lookup.search_pending())?;
    let index = lookup.index()?;
    let actions = [
        ("lookup-new-0", "New NPC", WorldType::NPC),
        ("lookup-new-1", "New location", WorldType::LOCATION),
    ]
    .map(|(id, word, kind)| {
        let full = format!("{word} “{name}”");
        Button::quiet(id, word)
            .name(full)
            .density(Density::Read)
            .on_click(kit::clicked(cx, move |root: &mut SplatRoot| {
                let app = &mut root.app;
                app.lookup.create_named(&kind, &mut app.world_page.files);
            }))
    });
    let types = kit::world_type::menu_for(
        "lookup-create-type",
        kit::world_type::Action::Create {
            index: &index,
            name: &name,
            plain: true,
        },
        window,
        cx,
        move |root, kind, _, _| {
            let app = &mut root.app;
            app.lookup.create_named(&kind, &mut app.world_page.files);
            match &app.lookup.here.create_error {
                Some(crate::world::CreateError::Other(why)) => {
                    kit::Answer::Refused(why.clone().into())
                }
                Some(crate::world::CreateError::Template(..)) => kit::Answer::Deferred,
                None => kit::Answer::Took,
            }
        },
    );
    let place = reader::creation_place(
        "lookup-new-place",
        lookup.here.place.as_ref(),
        &index,
        cx,
        |root, place| {
            root.app.lookup.here.place = place;
            root.app.lookup.here.create_error = None;
        },
    );
    let row = kit::wrapping_row()
        .gap(S)
        .child(kit::button::flush_line(actions))
        .child(types);
    let row = kit::v_flex().gap(XS).children(place).child(row);
    let line = |words| kit::text::one_line(Type::Body, colors().text, words);
    let words = match lookup.match_count() {
        0 => format!("Create “{name}”"),
        _ => format!("No note named “{name}”"),
    };
    let column = kit::v_flex().min_w_0().child(line(words)).child(row);
    Some(column.into_any_element())
}

fn card(
    root: &SplatRoot,
    (shortcut, focus_name): (bool, bool),
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let lookup = &root.app.lookup;
    let (Some(held), Some(index)) = (lookup.generated_card(), lookup.index()) else {
        return div().into_any_element();
    };
    let name_error = lookup
        .here
        .create_error
        .as_ref()
        .map(crate::world::CreateError::message);
    let destination = match name_error.filter(|error| crate::world::entry_name_error(error)) {
        Some(reason) => Err(reason.to_owned()),
        None => crate::world::npc_destination(&index, &held.npc.name),
    };
    let place = reader::creation_place(
        "lookup-generated-place",
        held.place.as_deref(),
        &index,
        cx,
        |root, place| {
            let place = place.map(std::sync::Arc::new);
            root.app.lookup.edit_generated(|card| card.place = place);
        },
    );
    let save = |root: &mut SplatRoot| {
        let app = &mut root.app;
        app.lookup.save_generated(&mut app.world_page.files);
    };
    let parts = kit::npc_card::npc_parts(
        (
            "lookup-npc-name".into(),
            "lookup-npc-reroll".into(),
            focus_name,
        ),
        &held.npc,
        &destination,
        kit::on_edit(cx, |root, words: &str| {
            root.app
                .lookup
                .edit_generated(|card| card.npc.rename(words))
        }),
        crate::gui::pages::world::on_key(cx, move |root, _, _, _, _| save(root)),
        |at| {
            Box::new(kit::on_edit(cx, move |root, words: &str| {
                let edit = |card: &mut GeneratedCard| card.npc.edit_attribute(at, words);
                root.app.lookup.edit_generated(edit);
            }))
        },
        |part| {
            Box::new(kit::clicked(cx, move |root| {
                root.app.lookup.reroll_generated(Reroll::Part(part));
            }))
        },
    );
    let sources = kit::npc_card::sources(
        ("lookup-card-source", "lookup-card-problem"),
        &held.sources,
        &held.problems,
        cx,
        open_note,
    );
    let names = sources.is_empty().then(|| {
        Link::new("lookup-own-names", crate::lookup::USE_OWN_NAMES)
            .small()
            .on_click(kit::clicked(cx, |root| {
                root.app.show_generated();
            }))
            .into_any_element()
    });
    let hint = crate::world::template_hint(&index, &WorldType::NPC);
    let column = kit::v_flex()
        .gap(XS)
        .child(kit::rule())
        .child(kit::group_heading("Generated NPC", 0, false))
        .children(place)
        .children(hint.map(kit::secondary_text))
        .children(parts)
        .children(sources);
    let ids = [
        "lookup-save-npc",
        "lookup-reroll",
        "lookup-discard-npc",
        "lookup-undo-reroll",
    ];
    let undo = lookup.npc.as_ref().is_some_and(|card| card.can_undo());
    let actions = kit::npc_card::actions(
        ids.map(Into::into),
        &destination,
        kit::npc_card::SaveKey::on_card(shortcut),
        kit::clicked(cx, save),
        kit::clicked(cx, |root| root.app.lookup.reroll_generated(Reroll::All)),
        kit::clicked(cx, |root| root.app.lookup.discard_generated()),
        undo.then(|| kit::clicked(cx, |root| root.app.lookup.undo_reroll_generated())),
    )
    .min_h(Density::Read.control() * 2.0 + S);
    kit::v_flex()
        .size_full()
        .gap(S)
        .child(kit::scroll::scroll_column("lookup-generated-details", column.pr(S)).fit())
        .child(kit::npc_card::controls(&destination, actions, names))
        .into_any_element()
}

/// A session note or a Timeline event, with the lines that hold the search's words.
fn written(root: &mut SplatRoot, at: usize, query: &str, cx: &Context<SplatRoot>) -> AnyElement {
    let jump = std::mem::take(&mut root.app.lookup.here.jump_written);
    let Some(note) = root.app.lookup.written_at(at) else {
        return div().into_any_element();
    };
    let session = matches!(note.place, WrittenIn::Session(_));
    let file = match note.place {
        WrittenIn::Session(id) => root.app.sessions.gv_note_of(id).map(|note| &*note.path),
        WrittenIn::Event(_) => root.app.timeline.path(),
    };
    let document = file
        .zip(root.app.lookup.campaign())
        .map(|(file, campaign)| NoteFile::session(&campaign.path, file));
    let copy = match &note.place {
        WrittenIn::Session(_) => None,
        WrittenIn::Event(id) => event_kind(root, id).map(|kind| {
            let owner = id.clone();
            let name = timeline::copy_words(false, kind);
            let label = timeline::copy_words(timeline::copied(root, id), kind);
            let copy = Button::quiet("lookup-copy-event", label);
            kit::button::flush_line([copy
                .density(Density::Read)
                .name(name)
                .reserve_label(name)
                .on_click(cx.listener(move |root, _, window, cx| {
                    timeline::copy_event(root, &owner, window, cx);
                }))])
        }),
    };
    let find = root.pages.lookup.jump.find.clone();
    let view = super::WrittenView::of(&mut root.pages.lookup, &root.app.lookup, note, query);
    if let Some(document) = document.as_ref().filter(|_| jump) {
        let first = view.first.clone();
        view.excerpt = first
            .map(|range| kit::markdown::Excerpt::new(document.id(), range, &view.scroll).kept());
    }
    let owner = gpui::ElementId::Name(format!("lookup-written-{:?}", note.place).into());
    let mut column = kit::v_flex()
        .relative()
        .child(kit::markdown::select::entry(owner, None))
        .gap(XS)
        .child(kit::secondary_text(note.detail.clone()))
        .children(copy)
        .child(kit::gap(L));
    if view.long && !view.lines.is_empty() {
        column = column.child(kit::text::group_label("Found here", 0));
        for (number, (line, word, occurrence)) in view.lines.iter().enumerate() {
            let (find, word, occurrence) = (find.clone(), word.clone(), *occurrence);
            column = column.child(
                Link::object(("lookup-found", number), line.clone(), None)
                    .wrap()
                    .on_click(move |_, window, cx| find.excerpt(&word, occurrence, window, cx)),
            );
        }
        column = column.child(kit::rule());
    }
    let name = crate::gui::pages::reader::entry::name_line(&note.title, None);
    let text = SharedString::from(note.text.clone());
    let text = kit::markdown::Markdown::new(("lookup-written-text", at), text)
        .document(document)
        .find(&find)
        .jump_in(&view.scroll)
        .excerpt(view.excerpt.as_ref())
        .when(session, |reader| reader.read_note())
        .compact();
    let column = column.child(text).pr(S).child(kit::markdown::select::end());
    kit::Pane::new(("lookup-written", at))
        .scroll_ruled(&view.scroll)
        .find_in_header(&find, note.title.clone())
        .header(name)
        .child(column)
        .into_any_element()
}
