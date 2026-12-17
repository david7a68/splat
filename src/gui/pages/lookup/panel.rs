//! Lookup's panel: its title line
//! with Back, the open action and Close; the search field; the result list; New NPC, New location
//! and Generate NPC; the held NPC's card; then what the reader shows. The DM screen's Lookup tile
//! draws the same view ([`view`]) under the tile's own title line, which holds Back and the open
//! action, with no Close.
use crate::gui::kit::{self, Button, IconButton, Link, Message, Row, TextField, Tone};
use crate::gui::pages::{filters, timeline};
use crate::gui::theme::{Density, L, M, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons};
use crate::history::Step;
use crate::lookup::panel_view::{Showing, search_hint};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    Window, div, prelude::*,
};
use splat_content_ui::npc_generator::Reroll;

/// A result row's height (`RESULT_ROW`): its title line and its quiet match line.
const RESULT_ROW: gpui::Pixels = gpui::px(40.0);

const GENERATED: &str = "LookupGeneratedNpc";

/// The same keyboard context controls the shortcut and the hint on the card.
pub(crate) fn generated_focused(window: &Window) -> bool {
    window
        .context_stack()
        .iter()
        .any(|context| context.contains(GENERATED))
}

/// Where Lookup's view is drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Host {
    /// The side panel: its own title line with Back, the open action and Close, and `M` sides.
    Panel,
    /// The DM screen's Lookup tile, under the tile's title line. `open_line`: the title line
    /// did not hold the open action, so it stands on a line of its own above the entry.
    Tile { open_line: bool, rows: usize },
}

impl Host {
    /// Leave at least half a short tile for the controls and the reader.
    /// Start with the selected row. Show all expands the scrollable list.
    pub(crate) fn tile_rows(lookup: &crate::lookup::Lookup, height: gpui::Pixels) -> usize {
        let full = crate::lookup::Lookup::rows_listed();
        let room = (f32::from(height) / f32::from(RESULT_ROW * 2.0)) as usize;
        if room < full && lookup.highlighted().is_some() && !lookup.all_results() {
            1
        } else {
            room.clamp(1, full)
        }
    }
}

/// Panel and tile reserve both arrows so a history step never displaces Open.
pub(crate) fn history_button(
    step: Step,
    tile: bool,
    owns_keys: bool,
    available: bool,
) -> IconButton {
    let (id, name, key) = match step {
        Step::Back => (
            if tile {
                "lookup-tile-back"
            } else {
                "lookup-back"
            },
            "Back in Lookup",
            "Alt+Left",
        ),
        Step::Forward => (
            if tile {
                "lookup-tile-forward"
            } else {
                "lookup-forward"
            },
            "Forward in Lookup",
            "Alt+Right",
        ),
    };
    IconButton::history(id, step, name)
        .blocked((!available).then_some(match step {
            Step::Back => "No earlier entry in Lookup.",
            Step::Forward => "No later entry in Lookup.",
        }))
        .hint(if owns_keys {
            format!("{name} ({key})")
        } else {
            name.to_owned()
        })
}

