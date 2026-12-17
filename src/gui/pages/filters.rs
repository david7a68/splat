//! One search field owns the words, caret and typing history. The menu,
//! completions and removable filters all make edits in that same field.
use crate::gui::kit::{self, creature_filter, field::SearchEdit, picker::Hosted};
use crate::gui::theme::{Density, XS};
use crate::gui::{SplatRoot, icons};
use crate::lookup::{
    ContentIndex,
    filters::{Op, Query},
};
use gpui::{
    AnyElement, App, Context, Div, ElementId, Entity, IntoElement, ParentElement, Pixels,
    RenderOnce, Styled, Window, div,
};
use splat_content::matching::choices::Found;
use std::ops::Range;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Host {
    Lookup,
    Tile,
    Canvas,
    World,
}

impl Host {
    pub(super) fn id(self, part: &str) -> ElementId {
        let name = match self {
            Self::Lookup => "lookup",
            Self::Tile => "tile",
            Self::Canvas => "canvas",
            Self::World => "world",
        };
        ElementId::Name(format!("{name}-query-{part}").into())
    }
}

/// A typed value that already names one target must leave Enter to the results.
fn pending(query: &Query, index: Option<&ContentIndex>) -> Option<usize> {
    let at = query.suggesting()?;
    let filter = &query.filters[at];
    let resolved = filter.complete()
        && index.is_some_and(|index| index.filter_target(filter.op, &filter.value).is_some());
    (!resolved).then_some(at)
}

/// While choosing a value, the lack of results says nothing about the search.
pub(super) fn empty(words: &str, index: Option<&ContentIndex>, things: &str) -> String {
    let query = Query::parse(words);
    if let Some(at) = pending(&query, index) {
        return match query.filters[at].op {
            Op::In => "Choose a place.",
            Op::Type => "Choose a note type.",
            Op::Mentions => "Choose a note.",
        }
        .to_owned();
    }
    crate::design::no_matches(things)
}

/// World already has a Filter menu. Give it a Search section after the facts.
pub(super) fn world(
    mut field: kit::TextField,
    bar: kit::FilterBar,
    keys: &kit::Keys<SplatRoot>,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, kit::FilterBar) {
    let edit = field.search_edit(window, cx);
    let mut menu = kit::v_flex()
        .items_start()
        .child(kit::secondary_text("Edit search"));
    let query = Rc::new(Query::parse(&edit.words));
    for (at, filter) in query.filters.iter().enumerate() {
        let input = edit.clone();
        let parsed = query.clone();
        menu = menu.child(
            creature_filter::chip(Host::World.id(&format!("chip-{at}")), &filter.label()).on_click(
                move |_, window, cx| {
                    kit::menu::close_open_popup(window, cx);
                    input.replace(parsed.without(at), window, cx);
                },
            ),
        );
    }
    for op in Op::ALL {
        let label = if op == Op::Type {
            "Insert type filter"
        } else {
            op.label()
        };
        let input = edit.clone();
        menu = menu.child(
            kit::Button::quiet(Host::World.id(op.prefix()), format!("{label}…"))
                .density(Density::Read)
                .on_click(move |_, window, cx| {
                    kit::menu::close_open_popup(window, cx);
                    input.replace(Query::parse(&input.words).adding(op), window, cx);
                }),
        );
    }
    (
        controls(Host::World, field, edit, Some(keys), width, cx),
        bar.search_actions(menu, query.filters.len()),
    )
}

pub(super) fn search(
    host: Host,
    mut field: kit::TextField,
    keys: Option<&kit::Keys<SplatRoot>>,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let edit = field.search_edit(window, cx);
    controls(host, field, edit, keys, width, cx)
}

