//! Lookup's panel: its title line
//! with Back, the open action and Close; the search field; the result list; New NPC, New location
//! and Generate NPC; the held NPC's card; then what the reader shows. The DM screen's Lookup tile
//! draws the same view ([`view`]) under the tile's own title line, which holds Back and the open
//! action, with no Close.
use crate::gui::kit::{self, Button, IconButton, Link, Message, Row, TextField, Tone};
use crate::gui::theme::{Density, L, M, PANEL_MIN_WIDTH, S, Type, XS, colors};
use crate::gui::{SplatRoot, icons};
use crate::lookup::panel_view::{Showing, search_hint};
use gpui::{
    AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, Window, div, prelude::*,
};

/// A result row's height (`RESULT_ROW`): its title line and its quiet match line.
const RESULT_ROW: gpui::Pixels = gpui::px(40.0);

/// Where Lookup's view is drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Host {
    /// The side panel: its own title line with Back, the open action and Close, and `M` sides.
    Panel,
    /// The DM screen's Lookup tile, under the tile's title line. `open_line`: the title line
    /// did not hold the open action, so it stands on a line of its own above the entry.
    Tile { open_line: bool },
}

pub(super) fn render(
    root: &mut SplatRoot,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    // The search field's room: the panel's width less its sides.
    let width = root.side_width(window, cx).unwrap_or(PANEL_MIN_WIDTH) - M * 2.0;
    view(root, Host::Panel, width, window, cx)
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
    let lookup = &mut root.app.lookup;
    let query = lookup.refresh_matches();
    let focus = lookup.take_focus_search();
    // The title line: Lookup, Back while there is somewhere to go back to, the open action
    // with its words, and Close.
    // The icon buttons' density, so the title line keeps one height with or without Back, and
    // the search field below never moves.
    let back = lookup.can_go_back().then(|| {
        Button::quiet("lookup-back", "Back")
            .icon(icons::HISTORY_BACK)
            .key("Alt+Left")
            .density(Density::Read)
            .on_click(cx.listener(|root, _, _, cx| {
                root.app.lookup.go(crate::history::Step::Back);
                cx.notify();
            }))
    });
    let open = (host == Host::Panel)
        .then(|| open_action(lookup, false, cx))
        .flatten();
    let title = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(XS)
        .min_h(Density::Read.control())
        .child(kit::text(Type::Heading, c.text, "Lookup"))
        .children(back)
        .child(div().flex_1())
        .children(open)
        .child(
            IconButton::new("lookup-close", icons::CLOSE, "Close Lookup").on_click(cx.listener(
                |root, _, _, cx| {
                    root.app.lookup.close();
                    cx.notify();
                },
            )),
        );
    // Lookup opens on its last words, selected, so typing replaces them
    // (`design::focus_and_select`). Emptying the field from the keyboard keeps what the reader
    // shows and the held NPC; only Clear empties the reader too.
    let has_words = !lookup.query().is_empty();
    let query_words = lookup.query().to_owned();
    let keys = result_keys(root);
    let field = TextField::new("lookup_search", query_words)
        .search()
        .placeholder(search_hint(f32::from(width)))
        .name(crate::lookup::SEARCH_NAME)
        .focus_selected(focus == crate::lookup::SearchFocus::Selected)
        .focus(focus == crate::lookup::SearchFocus::End)
        .on_change(cx.listener(|root, words: &str, _, cx| {
            root.app.lookup.set_query(words);
            cx.notify();
        }))
        .on_enter(super::super::settings::act(cx, |root, _, cx| {
            root.app.lookup.close_results();
            cx.notify();
        }));
    // Up and Down move over the results from the field, and each match opens as they reach
    // it (`result_keys`).
    let field = if root.app.lookup.results_shown() {
        keys.field(field, cx)
    } else {
        div().child(field)
    };
    let search = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(S)
        .child(div().flex_1().min_w_0().child(field))
        .when(has_words, |line| {
            line.child(
                Button::quiet("lookup-search-clear", "Clear").on_click(cx.listener(
                    |root, _, _, cx| {
                        root.app.lookup.clear_search();
                        cx.notify();
                    },
                )),
            )
        });
    let mut column = div().flex().flex_col().size_full().gap(XS).bg(c.page);
    column = match host {
        Host::Panel => column.p(M).child(title),
        Host::Tile { .. } => column,
    };
    column = column.child(search);
    let lookup = &root.app.lookup;
    // A failed read says why and offers Retry, over the content read before it if there is any.
    if let Some(error) = lookup.error() {
        column =
            column.child(
                Message::new(
                    Tone::Error,
                    format!("Lookup could not read the content: {error}"),
                )
                .action(Button::secondary("lookup-retry", "Retry").on_click(
                    cx.listener(|root, _, _, cx| {
                        root.app.lookup.retry_load();
                        cx.notify();
                    }),
                )),
            );
    }
    if lookup.index().is_none() {
        if lookup.reading() {
            column = column.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(S)
                    .child(kit::icon(icons::BUSY, Type::Body, c.connection.busy))
                    .child(kit::text(Type::Body, c.muted, "Reading content…")),
            );
        }
        return column.into_any_element();
    }
    if let Some((count, _)) = lookup.broken() {
        column = column.child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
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
                    Link::new("lookup-broken-show", "Show").on_click(cx.listener(
                        |root, _, _, cx| {
                            root.app.lookup.show_broken();
                            cx.notify();
                        },
                    )),
                ),
        );
    }
    if let Some(error) = lookup.create_error() {
        column = column.child(Message::new(Tone::Error, error.to_owned()));
    }
    // The NPC that Discard let go, with its Undo, until the next roll or another view.
    if let Some(name) = lookup.discarded_name() {
        let step =
            crate::design::outcome::UndoStep::of(crate::design::outcome::Verb::Discard, name);
        let press = cx.listener(|root: &mut SplatRoot, _: &(), _, cx| {
            root.app.lookup.undo_discard_generated();
            cx.notify();
        });
        column = column.child(
            Message::new(Tone::Info, format!("{name} draft discarded.")).action(kit::Undo::new(
                &root.pages.lookup.undo_scope(),
                None,
                Button::quiet("lookup-undo-discard-npc", step.label())
                    .density(Density::Read)
                    .line_start(),
                move |window, cx| press(&(), window, cx),
            )),
        );
    }
    if lookup.offers_results() {
        column = column.child(
            Button::quiet(
                "lookup-show-results",
                format!(
                    "Show {}",
                    crate::design::count(lookup.match_count(), "result", "results")
                ),
            )
            .name("Show the results")
            .density(Density::Read)
            .line_start()
            .on_click(cx.listener(|root, _, _, cx| {
                root.app.lookup.open_results();
                cx.notify();
            })),
        );
    }
    if lookup.results_shown() {
        column = column.child(results(root, width, &keys, cx));
    } else if !has_words {
        column = column.children(recent(root, window, cx));
    }
    column = column.children(creation(root, cx));
    let lookup = &root.app.lookup;
    if lookup.generated_on_screen() {
        return column.child(card(root, cx)).into_any_element();
    }
    column = column.child(kit::rule());
    if host == (Host::Tile { open_line: true })
        && let Some(open) = open_action(&root.app.lookup, true, cx)
    {
        column = column.child(open);
    }
    let lookup = &root.app.lookup;
    if let Some(npc) = lookup.generated() {
        column = column.child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(S)
                .pb(S)
                .child(kit::text(Type::Body, c.text, npc.name.clone()))
                .child(kit::status(&kit::Status::new(
                    icons::DRAFT,
                    "Unsaved NPC",
                    c.document.unsaved,
                )))
                .child(kit::text(Type::Body, c.muted, "·"))
                .child(
                    Link::new("lookup-unsaved-show", "Show").on_click(cx.listener(
                        |root, _, _, cx| {
                            root.app.lookup.show_card();
                            cx.notify();
                        },
                    )),
                ),
        );
    }
    let body = match lookup.showing() {
        Showing::Written(at) => written(root, at, &query, cx),
        Showing::Entry(position) => super::entry::render(root, position, window, cx),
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
            let mut pane = kit::Pane::new("lookup-nothing")
                .flush()
                .children(choices)
                .children(help);
            for line in super::entry::gone_lines(root, window, cx) {
                pane = pane.footer(line);
            }
            pane.into_any_element()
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
) -> Option<Button> {
    let words = lookup.open_action_label()?;
    let action = Button::quiet("lookup-open", words)
        .density(Density::Read)
        .blocked(lookup.open_reason())
        .on_click(cx.listener(|root, _, _, cx| {
            root.app.lookup.press_open();
            cx.notify();
        }));
    Some(if own_line {
        action.line_start()
    } else {
        action.icon(icons::OPEN_OUT)
    })
}