/// Lookup's view in `host`, `width` wide inside its sides.
pub(crate) fn view(
    root: &mut SplatRoot,
    host: Host,
    width: gpui::Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let owns_back = super::has_keyboard(root, window, cx);
    let lookup = &mut root.app.lookup;
    let query = lookup.refresh_matches();
    // Opening the side panel can coincide with a grid dialog. Let the dialog
    // keep the keys until it closes, then take the pending request.
    let focus =
        if root.app.page == crate::Page::Screen && root.pages.screen.mode.last().form().is_some() {
            crate::lookup::SearchFocus::Keep
        } else {
            lookup.take_focus_search()
        };
    if focus == crate::lookup::SearchFocus::Reader && owns_back {
        super::focus_reader(root, window, cx);
    }
    let lookup = &root.app.lookup;
    let session = root.app.page == crate::Page::Sessions;
    let open_line = match host {
        Host::Tile { open_line, .. } => open_line,
        Host::Panel => lookup.open_action_label().is_some_and(|words| {
            let buttons = if session { 4.0 } else { 3.0 };
            let reserved = kit::measure::width(window, Type::Heading, "Lookup")
                + (Density::Read.control() + XS) * buttons
                + L
                + XS;
            open_action_width(window, words) + reserved > width
        }),
    };
    let open = (host == Host::Panel && !open_line)
        .then(|| open_action(lookup, false, cx))
        .flatten();
    let history = [Step::Back, Step::Forward].into_iter().map(|step| {
        history_button(step, false, owns_back, lookup.can_step(step)).on_click(
            cx.listener(move |root, _, window, cx| super::press_step(root, step, window, cx)),
        )
    });
    let title = kit::h_flex()
        .gap(XS)
        .min_h(Density::Read.control())
        .child(kit::text(Type::Heading, c.text, "Lookup"))
        .children(history)
        .child(div().flex_1())
        .children(open)
        .children(session.then(|| {
            let keep = root.pages.lookup.keep_open;
            IconButton::new("lookup-keep", icons::KEEP_OPEN, "Keep Lookup open")
                .toggled(keep)
                .hint(if keep {
                    "Close Lookup when you change sections"
                } else {
                    "Keep Lookup open while you change sections"
                })
                .on_click(kit::clicked(cx, |root| {
                    root.pages.lookup.keep_open = !root.pages.lookup.keep_open
                }))
        }))
        .child(
            IconButton::new("lookup-close", icons::CLOSE, "Close Lookup").on_click(kit::clicked(
                cx,
                |root| {
                    root.app.lookup.close();
                },
            )),
        );
    // Lookup opens on its last words, selected, so typing replaces them
    // (`design::focus_and_select`). Emptying the field from the keyboard keeps what the reader
    // shows and the held NPC; only Clear empties the reader too.
    let has_words = !lookup.query().is_empty();
    let has_entry = matches!(lookup.showing(), Showing::Entry(_) | Showing::Written(_));
    let query_words = lookup.query().to_owned();
    let page = match host {
        Host::Panel => crate::lookup::Lookup::rows_listed(),
        Host::Tile { rows, .. } => rows,
    };
    let keys = result_keys(root, page, focus);
    let column = kit::v_flex().size_full().gap(XS).bg(c.page);
    let mut column = match host {
        Host::Panel => column.p(M).child(title),
        Host::Tile { .. } => column,
    };
    // The query follows Lookup between the panel and the tile. Keyboard
    // focus belongs to the field in just one of those views.
    let filter_host = match host {
        Host::Panel => filters::Host::Lookup,
        Host::Tile { .. } => filters::Host::Tile,
    };
    let field = TextField::search_for(
        filter_host.id("search"),
        query_words,
        crate::lookup::SEARCH_NAME,
        search_hint(f32::from(width)),
        cx,
        |root, words| root.app.lookup.set_query(words),
    )
    .focus_selected(focus == crate::lookup::SearchFocus::Selected)
    .clear_with(
        "lookup-search-clear",
        has_entry,
        super::super::settings::act(cx, |root, _, cx| {
            root.app.lookup.clear_search();
            cx.notify();
        }),
    )
    .on_enter(super::super::settings::act(cx, |root, window, cx| {
        if root.app.lookup.accept_search() {
            super::focus_reader(root, window, cx);
        }
        cx.notify();
    }));
    let lookup = &root.app.lookup;
    // Keep the reader still. Find temporarily takes the search row, without
    // changing the query, selection or results. A new Lookup request takes it back.
    let find = &root.pages.lookup.jump.find;
    if find.is_open()
        && (focus != crate::lookup::SearchFocus::Keep
            || !matches!(lookup.showing(), Showing::Entry(_) | Showing::Written(_)))
    {
        find.leave();
    }
    column = if find.is_open() {
        let placeholder = if matches!(lookup.showing(), Showing::Written(_)) {
            "Find in note"
        } else {
            "Find in entry"
        };
        column.child(
            kit::FindBar::new("lookup-find", find)
                .in_header()
                .placeholder(placeholder),
        )
    } else {
        let single = lookup.offers_results() && lookup.match_count() == 1;
        let search = filters::search(
            filter_host,
            field,
            lookup.results_shown().then_some(&keys),
            if single {
                width - IconButton::SIZE - XS
            } else {
                width
            },
            window,
            cx,
        );
        if single {
            // Leave the sole row reachable for dragging, Copy link and Add to roster.
            column.child(
                kit::h_flex()
                    .items_start()
                    .gap(XS)
                    .child(div().flex_1().min_w_0().child(search))
                    .child(
                        IconButton::new("lookup-show-results", icons::DOWN, "Show the results")
                            .hint("Show the result and its actions")
                            .on_click(kit::clicked(cx, |root| root.app.lookup.open_results())),
                    ),
            )
        } else {
            column.child(search)
        }
    };
    // A failed read says why and offers Retry, over the content read before it if there is any.
    if let Some(error) = lookup.error() {
        column = column.child(
            Message::new(
                Tone::Error,
                format!("Lookup could not read the content: {error}"),
            )
            .action(Button::secondary("lookup-retry", "Try again").on_click(
                kit::clicked(cx, |root| {
                    root.app.lookup.retry_load();
                }),
            )),
        );
    }
    if lookup.index().is_none() {
        if lookup.reading() {
            column = column.child(
                kit::h_flex()
                    .gap(S)
                    .child(kit::icon(icons::BUSY, Type::Body, c.connection.busy))
                    .child(kit::text(Type::Body, c.muted, "Reading content…")),
            );
        }
        return column.into_any_element();
    }
    if let Some((count, _)) = lookup.broken() {
        column = column.child(
            kit::wrapping_row()
                .gap(S)
                .child(kit::status(&kit::Status::new(
                    icons::ERROR,
                    format!(
                        "{} cannot be read",
                        crate::design::count(count, "note", "notes")
                    ),
                    c.result.error,
                )))
                .child(
                    Link::new("lookup-broken-show", "Show").on_click(kit::clicked(cx, |root| {
                        root.app.lookup.show_broken();
                    })),
                ),
        );
    }
    if let Some(error) = lookup.create_error()
        && !(lookup.generated_on_screen() && crate::world::entry_name_error(error))
    {
        column = column.child(Message::new(Tone::Error, error.to_owned()));
    }
    // The NPC that Discard let go, with its Undo, until the next roll or campaign change.
    if let Some(name) = lookup.discarded_name() {
        let step =
            crate::design::outcome::UndoStep::of(crate::design::outcome::Verb::Discard, name);
        let press = cx.listener(|root: &mut SplatRoot, _: &(), _, cx| {
            root.app.lookup.undo_discard_generated();
            cx.notify();
        });
        column = column.child(
            Message::new(
                Tone::Info,
                crate::design::outcome::discarded_draft(name).to_string(),
            )
            .action(kit::Undo::new(
                &root.pages.lookup.undo_scope(),
                None,
                Button::quiet("lookup-undo-discard-npc", step.label()).density(Density::Read),
                move |window, cx| press(&(), window, cx),
            )),
        );
    }
    if lookup.offers_results() && lookup.match_count() > 1 {
        column = column.child(kit::button::flush_line([Button::quiet(
            "lookup-show-results",
            format!(
                "Show {}",
                crate::design::count(lookup.match_count(), "result", "results")
            ),
        )
        .name("Show the results")
        .density(Density::Read)
        .on_click(kit::clicked(cx, move |root| {
            root.app.lookup.open_results();
            if page == 1 {
                root.app.lookup.show_all_results();
            }
        }))]));
    }
    if lookup.search_pending() {
        column = column.child(kit::searching());
    } else if lookup.results_shown() {
        column = column.child(results(root, width, &keys, page, cx));
    } else if has_entry
        && lookup.highlighted().is_none()
        && crate::lookup::filters::Query::parse(lookup.query()).filtered()
    {
        // The open note can leave the matches after an edit on the canvas.
        column = column.child(kit::secondary_text("Outside these results"));
    } else if !has_words && !lookup.generated_on_screen() {
        column = column.children(recent(root, window, cx));
    }
    if has_words {
        column = column.children(creation(root, window, cx));
    }
    let lookup = &root.app.lookup;
    if lookup.generated_on_screen() {
        return column
            .child(div().flex_1().min_h_0().key_context(GENERATED).child(card(
                root,
                generated_focused(window),
                cx,
            )))
            .into_any_element();
    }
    column = column.child(kit::rule());
    if open_line && let Some(open) = open_action(&root.app.lookup, true, cx) {
        column = column.child(open);
    }
    if let Some(pins) = super::super::screen::placement::section_pins(root, cx) {
        column = column.child(pins);
    }
    let lookup = &root.app.lookup;
    if let Some(npc) = lookup.generated() {
        column = column.child(kit::npc_card::held_row(
            &npc.name,
            Link::new("lookup-unsaved-show", "Show")
                .on_click(kit::clicked(cx, |root| root.app.lookup.show_card())),
        ));
    }
    let body = match lookup.showing() {
        Showing::Written(at) => written(root, at, &query, cx),
        Showing::Entry(position) => super::entry::render(root, position, width, window, cx),
        Showing::Generated | Showing::Choice | Showing::Nothing => {
            let help = query.is_empty().then(|| {
                kit::help(match host {
                    Host::Panel => format!(
                        "{} {}",
                        crate::lookup::SEARCH_HELP,
                        crate::lookup::PANEL_CLOSES
                    ),
                    Host::Tile { .. } => crate::lookup::SEARCH_HELP.to_owned(),
                })
                .pt(S)
            });
            // A link to several notes (`Showing::Choice`): its choice is the body.
            let choices = root.app.lookup.index().and_then(|index| {
                crate::gui::pages::world::reader::link_choices(
                    root,
                    crate::gui::pages::world::reader::Host::Lookup,
                    &index,
                    cx,
                )
            });
            let help = help.filter(|_| choices.is_none());
            kit::Pane::new("lookup-nothing")
                .flush()
                .children(choices)
                .children(help)
                .messages(super::entry::gone_lines(root, window, cx))
                .into_any_element()
        }
    };
    column
        .child(div().flex_1().min_h_0().child(body))
        .into_any_element()
}

