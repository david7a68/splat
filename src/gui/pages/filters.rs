//! A search field with filters in its words. The menu, the completions and the chips all edit the
//! words of that one field.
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

/// The filter whose value the DM types. A value that names one target leaves Enter to the results.
fn pending(query: &Query, index: Option<&ContentIndex>) -> Option<usize> {
    let at = query.suggesting()?;
    let filter = &query.filters[at];
    let resolved = filter.complete()
        && index.is_some_and(|index| index.takes_filter(filter.op, &filter.value));
    (!resolved).then_some(at)
}

/// What the DM does next in a search that shows nothing because its filter has no value yet.
pub(super) fn next_step(words: &str, index: Option<&ContentIndex>) -> Option<&'static str> {
    let query = Query::parse(words);
    Some(match query.filters[pending(&query, index)?].op {
        Op::In => "Choose a place.",
        Op::Type => "Choose a type.",
        Op::Mentions => "Choose a note.",
    })
}

/// Only a World note has a place or a mention. A type can be of any entry.
fn of_world(query: &Query) -> bool {
    query.filters.iter().any(|filter| filter.op != Op::Type)
}

/// A chip for each filter: a press takes the filter out of the words.
fn chips(host: Host, edit: &SearchEdit, query: &Rc<Query>) -> impl Iterator<Item = kit::Button> {
    query.filters.iter().enumerate().map(move |(at, filter)| {
        let (input, query) = (edit.clone(), query.clone());
        let chip = creature_filter::chip(host.id(&format!("chip-{at}")), &filter.label());
        chip.on_click(move |_, window, cx| {
            kit::menu::close_open_popup(window, cx);
            input.replace(query.without(at), window, cx);
        })
    })
}

/// World’s Filter menu has the search filters after its own.
pub(super) fn world(
    mut field: kit::TextField,
    bar: kit::FilterBar,
    keys: &kit::Keys<SplatRoot>,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, kit::FilterBar) {
    let edit = field.search_edit(window, cx);
    let query = Rc::new(Query::parse(&edit.words));
    let mut menu = kit::v_flex()
        .items_start()
        .child(kit::secondary_text("Edit search"));
    menu = menu.children(chips(Host::World, &edit, &query));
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
        controls(Host::World, &[], field, edit, Some(keys), width, cx),
        bar.search_actions(menu, query.filters.len()),
    )
}

/// `ops` are the filters that the menu offers.
pub(super) fn search(
    host: Host,
    ops: &'static [Op],
    mut field: kit::TextField,
    keys: Option<&kit::Keys<SplatRoot>>,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let edit = field.search_edit(window, cx);
    controls(host, ops, field, edit, keys, width, cx)
}

fn controls(
    host: Host,
    ops: &'static [Op],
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
            "Filter the results"
        };
        let trigger = host.id("filter");
        let menu = host.id("menu");
        let count = query.filters.len();
        let button = if in_menu {
            let words = match host {
                Host::Tile if of_world(&query) => format!("World · {count}"),
                _ => count.to_string(),
            };
            let button = kit::Button::quiet(trigger, words).icon(icons::FILTER);
            kit::MenuButton::new(menu, button.name(name).hint(name).selected(true))
        } else {
            kit::MenuButton::icon(menu, kit::IconButton::new(trigger, icons::FILTER, name))
        };
        let (input, parsed) = (edit.clone(), query.clone());
        let button = button.items_when_open(move || {
            let item = |item: kit::MenuItem, words: String| {
                let input = input.clone();
                item.on_click(move |_, window, cx| input.replace(words.clone(), window, cx))
            };
            let adding = ops
                .iter()
                .map(|&op| item(kit::MenuItem::new(op.label()), parsed.adding(op)));
            let filters = parsed.filters.iter().enumerate().filter(|_| in_menu);
            let removing = filters.map(|(at, filter)| {
                let label = creature_filter::remove_label(&filter.label());
                let label = kit::MenuItem::keyed(format!("remove-{at}"), label);
                item(label.icon(icons::CLOSE), parsed.without(at))
            });
            adding.chain(removing).collect()
        });
        field = field.trailing(button);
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
        let world = host == Host::Lookup && of_world(&query);
        let title = world.then(|| kit::secondary_text("World notes"));
        let row = kit::wrapping_row().gap(XS).min_w_0().children(title);
        column = column.child(row.children(chips(host, &edit, &query)));
    }
    column.into_any_element()
}

struct Options(Op);

impl kit::PickerSource<SplatRoot> for Options {
    // With the index’s generation: a new index can reuse a row’s number.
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
                    move |_, pick, _, window, cx| {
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