/// The width of the open action in a title line, with its icon and its words.
pub(crate) fn open_action_width(window: &Window, words: &str) -> gpui::Pixels {
    S * 2.0
        + kit::measure::icon_width(window, Type::Body, icons::OPEN_OUT)
        + XS
        + kit::measure::width(window, Type::Body, words)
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
    let mut line = div().flex().flex_row().items_baseline().flex_none();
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
            line = line.child(kit::text(Type::Small, c.muted, rest.clone()));
            break;
        };
        if at > 0 {
            line = line.child(kit::text(Type::Small, c.muted, rest[..at].to_owned()));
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
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let lookup = &root.app.lookup;
    let count = lookup.result_count();
    let mut list = div().flex().flex_col();
    if count == 0 {
        list = list.child(kit::text(
            Type::Body,
            c.muted,
            "Nothing found. Check the spelling, or try fewer words.",
        ));
    }
    // A row's room: the panel less the row's sides and the list's scroll bar lane.
    let room = width - S * 2.0 - crate::gui::theme::SCROLL_BAR_WIDTH;
    let room_px = f32::from(room).floor() as i32;
    if root.pages.lookup.fitted.0 != room_px {
        root.pages.lookup.fitted = (room_px, std::collections::HashMap::new());
    }
    // Only the rows in view are built, so a list after `Show all` costs what five rows do.
    if count > 0 {
        let row_keys = keys.clone();
        let column = keys.list(
            "lookup_results",
            "Results",
            root,
            RESULT_ROW,
            cx.processor(
                move |root: &mut SplatRoot, range: std::ops::Range<usize>, window, cx| {
                    range
                        .filter_map(|at| result_row(root, (at, &row_keys), room, window, cx))
                        .collect::<Vec<_>>()
                },
            ),
            cx,
        );
        list = list.child(column);
    }
    let lookup = &root.app.lookup;
    if lookup.more_results() {
        list = list.child(
            Button::quiet(
                "lookup-show-all",
                format!("Show all {}", lookup.match_count()),
            )
            .hint("List every match, without more typing")
            .density(Density::Read)
            .line_start()
            .on_click(cx.listener(|root, _, _, cx| {
                root.app.lookup.show_all_results();
                cx.notify();
            })),
        );
    }
    list.into_any_element()
}