/// The open action (`Open in Library`, `Open in World`) while the entry on show has one: in a
/// title line with its icon and its words; on a line of its own (`own_line`) with its words
/// alone, from the text edge.
pub(crate) fn open_action(
    lookup: &crate::lookup::Lookup,
    own_line: bool,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let words = lookup.open_action_label()?;
    let target = lookup.reader_target()?;
    let action = Button::quiet("lookup-open", words)
        .density(Density::Read)
        .blocked(lookup.open_reason())
        .on_click(kit::clicked(cx, move |root| {
            let state = &root.pages.lookup;
            let excerpt = state.jump.find.current_source().or_else(|| {
                let view = state.written.as_ref()?;
                let found = view.found.get(root.app.lookup.written_revision())?;
                (view.visit.1 == root.app.lookup.passage()).then_some(found.first.as_ref()?.start)
            });
            root.app.lookup.press_open(&target, excerpt);
            if let Some(open) = &mut root.app.lookup.open_in_library
                && let Some(found) = state.jump.find.current_match()
            {
                if let Some(campaign) = root.app.campaigns.active_id()
                    && let Some(bytes) = found.source.clone()
                    && let Some(snapshot) = root
                        .app
                        .world_notes
                        .texts()
                        .snapshot(campaign, open.file.id)
                {
                    open.passage = crate::world::Passage::found(&snapshot.words, bytes);
                }
                open.find = Some(found);
            }
        }));
    Some(if own_line {
        kit::button::flush_line([action]).into_any_element()
    } else {
        action.icon(icons::OPEN_OUT).into_any_element()
    })
}

/// The width of the open action in a title line, with its icon and its words.
pub(crate) fn open_action_width(window: &Window, words: &'static str) -> gpui::Pixels {
    Button::quiet("lookup-open", words)
        .density(Density::Read)
        .icon(icons::OPEN_OUT)
        .width(window)
}

/// The separator between a result row's name and the parts of its detail.
const DETAIL_SEPARATOR: &str = " · ";