fn controls(
    host: Host,
    mut field: kit::TextField,
    edit: SearchEdit,
    keys: Option<&kit::Keys<SplatRoot>>,
    width: Pixels,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let query = Rc::new(Query::parse(&edit.words));
    // A tile or a canvas card must still have room for its first result.
    let in_menu = matches!(host, Host::Tile | Host::Canvas) && query.filtered();
    if host != Host::World {
        let name = if host == Host::Canvas {
            "Filter notes on canvas"
        } else {
            "Filter World notes"
        };
        let trigger = host.id("filter");
        let menu = host.id("menu");
        let mut button = if in_menu {
            kit::MenuButton::new(
                menu,
                kit::Button::quiet(
                    trigger,
                    if host == Host::Tile {
                        format!("World · {}", query.filters.len())
                    } else {
                        query.filters.len().to_string()
                    },
                )
                .icon(icons::FILTER)
                .name(name)
                .hint(name)
                .selected(true),
            )
        } else {
            kit::MenuButton::icon(menu, kit::IconButton::new(trigger, icons::FILTER, name))
        };
        let input = edit.clone();
        let parsed = query.clone();
        button = button.items_when_open(move || {
            let mut items = Vec::new();
            for op in Op::ALL {
                let input = input.clone();
                let parsed = parsed.clone();
                items.push(
                    kit::MenuItem::new(op.label()).on_click(move |_, window, cx| {
                        input.replace(parsed.adding(op), window, cx);
                    }),
                );
            }
            if in_menu {
                for (at, filter) in parsed.filters.iter().enumerate() {
                    let input = input.clone();
                    let parsed = parsed.clone();
                    let label = creature_filter::remove_label(&filter.label());
                    items.push(
                        kit::MenuItem::keyed(format!("remove-{at}"), label)
                            .icon(icons::CLOSE)
                            .on_click(move |_, window, cx| {
                                input.replace(parsed.without(at), window, cx)
                            }),
                    );
                }
            }
            items
        });
        field = field.search_tool(button);
    }
    let field = match keys {
        Some(keys) => keys.field(field, cx),
        None => div().child(field),
    };
    let mut column = kit::v_flex().flex_none().gap(XS).child(Completing {
        host,
        input: edit.clone(),
        query: query.clone(),
        view: cx.entity(),
        field,
        width,
    });
    if host != Host::World && !in_menu && query.filtered() {
        let mut chips = kit::wrapping_row().gap(XS).min_w_0();
        if host == Host::Lookup {
            chips = chips.child(kit::secondary_text("World notes"));
        }
        for (at, clause) in query.filters.iter().enumerate() {
            let words = clause.label();
            let input = edit.clone();
            let query = query.clone();
            chips = chips.child(
                creature_filter::chip(host.id(&format!("chip-{at}")), &words)
                    .on_click(move |_, window, cx| input.replace(query.without(at), window, cx)),
            );
        }
        column = column.child(chips);
    }
    column.into_any_element()
}

struct Options(Op);

impl kit::PickerSource<SplatRoot> for Options {
    // A received index can reuse the previous one's row numbers. Only a key
    // from the same revision can still be selected by a key or a pointer.
    type Key = (u64, String);
    type Matches = Option<(Found, String)>;
    type Revision = Option<u64>;

    fn revision(&self, root: &SplatRoot) -> Self::Revision {
        root.app.lookup.index().map(|index| index.generation())
    }

    fn find(&self, root: &SplatRoot, words: &str) -> Self::Matches {
        let index = root.app.lookup.index()?;
        Some((
            index.filter_options(self.0).find(words, &[]),
            words.to_owned(),
        ))
    }

    fn count(&self, matches: &Self::Matches) -> usize {
        matches.as_ref().map_or(0, |(found, _)| found.len())
    }

    fn rows(
        &self,
        root: &SplatRoot,
        matches: &Self::Matches,
        range: Range<usize>,
    ) -> Vec<kit::PickerRow<Self::Key>> {
        let (Some(index), Some((found, words))) = (root.app.lookup.index(), matches) else {
            return Vec::new();
        };
        self.0
            .rows(&index, found, range, words)
            .into_iter()
            .map(|row| kit::PickerRow {
                key: (index.generation(), row.value),
                words: row.label.into(),
                detail: row
                    .detail
                    .map(|path| kit::picker::Detail::Path(path.into())),
            })
            .collect()
    }

    fn position(
        &self,
        root: &SplatRoot,
        matches: &Self::Matches,
        (revision, value): &Self::Key,
    ) -> Option<usize> {
        let index = root.app.lookup.index()?;
        if index.generation() != *revision {
            return None;
        }
        let key = index.filter_target(self.0, value)?;
        index
            .filter_options(self.0)
            .position(&matches.as_ref()?.0, &key)
    }
}

#[derive(IntoElement)]
struct Completing {
    host: Host,
    view: Entity<SplatRoot>,
    field: Div,
    input: SearchEdit,
    query: Rc<Query>,
    width: Pixels,
}

impl RenderOnce for Completing {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            host,
            view,
            field,
            input,
            query,
            width,
        } = self;
        let Some(at) = pending(&query, view.read(cx).app.lookup.index().as_deref()) else {
            return field;
        };
        let filter = &query.filters[at];
        Hosted::suggestions(
            host.id("suggestions"),
            (field, input),
            width,
            |input, cx| {
                let edit = input.clone();
                let parsed = query.clone();
                let picker = Hosted::new(
                    host.id("values"),
                    filter.op.label(),
                    (Options(filter.op), view),
                    None,
                    move |_, pick, window, cx| {
                        if let kit::Pick::Row((_, value)) = pick {
                            edit.replace(parsed.complete(at, &value), window, cx);
                        }
                        kit::Answer::Took
                    },
                    cx,
                )
                .compact();
                picker.set_words(&filter.value, cx);
                picker
            },
            window,
            cx,
        )
    }
}