/// One result row, made when it comes into view: its title, and its detail fitted to `room`
/// (measured once per row's words and room, `State::fitted`).
fn result_row(
    root: &mut SplatRoot,
    (at, keys): (usize, &kit::Keys<SplatRoot>),
    room: gpui::Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let c = colors();
    let row = root.app.lookup.result_row(at)?;
    let full = format!("{} · {}", row.title, row.detail);
    let key = (row.title.clone(), row.detail.clone());
    // A drag of an entry's row carries the entry (`kit::drag::Entry`: its folder, file and
    // heading): into a note as its link, into an encounter as a creature. A found note's row
    // does not drag.
    let drag = root.app.lookup.result_file(at).map(|file| {
        (
            file,
            kit::drag::Ghost::new(icons::LIBRARY, row.title.clone()),
        )
    });
    let fitted = match root.pages.lookup.fitted.1.get(&key) {
        Some(fitted) => fitted.clone(),
        None => {
            // The measure needs the window mutably; `fitted_detail` asks it many times.
            let measured = std::cell::Cell::new(1usize);
            let fitted = {
                let measure = std::cell::RefCell::new(&mut *window);
                let left =
                    room - kit::text::width(&mut measure.borrow_mut(), Type::Body, &row.title);
                fitted_detail(&row.detail, &|words| {
                    measured.set(measured.get() + 1);
                    let words = format!("{DETAIL_SEPARATOR}{words}");
                    kit::text::width(&mut measure.borrow_mut(), Type::Small, &words) <= left
                })
            };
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
            .listed(keys.listed())
            .height(RESULT_ROW)
            .selected(row.selected)
            .object(row.to, row.active)
            .drags(drag)
            // A press is the key list's act, as Enter is: the list's active row is the one
            // owner of which result is chosen (`result_keys`), and Lookup's highlight follows.
            .on_click({
                let press = keys.clone();
                cx.listener(move |root, _, window, cx| {
                    press.act(root, at, window, cx);
                })
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .flex_1()
                    .child(
                        div()
                            .flex()
                            .flex_row()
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
                    // The words around the match in the text, quiet, with the match marked.
                    .when_some(row.line.clone(), |column, line| {
                        column.child(kit::marked(Type::Small, c.muted, line, &row.terms))
                    }),
            )
            .into_any_element(),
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
    if recent.is_empty() {
        return None;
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
        move |root: &mut SplatRoot, row, _, cx| {
            if let Some(place) = places.get(row) {
                root.app.lookup.open_recent(place);
                cx.notify();
            }
        },
    )
    .rows(move |_| std::rc::Rc::clone(&index), |_, _| Vec::new());
    let mut rows = Vec::new();
    for (at, row) in recent.into_iter().enumerate() {
        // Two rows of one title each say what tells them apart.
        let detail = row.shared.then_some(row.detail);
        let name = match &detail {
            Some(detail) => format!("{} · {detail}", row.title),
            None => row.title.clone(),
        };
        let press = keys.clone();
        rows.push(
            Row::new(("lookup-recent", at), name)
                .listed(press.listed())
                .height(Density::Read.row())
                .on_click(cx.listener(move |root, _, window, cx| {
                    press.act(root, at, window, cx);
                }))
                .child(
                    div()
                        .flex()
                        .flex_row()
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
        div()
            .flex()
            .flex_col()
            .pt(S)
            .child(kit::text(Type::Label, c.muted, "Recent").pb(XS))
            .child(list)
            .into_any_element(),
    )
}

/// The result list's keys (`kit::Keys`): Up and Down in the field move over the rows the list
/// shows, and each match opens as they reach it, the list staying open; Enter on the active row
/// reads it and closes the list, as a press does. An entry's row copies its `[[link]]` on Ctrl+C,
/// and its menu (Shift+F10, right-click) lists it.
fn result_keys(root: &mut SplatRoot) -> kit::Keys<SplatRoot> {
    let lookup = &root.app.lookup;
    let made = lookup.results_made();
    let count = made.1;
    let (index, new) = root.pages.lookup.result_index.made(made, || {
        (0..count)
            .map(|row| lookup.result_id(row).map(SharedString::from))
            .collect()
    });
    let keys = kit::Keys::new(
        count,
        crate::lookup::Lookup::rows_listed(),
        |root: &mut SplatRoot| &mut root.pages.lookup.result_keys,
        |root: &mut SplatRoot, row, _, cx| {
            root.app.lookup.choose_result(row, false);
            cx.notify();
        },
    )
    .opens_as_it_moves(|root: &mut SplatRoot, row, _, cx| {
        root.app.lookup.arrow_to(row);
        cx.notify();
    })
    .rows(move |_| std::rc::Rc::clone(&index), result_commands);
    if new {
        // New matches: the keys start on the match they opened, so Down goes on to the next.
        root.pages.lookup.result_keys.reset();
        let open = root.app.lookup.highlighted();
        if open < count {
            keys.set_active(root, open);
        }
    }
    keys
}

/// What a result's row does from its keys and its menu: the one list of its commands.
fn result_commands(root: &mut SplatRoot, id: &str) -> Vec<kit::RowCommand<SplatRoot>> {
    // The row's id names its match, its item in the index (`Lookup::result_id`): no row is
    // read to find it, and two files of one id are two items. The link is made now, from the
    // index the row was drawn from.
    // The one writer of a link (`written_link`): a link that would not read back to this item
    // is no Copy link.
    let Some(link) = root.app.lookup.result_position_of(id).and_then(|position| {
        let index = root.app.lookup.index()?;
        crate::gui::links::written_link(
            &index,
            position,
            None,
            splat_content_ui::note_editor::LinkContext::Prose,
        )
        .ok()
    }) else {
        return Vec::new();
    };
    let link = link.text().to_owned();
    vec![kit::RowCommand::keyed(
        kit::RowAction::CopyLink,
        "Copy link",
        move |_: &mut SplatRoot, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(link.clone()));
        },
    )]
}

/// `New NPC “…”` and `New location “…”` for a name nothing has, or `Generate NPC`.
fn creation(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> Option<AnyElement> {
    let lookup = &root.app.lookup;
    let name = lookup.new_name();
    let generate = lookup.offers_generate();
    if name.is_none() && !generate {
        return None;
    }
    let mut actions = Vec::new();
    if let Some(name) = name {
        for (at, (word, kind)) in [
            ("New NPC", crate::world::WorldType::NPC),
            ("New location", crate::world::WorldType::LOCATION),
        ]
        .into_iter()
        .enumerate()
        {
            actions.push(
                Button::quiet(("lookup-new", at), format!("{word} “{name}”"))
                    .density(Density::Read)
                    .on_click(cx.listener(move |root, _, _, cx| {
                        root.app.lookup.create_named(&kind);
                        cx.notify();
                    })),
            );
        }
    }
    if generate {
        actions.push(
            Button::quiet("lookup-generate", "Generate NPC")
                .density(Density::Read)
                .on_click(cx.listener(|root, _, _, cx| {
                    root.app.lookup.generate();
                    cx.notify();
                })),
        );
    }
    // A wrapped action starts its line at the text edge, as the first does.
    Some(kit::button::line(actions).into_any_element())
}

/// The held NPC's card (`generator_card`, Lookup's form: a link to use your own names).
fn card(root: &SplatRoot, cx: &mut Context<SplatRoot>) -> AnyElement {
    let c = colors();
    let lookup = &root.app.lookup;
    let Some(npc) = lookup.generated() else {
        return div().into_any_element();
    };
    let (sources, problems) = lookup.generator_facts();
    let mut column = div()
        .flex()
        .flex_col()
        .gap(XS)
        .child(kit::rule())
        .child(kit::heading(
            kit::Heading::Group {
                title: "Generated NPC",
                count: 0,
            },
            false,
        ))
        .children(crate::gui::kit::npc_card::npc_parts(
            ("lookup-npc-name".into(), "lookup-npc-reroll".into()),
            npc,
            cx.listener(|root, words: &str, _, cx| {
                root.app.lookup.set_generated_name(words);
                cx.notify();
            }),
            None,
            |part| {
                Box::new(cx.listener(move |root, _: &gpui::ClickEvent, _, cx| {
                    root.app.lookup.reroll_generated(part);
                    cx.notify();
                }))
            },
        ));
    if sources.is_empty() && problems.is_empty() {
        column = column.child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(S)
                .child(kit::text(
                    Type::Small,
                    c.muted,
                    crate::lookup::BUILT_IN_NAMES,
                ))
                .child(
                    Link::new("lookup-own-names", crate::lookup::USE_OWN_NAMES)
                        .small()
                        .on_click(cx.listener(|root, _, _, cx| {
                            root.app.lookup.generated_to_world();
                            cx.notify();
                        })),
                ),
        );
    }
    for (at, source) in sources.iter().enumerate() {
        let (kind, path) = source.split_once(": ").unwrap_or(("npc-name", source));
        let label = if kind == "npc-name" {
            "Names".to_owned()
        } else {
            crate::design::reader::human_label(kind)
        };
        let path = path.to_owned();
        column = column.child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(XS)
                .child(kit::text(Type::Small, c.muted, format!("{label} from")))
                .child(
                    Link::new(("lookup-card-source", at), path.clone())
                        .wrap()
                        .on_click(cx.listener(move |root, _, _, cx| {
                            crate::gui::pages::world::panes::open_note(root, &path);
                            cx.notify();
                        })),
                ),
        );
    }
    // Each problem's table file opens from its message; the hover says the line to fix.
    for (at, problem) in problems.iter().enumerate() {
        let path = problem.path.clone();
        column = column.child(
            div().max_w(crate::gui::theme::READER_MEASURE).child(
                Message::new(Tone::Warning, problem.message.clone()).action(
                    Button::secondary(
                        ("lookup-card-problem", at),
                        format!("Open {}", problem.path),
                    )
                    .density(Density::Read)
                    .hint(problem.marker.clone())
                    .on_click(cx.listener(move |root, _, _, cx| {
                        crate::gui::pages::world::panes::open_note(root, &path);
                        cx.notify();
                    })),
                ),
            ),
        );
    }
    if let Some(path) = lookup.generated_path() {
        column = column.child(kit::text(Type::Small, c.muted, format!("Will save {path}")));
    }
    let save = if lookup.run_open {
        Button::secondary("lookup-save-npc", "Save NPC")
    } else {
        Button::primary("lookup-save-npc", "Save NPC")
    };
    // One line that wraps: `Discard` on a line of its own keeps its words at the text edge
    // (`kit::button::line`).
    column
        .child(kit::button::line(
            [
                Some(
                    save.density(Density::Read)
                        .on_click(cx.listener(|root, _, _, cx| {
                            root.app.lookup.save_generated();
                            cx.notify();
                        })),
                ),
                Some(
                    Button::secondary("lookup-reroll", "Reroll all")
                        .icon(icons::DICE)
                        .density(Density::Read)
                        .on_click(cx.listener(|root, _, _, cx| {
                            root.app.lookup.generate();
                            cx.notify();
                        })),
                ),
                lookup.can_undo_reroll().then(|| {
                    crate::gui::kit::npc_card::undo_reroll_button("lookup-undo-reroll").on_click(
                        cx.listener(|root, _, _, cx| {
                            root.app.lookup.undo_reroll_generated();
                            cx.notify();
                        }),
                    )
                }),
                Some(
                    Button::quiet("lookup-discard-npc", "Discard")
                        .density(Density::Read)
                        .on_click(cx.listener(|root, _, _, cx| {
                            root.app.lookup.discard_generated();
                            cx.notify();
                        })),
                ),
            ]
            .into_iter()
            .flatten(),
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
    let SplatRoot { app, pages, .. } = root;
    let Some(note) = app.lookup.written_at(at) else {
        return div().into_any_element();
    };
    let (view, found) = pages
        .lookup
        .written_view(note, app.lookup.written_revision(), query);
    let place = match note.place {
        crate::lookup::WrittenIn::Session(_) => "Open this session",
        crate::lookup::WrittenIn::Event(_) => "Open on the timeline",
    };
    let mut column = div()
        .flex()
        .flex_col()
        .gap(XS)
        .child(kit::text(Type::Display, c.text, note.title.clone()))
        .child(kit::text(Type::Small, c.muted, note.detail.clone()))
        .child(
            Button::quiet("lookup-written-open", place)
                .icon(icons::OPEN_OUT)
                .density(Density::Read)
                .on_click(cx.listener(move |root, _, _, cx| {
                    root.app.lookup.open_written_place(at);
                    cx.notify();
                })),
        )
        .child(kit::gap(L));
    if !found.lines.is_empty() && found.long {
        column = column.child(kit::label("Found here", 0));
        for line in found.lines.iter() {
            column = column.child(kit::text(Type::Body, c.text, line.clone()));
        }
        column = column.child(kit::rule());
    }
    // The note's words, shared: the same string on each frame until the notes are read again.
    let text = SharedString::from(note.text.clone());
    column =
        column.child(kit::markdown::Markdown::new(("lookup-written-text", at), text).compact());
    kit::Pane::new(("lookup-written", at))
        .flush()
        .scroll_ruled(&view.scroll)
        .child(column.pr(S))
        .into_any_element()
}