/// A result row's detail, shortened by whole parts to fit after the separator; `fits` says whether
/// words fit once the separator leads them. A fault part starts with the warning or error mark. The
/// kind and other parts before the fault go first, from the nearest, then the parts after it. The
/// file, which tells duplicate rows apart, stays whole while the fault shortens to whole words and
/// then to its mark; only then is the file cut. No cut is inside a word, and a cut ends with `…`,
/// never on a separator. With no room for a word, the row shows no detail.
pub(crate) fn fitted_detail(detail: &str, fits: &dyn Fn(&str) -> bool) -> String {
    // The longest whole-word cut of `text` that fits once `around` places it in the row.
    let whole_words = |text: &str, around: &dyn Fn(&str) -> String| {
        let mut words: Vec<&str> = text.split_whitespace().collect();
        while words.pop().is_some() {
            while words.last().is_some_and(|word| *word == "·") {
                words.pop();
            }
            if words.is_empty() {
                break;
            }
            let cut = format!("{}…", words.join(" "));
            if fits(&around(&cut)) {
                return cut;
            }
        }
        String::new()
    };
    if detail.is_empty() || fits(detail) {
        return detail.to_owned();
    }
    let parts: Vec<&str> = detail.split(DETAIL_SEPARATOR).collect();
    let fault = |part: &str| part.starts_with(icons::WARN) || part.starts_with(icons::ERROR);
    let Some(first_fault) = parts.iter().position(|part| fault(part)) else {
        return whole_words(detail, &|cut| cut.to_owned());
    };
    let last_fault = parts
        .iter()
        .rposition(|part| fault(part))
        .unwrap_or(first_fault);
    // The order parts leave in: the nearest before the fault (not the file), then the last.
    let mut order: Vec<usize> = (1..first_fault)
        .rev()
        .filter(|&at| !fault(parts[at]))
        .collect();
    order.extend(
        (last_fault + 1..parts.len())
            .rev()
            .filter(|&at| !fault(parts[at])),
    );
    let mut kept = vec![true; parts.len()];
    for at in order {
        kept[at] = false;
        let shown = parts
            .iter()
            .zip(&kept)
            .filter_map(|(part, keep)| keep.then_some(*part))
            .collect::<Vec<_>>()
            .join(DETAIL_SEPARATOR);
        if fits(&shown) {
            return shown;
        }
    }
    let faults = parts
        .iter()
        .copied()
        .filter(|part| fault(part))
        .collect::<Vec<_>>()
        .join(DETAIL_SEPARATOR);
    // The fault's warning mark is a whole word, and it stays while any detail shows.
    let mark = faults
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_owned();
    let shorten = |faults: &str, around: &dyn Fn(&str) -> String| {
        let cut = whole_words(faults, around);
        if cut == format!("{mark}…") {
            mark.clone()
        } else {
            cut
        }
    };
    if fault(parts[0]) {
        return shorten(&faults, &|cut| cut.to_owned());
    }
    // The file tells two duplicate rows apart, so it stays whole while the fault shortens to
    // whole words. Only when the file and the mark do not fit is the file cut, last.
    let file = parts[0];
    let cut = shorten(&faults, &|cut| format!("{file}{DETAIL_SEPARATOR}{cut}"));
    if !cut.is_empty() {
        return format!("{file}{DETAIL_SEPARATOR}{cut}");
    }
    if fits(&format!("{file}{DETAIL_SEPARATOR}{mark}")) {
        return format!("{file}{DETAIL_SEPARATOR}{mark}");
    }
    let file = whole_words(file, &|cut| format!("{cut}{DETAIL_SEPARATOR}{mark}"));
    if file.is_empty() {
        shorten(&faults, &|cut| cut.to_owned())
    } else {
        format!("{file}{DETAIL_SEPARATOR}{mark}")
    }
}

/// A result row's detail line, its fault marks in their tones (as on a Library row).
fn detail_line(fitted: &str) -> gpui::Div {
    let c = colors();
    let mut line = kit::flex_row().items_baseline().flex_none();
    let mut rest = format!("{DETAIL_SEPARATOR}{fitted}");
    while !rest.is_empty() {
        let next = [
            (icons::WARN, c.result.warning),
            (icons::ERROR, c.result.error),
        ]
        .into_iter()
        .filter_map(|(mark, tone)| rest.find(mark).map(|at| (at, mark, tone)))
        .min_by_key(|(at, _, _)| *at);
        let Some((at, mark, tone)) = next else {
            line = line.child(kit::secondary_text(rest.clone()));
            break;
        };
        if at > 0 {
            line = line.child(kit::secondary_text(rest[..at].to_owned()));
        }
        line = line.child(kit::icon(mark, Type::Small, tone));
        rest = rest[at + mark.len()..].to_owned();
    }
    line
}

/// The result rows, `Nothing found`, and `Show all N`. `width` is the panel's content width.
fn results(
    root: &mut SplatRoot,
    width: gpui::Pixels,
    keys: &kit::Keys<SplatRoot>,
    page: usize,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let lookup = &root.app.lookup;
    let count = lookup.result_count();
    let mut list = kit::v_flex();
    if count == 0 {
        list = list.child(kit::text(
            Type::Body,
            c.muted,
            filters::empty(
                lookup.query(),
                lookup.index().as_deref(),
                "entries or notes",
            ),
        ));
    }
    // The list reserves its focus border even while the search field has the keyboard.
    let room = width
        - crate::gui::theme::Density::Read.control()
        - (S + crate::gui::theme::FOCUS_WIDTH) * 2.0
        - crate::gui::theme::SCROLL_BAR_WIDTH;
    let room_px = f32::from(room).floor() as i32;
    if root.pages.lookup.fitted.0 != room_px {
        root.pages.lookup.fitted = (room_px, std::collections::HashMap::new());
    }
    // Only the rows in view are built, so a list after `Show all` costs what five rows do.
    if count > 0 {
        // The key list draws each row as listed, its height and its press: a press is the
        // list's act, as Enter is (`result_keys`), and Lookup's highlight follows.
        let column = keys.list(
            "lookup_results",
            "Results",
            root,
            RESULT_ROW,
            move |root, at, window, cx| result_row(root, at, room, window, cx),
            cx,
        );
        list = list.child(column);
    }
    let lookup = &root.app.lookup;
    if lookup.more_results() || (page == 1 && count > 1 && !lookup.all_results()) {
        list = list.child(kit::button::flush_line([Button::quiet(
            "lookup-show-all",
            format!("Show all {}", lookup.match_count()),
        )
        .hint("List every match, without more typing")
        .density(Density::Read)
        .on_click(kit::clicked(cx, |root| {
            root.app.lookup.show_all_results();
        }))]));
    }
    list.into_any_element()
}

/// One result row, made when it comes into view: its title, and its detail fitted to `room`
/// (measured once per row's words and room, `State::fitted`).
fn result_row(
    root: &mut SplatRoot,
    at: usize,
    room: gpui::Pixels,
    window: &mut Window,
    _: &mut Context<SplatRoot>,
) -> Option<Row> {
    let c = colors();
    let row = root.app.lookup.result_row(at)?;
    let full = format!("{} · {}", row.title, row.detail);
    let key = (row.title.clone(), row.detail.clone());
    // A drag of an entry's row carries the entry (`kit::drag::Entry`: its folder, file and
    // heading): into a note as its link, into an encounter as a creature. A found note's row
    // does not drag.
    let drag = root.app.lookup.result_file(at).map(|file| {
        let label = add_target(root, &file).map_or_else(
            || row.title.clone(),
            |(_, (_, name))| format!("{} → {name}", row.title),
        );
        (file, kit::drag::Ghost::new(icons::LIBRARY, label))
    });
    let fitted = match root.pages.lookup.fitted.1.get(&key) {
        Some(fitted) => fitted.clone(),
        None => {
            let measured = std::cell::Cell::new(1usize);
            let left = room - kit::text::width(window, Type::Body, &row.title);
            let fitted = fitted_detail(&row.detail, &|words| {
                measured.set(measured.get() + 1);
                let words = format!("{DETAIL_SEPARATOR}{words}");
                kit::text::width(window, Type::Small, &words) <= left
            });
            #[cfg(test)]
            {
                root.pages.lookup.measured += measured.get();
            }
            root.pages.lookup.fitted.1.insert(key, fitted.clone());
            fitted
        }
    };
    Some(
        Row::new(("lookup-result", at), full.clone())
            .selected(row.selected)
            .object(
                row.to.filter(|_| !row.selected),
                &root.pages.lookup.result_keys,
                None,
                window,
            )
            .drags(drag)
            .child(
                kit::v_flex()
                    .min_w_0()
                    .flex_1()
                    .child(
                        kit::flex_row()
                            .items_baseline()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(
                                kit::marked(Type::Body, c.text, row.title.clone(), &row.terms)
                                    .flex_none(),
                            )
                            .when(!fitted.is_empty(), |line| line.child(detail_line(&fitted))),
                    )
                    .children(
                        row.line
                            .map(|line| kit::marked(Type::Small, c.muted, line, &row.terms)),
                    ),
            ),
    )
}

/// With no words in the field: the entries this window opened last (`Lookup::recent`, read from
/// Back's trail), under a `Recent` label, as a key list (`kit::Keys`): Up and Down move, Enter or
/// a press opens one. None when there is none.
fn recent(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let c = colors();
    let recent = root.app.lookup.recent();
    let generate = root.app.lookup.offers_generate().then(|| {
        Button::secondary("lookup-generate", "Generate NPC")
            .icon(icons::DICE)
            .density(Density::Read)
            .on_click(kit::clicked(cx, |root| root.app.lookup.generate()))
    });
    if recent.is_empty() {
        return generate.map(|action| kit::button::flush_line([action]).into_any_element());
    }
    let showing = root.app.lookup.showing();
    if showing != Showing::Nothing && root.pages.lookup.expanded_recent != Some(showing) {
        return Some(
            kit::button::flush_line(
                std::iter::once(
                    Button::quiet("lookup-recent-open", format!("Recent ({})", recent.len()))
                        .density(Density::Read)
                        .on_click(kit::clicked(cx, move |root| {
                            root.pages.lookup.expanded_recent = Some(showing)
                        })),
                )
                .chain(generate),
            )
            .into_any_element(),
        );
    }
    // A few rows (exempt from the scale rules): the index is built with them. A row is known by
    // its place on Back's trail (`Recent`), one per row; two rows can read the same.
    let index = std::rc::Rc::new(kit::RowIndex::new(
        recent
            .iter()
            .map(|row| Some(SharedString::from(format!("{:?}", row.recent)))),
    ));
    let places: std::rc::Rc<Vec<_>> =
        std::rc::Rc::new(recent.iter().map(|row| row.recent.clone()).collect());
    let keys = kit::Keys::new(
        recent.len(),
        recent.len(),
        |root: &mut SplatRoot| &mut root.pages.lookup.recent_keys,
        move |root: &mut SplatRoot, row, window, cx| {
            if let Some(place) = places.get(row) {
                root.pages.lookup.expanded_recent = None;
                root.app.lookup.open_recent(place);
                super::focus_reader(root, window, cx);
                cx.notify();
            }
        },
    )
    .indexed(move |_| std::rc::Rc::clone(&index));
    let mut rows = Vec::new();
    for (at, row) in recent.into_iter().enumerate() {
        // Two rows of one title each say what tells them apart.
        let detail = row.shared.then_some(row.detail);
        let name = match &detail {
            Some(detail) => format!("{} · {detail}", row.title),
            None => row.title.clone(),
        };
        rows.push(
            Row::new(("lookup-recent", at), name)
                .bind(&keys, at, cx.weak_entity())
                .height(Density::Read.row())
                .child(
                    kit::flex_row()
                        .items_baseline()
                        .gap(XS)
                        .min_w_0()
                        .child(kit::text(Type::Body, c.text, row.title).flex_none())
                        .when_some(detail, |line, detail| {
                            line.child(kit::text(Type::Small, c.muted, detail).truncate())
                        }),
                )
                .into_any_element(),
        );
    }
    let list = keys.column("lookup-recent-keys", "Recent", root, rows, window, cx);
    Some(
        kit::v_flex()
            .pt(S)
            .when_else(
                showing == Showing::Nothing,
                |list| list.child(kit::group_heading("Recent", 0, true)),
                |list| {
                    list.child(kit::button::flush_line([Button::quiet(
                        "lookup-recent-close",
                        "Hide recent",
                    )
                    .density(Density::Read)
                    .on_click(kit::clicked(cx, |root| {
                        root.pages.lookup.expanded_recent = None
                    }))]))
                },
            )
            .child(list)
            .children(generate.map(|action| kit::button::flush_line([action])))
            .into_any_element(),
    )
}

/// The row number is an identity only within one immutable search result.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct ResultIds(crate::lookup::panel_view::Results);

impl kit::RowIds for ResultIds {
    fn id(&self, row: usize) -> Option<SharedString> {
        kit::key_list::visit();
        (row < self.0.count).then(|| format!("{}-{row}", self.0.made).into())
    }

    fn row_of(&self, id: &str) -> Option<usize> {
        kit::key_list::visit();
        let (made, row) = id.split_once('-')?;
        let row = row.parse().ok()?;
        (made.parse::<u64>().ok()? == self.0.made && row < self.0.count).then_some(row)
    }
}

/// The result list's keys (`kit::Keys`): Up and Down in the field move over the rows the list
/// shows, and each match opens as they reach it, the list staying open; Enter on the active row
/// reads it and closes the list, as a press does. An entry's row copies its `[[link]]` on Ctrl+C,
/// and its menu (Shift+F10, right-click) lists it.
fn result_keys(
    root: &mut SplatRoot,
    page: usize,
    focus: crate::lookup::SearchFocus,
) -> kit::Keys<SplatRoot> {
    let requested =
        root.app.lookup.take_result_request() || focus == crate::lookup::SearchFocus::Selected;
    let lookup = &root.app.lookup;
    let made = lookup.results();
    let count = made.count;
    let index = ResultIds(made);
    let new = root.pages.lookup.result_index.replace(index) != Some(index);
    // A result id is local to its index. Lookup restores the same address
    // across indexes. Leave a row menu's keyboard choice alone between changes.
    if new || requested {
        root.pages.lookup.result_keys.replace_results(
            lookup.highlighted(),
            Some(&index),
            requested,
        );
    }
    let rows = std::rc::Rc::new(index);
    kit::Keys::new(
        count,
        page,
        |root: &mut SplatRoot| &mut root.pages.lookup.result_keys,
        move |root: &mut SplatRoot, row, window, cx| {
            if made.open(&mut root.app.lookup, row) {
                super::focus_reader(root, window, cx);
                cx.notify();
            }
        },
    )
    .opens_as_it_moves(
        lookup.match_count(),
        move |root: &mut SplatRoot, row, _, cx| {
            if made.preview(&mut root.app.lookup, row) {
                cx.notify();
            }
        },
    )
    .rows(
        move |_| std::rc::Rc::clone(&rows),
        move |root, id| {
            use kit::RowIds as _;
            if root.app.lookup.results() != made {
                return Vec::new();
            }
            index
                .row_of(id)
                .map_or_else(Vec::new, |row| result_commands(root, id, row))
        },
    )
}

/// What a result's row does from its keys and its menu: the one list of its commands.
fn result_commands(root: &mut SplatRoot, id: &str, row: usize) -> Vec<kit::RowCommand<SplatRoot>> {
    // Copy names exactly the file and heading a drag of this result carries.
    let mut commands = Vec::new();
    if let Some(event) = root.app.lookup.result_event(row)
        && let Some((owner, kind)) = event_link(root, event)
    {
        let shown = root.app.lookup.results();
        let key = SharedString::from(id.to_owned());
        return vec![kit::RowCommand::keyed(
            kit::RowAction::CopyLink,
            timeline::copy_label(kind),
            move |root: &mut SplatRoot, window, cx| {
                if shown == root.app.lookup.results()
                    && let Some(link) = timeline::event_reference(root, &owner)
                {
                    root.pages
                        .lookup
                        .result_keys
                        .copy_link(key.clone(), link, window, cx);
                }
            },
        )];
    }
    let Some(file) = root.app.lookup.result_file(row) else {
        return vec![kit::RowCommand::unavailable_link()];
    };
    if let Some(index) = root.app.lookup.index()
        && let Ok(link) = crate::gui::links::written_entry_link(
            &index,
            &file,
            None,
            splat_content_ui::note_editor::LinkContext::Prose,
        )
    {
        let link = link.text().to_owned();
        let shown = root.app.lookup.results();
        let owner = SharedString::from(id.to_owned());
        commands.push(kit::RowCommand::keyed(
            kit::RowAction::CopyLink,
            "Copy link",
            move |root: &mut SplatRoot, window, cx| {
                if shown != root.app.lookup.results() {
                    return;
                }
                root.pages
                    .lookup
                    .result_keys
                    .copy_link(owner.clone(), link.clone(), window, cx);
            },
        ));
    }
    if commands.is_empty() {
        commands.push(kit::RowCommand::unavailable_link());
    }
    // Offer exactly the same file and eligibility rule as dropping the row.
    if let Some((roster, destination)) = add_target(root, &file) {
        commands.push(kit::RowCommand::menu(
            format!("Add to {}", destination.1),
            move |root: &mut SplatRoot, _, cx| {
                if open_roster(root) == Some(roster)
                    && root.app.encounters.drop_destination(roster).as_ref() == Some(&destination)
                {
                    root.app.encounters.add_dropped(roster, &file);
                    cx.notify();
                }
            },
        ));
    }
    commands
}

fn event_link(
    root: &SplatRoot,
    id: &str,
) -> Option<(crate::timeline::OfEvent, crate::timeline::Kind)> {
    let book = &root.app.timeline;
    let event = &book.events()[book.position(id)?];
    Some((book.of_event(id), event.kind))
}

fn add_target(
    root: &SplatRoot,
    file: &kit::drag::Entry,
) -> Option<(
    splat_encounters_ui::encounters::model::Roster,
    (uuid::Uuid, String),
)> {
    let roster = open_roster(root)?;
    let page = &root.app.encounters;
    page.drop_adds(roster, file)?;
    Some((roster, page.drop_destination(roster)?))
}

fn open_roster(root: &SplatRoot) -> Option<splat_encounters_ui::encounters::model::Roster> {
    use splat_encounters_ui::encounters::model::Roster;
    let app = &root.app;
    if app.page == crate::Page::Encounters && app.encounters.builder_open() {
        Some(if app.encounters.editor_open() {
            Roster::Encounter
        } else {
            Roster::Group
        })
    } else if app.page == crate::Page::Sessions && app.encounters.group_open_in_plan() {
        Some(Roster::Group)
    } else {
        None
    }
}

/// Show the name above the creation choices and in each action's accessible name.
fn creation(
    root: &SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let lookup = &root.app.lookup;
    let name = lookup.new_name().filter(|_| !lookup.search_pending())?;
    let mut actions = Vec::new();
    let mut hint = None;
    let hovered = window.use_keyed_state("lookup-new-hover", cx, |_, _| None::<usize>);
    for (at, (word, kind)) in [
        ("New NPC", crate::world::WorldType::NPC),
        ("New location", crate::world::WorldType::LOCATION),
    ]
    .into_iter()
    .enumerate()
    {
        let full = SharedString::from(format!("{word} “{name}”"));
        if *hovered.read(cx) == Some(at) {
            hint = Some(full.clone());
        }
        let mark = div()
            .id(("lookup-new-hover", at))
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .on_hover(
                window.listener_for(&hovered, move |active, over: &bool, _, cx| {
                    if *over || *active == Some(at) {
                        *active = over.then_some(at);
                        cx.notify();
                    }
                }),
            );
        actions.push(
            Button::quiet(("lookup-new", at), word)
                .name(full)
                .mark(mark)
                .density(Density::Read)
                .on_click(kit::clicked(cx, move |root| {
                    root.app
                        .lookup
                        .create_named(&kind, &mut root.app.world_page.creations);
                })),
        );
    }
    let index = lookup.index()?;
    let campaign = root.app.campaigns.active_id();
    let expected = name.clone();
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
            if app.campaigns.active_id() == campaign
                && app.lookup.new_name().as_ref() == Some(&expected)
            {
                app.lookup
                    .create_named(&kind, &mut app.world_page.creations);
                if let Some(reason) = app.lookup.create_error() {
                    return kit::Answer::Refused(reason.to_owned().into());
                }
            }
            kit::Answer::Took
        },
    );
    let expected = name.clone();
    let place = super::super::world::reader::creation_place(
        "lookup-new-place",
        lookup.search_place(),
        &index,
        cx,
        move |root, place| {
            if root.app.campaigns.active_id() == campaign
                && root.app.lookup.new_name().as_ref() == Some(&expected)
            {
                root.app.lookup.set_search_place(place);
            }
        },
    );
    // Anchor the hint to the whole row so it clears all actions, even when they wrap.
    let row = kit::wrapping_row()
        .gap(S)
        .child(kit::button::flush_line(actions))
        .child(types)
        .relative()
        .children(hint.map(|words| kit::tooltip::anchored("lookup-new-hint", words)));
    let row = kit::v_flex().gap(XS).children(place).child(row);
    if lookup.match_count() > 0 {
        return Some(
            kit::QuietSection::new("lookup-create", "Create a new note")
                .child(kit::text::one_line(
                    Type::Body,
                    colors().text,
                    format!("No note named “{name}”"),
                ))
                .child(row)
                .into_any_element(),
        );
    }
    Some(
        kit::v_flex()
            .min_w_0()
            .child(kit::text::one_line(
                Type::Body,
                colors().text,
                format!("Create “{name}”"),
            ))
            .child(row)
            .into_any_element(),
    )
}

/// The held NPC's card (`generator_card`, Lookup's form: a link to use your own names).
fn card(root: &SplatRoot, shortcut: bool, cx: &mut Context<SplatRoot>) -> AnyElement {
    let lookup = &root.app.lookup;
    let Some(npc) = lookup.generated() else {
        return div().into_any_element();
    };
    let (sources, problems) = lookup.generator_facts();
    let destination = match lookup
        .create_error()
        .filter(|error| crate::world::entry_name_error(error))
    {
        Some(reason) => Err(reason.to_owned()),
        None => crate::world::npc_destination(lookup.index().as_deref(), &npc.name),
    };
    let place = lookup.index().and_then(|index| {
        super::super::world::reader::creation_place(
            "lookup-generated-place",
            lookup.generated_place(),
            &index,
            cx,
            |root, place| root.app.lookup.set_generated_place(place),
        )
    });
    let mut column = kit::v_flex()
        .gap(XS)
        .child(kit::rule())
        .child(kit::group_heading("Generated NPC", 0, false))
        .children(place)
        .children(
            lookup
                .index()
                .and_then(|index| {
                    crate::world::template_hint(&index, &crate::world::WorldType::NPC)
                })
                .map(kit::secondary_text),
        )
        .children(crate::gui::kit::npc_card::npc_parts(
            ("lookup-npc-name".into(), "lookup-npc-reroll".into()),
            npc,
            &destination,
            kit::on_edit(cx, |root, words: &str| {
                root.app.lookup.set_generated_name(words);
            }),
            crate::gui::pages::world::on_key(cx, |root, _, _, _, _| {
                root.app
                    .lookup
                    .save_generated(&mut root.app.world_page.creations);
            }),
            |at| {
                Box::new(kit::on_edit(cx, move |root, words: &str| {
                    root.app.lookup.set_generated_attribute(at, words);
                }))
            },
            |part| {
                Box::new(kit::clicked(cx, move |root| {
                    root.app.lookup.reroll_generated(Reroll::Part(part));
                }))
            },
        ));
    let sources = kit::npc_card::sources(
        ("lookup-card-source", "lookup-card-problem"),
        sources,
        problems,
        cx,
        crate::gui::pages::world::panes::open_note,
    );
    let names = sources.is_empty().then(|| {
        Link::new("lookup-own-names", crate::lookup::USE_OWN_NAMES)
            .small()
            .on_click(kit::clicked(cx, |root| {
                root.app.lookup.generated_to_world();
            }))
            .into_any_element()
    });
    column = column.children(sources);
    let actions = kit::npc_card::actions(
        [
            "lookup-save-npc",
            "lookup-reroll",
            "lookup-discard-npc",
            "lookup-undo-reroll",
        ]
        .map(Into::into),
        &destination,
        shortcut,
        kit::clicked(cx, |root| {
            root.app
                .lookup
                .save_generated(&mut root.app.world_page.creations)
        }),
        kit::clicked(cx, |root| root.app.lookup.reroll_generated(Reroll::All)),
        kit::clicked(cx, |root| root.app.lookup.discard_generated()),
        lookup
            .can_undo_reroll()
            .then(|| kit::clicked(cx, |root| root.app.lookup.undo_reroll_generated())),
    );
    // Leave room for the wrapped Undo below Discard. Keep the path with the pinned
    // buttons while table sources and fields scroll in the remaining space.
    kit::v_flex()
        .size_full()
        .gap(S)
        .child(kit::scroll::scroll_column("lookup-generated-details", column.pr(S)).fit())
        .child(kit::npc_card::controls(
            &destination,
            actions.min_h(Density::Read.control() * 2.0 + S),
            names,
        ))
        .into_any_element()
}

/// A found note or event (`written_reader`): its title, where it lives with its open action,
/// the lines that have the words, then its words. Its scroll and its found lines are kept by the
/// note (`State::written_view`), so the note keeps its place across a change of host.
fn written(
    root: &mut SplatRoot,
    at: usize,
    query: &str,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let jump = root.app.lookup.take_written_jump(at);
    let Some(note) = root.app.lookup.written_at(at) else {
        return div().into_any_element();
    };
    let copy = match &note.place {
        crate::lookup::WrittenIn::Event(id) => event_link(root, id).map(|(owner, kind)| {
            let name = timeline::copy_label(kind);
            let label = if timeline::copied(root, id) {
                timeline::copy_done(kind)
            } else {
                name
            };
            kit::button::flush_line([Button::quiet("lookup-copy-event", label)
                .density(Density::Read)
                .name(name)
                .reserve_label(name)
                .on_click(cx.listener(move |root, _, window, cx| {
                    timeline::copy_event(root, &owner, window, cx);
                }))])
        }),
        crate::lookup::WrittenIn::Session(_) => None,
    };
    let pages = &mut root.pages;
    let find = pages.lookup.jump.find.clone();
    let document = match note.place {
        crate::lookup::WrittenIn::Session(id) => {
            root.app.sessions.gv_note_of(id).and_then(|note| {
                let campaign = root.app.lookup.campaign()?;
                let path = crate::world::indexed_path(&campaign.path, &note.path);
                Some(crate::lookup::NoteFile::new(
                    crate::world::note_id(&path),
                    &path,
                ))
            })
        }
        crate::lookup::WrittenIn::Event(_) => None,
    };
    let (scroll, excerpt, found) = pages.lookup.written_view(
        note,
        root.app.lookup.written_revision(),
        query,
        root.app.lookup.passage(),
        document
            .as_ref()
            .filter(|_| jump)
            .map(crate::lookup::NoteFile::id),
    );
    let owner = gpui::ElementId::Name(format!("lookup-written-{:?}", note.place).into());
    let mut column = kit::v_flex()
        .relative()
        .child(kit::markdown::select::entry(owner, None))
        .gap(XS)
        .child(kit::text(Type::Display, c.text, note.title.clone()))
        .child(kit::secondary_text(note.detail.clone()))
        .children(copy)
        .child(kit::gap(L));
    if !found.lines.is_empty() && found.long {
        column = column.child(kit::text::group_label("Found here", 0));
        for (number, (line, word, occurrence)) in found.lines.iter().enumerate() {
            let (find, word, occurrence) = (find.clone(), word.clone(), *occurrence);
            column = column.child(
                Link::new(("lookup-found", number), line.clone())
                    .wrap()
                    .on_click(move |_, window, cx| find.excerpt(&word, occurrence, window, cx)),
            );
        }
        column = column.child(kit::rule());
    }
    // The note's words, shared: the same string on each frame until the notes are read again.
    let text = SharedString::from(note.text.clone());
    column = column.child(
        kit::markdown::Markdown::new(("lookup-written-text", at), text)
            .document(document)
            .find(&find)
            .jump_in(scroll)
            .excerpt(excerpt)
            .when(
                matches!(note.place, crate::lookup::WrittenIn::Session(_)),
                |reader| reader.read_note(),
            )
            .compact(),
    );
    kit::Pane::new(("lookup-written", at))
        .flush()
        .scroll_ruled(scroll)
        .find_in_header(&find)
        .child(column.pr(S).child(kit::markdown::select::end()))
        .into_any_element()
}
