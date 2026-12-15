//! One search field owns the words, caret and typing history. The menu,
//! completions and removable filters all make edits in that same field.
use crate::gui::kit::{self, field::SearchEdit, picker::Hosted};
use crate::gui::theme::{Density, XS};
use crate::gui::{SplatRoot, icons};
use crate::lookup::{
    ContentIndex,
    filters::{Op, Query},
};
use gpui::{
    AnyElement, App, Context, Div, ElementId, Entity, InteractiveElement, IntoElement,
    ParentElement, Pixels, RenderOnce, SharedString, Styled, Window, div,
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
    keys: &kit::Keys<SplatRoot>,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> (AnyElement, AnyElement) {
    let edit = field.search_edit(window, cx);
    let mut menu = kit::v_flex()
        .items_start()
        .child(kit::secondary_text("Search"));
    for op in Op::ALL {
        let label = if op == Op::Type {
            "Search by type"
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
        menu.into_any_element(),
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
    // A short tile must still have room for its first result.
    let in_menu = host == Host::Tile && query.filtered();
    if host != Host::World {
        let name = if host == Host::Canvas {
            "Filter notes on canvas"
        } else {
            "Filter Lookup"
        };
        let trigger = host.id("filter");
        let menu = host.id("menu");
        let mut button = if in_menu {
            kit::MenuButton::new(
                menu,
                kit::Button::quiet(trigger, query.filters.len().to_string())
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
                    let label = format!("Remove filter {}{}", filter.op.prefix(), filter.value);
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
    if !in_menu && query.filtered() {
        let mut chips = kit::wrapping_row().gap(XS).min_w_0();
        for (at, clause) in query.filters.iter().enumerate() {
            let words = format!("{}{}", clause.op.prefix(), clause.value);
            let input = edit.clone();
            let query = query.clone();
            chips = chips.child(
                kit::Button::quiet(host.id(&format!("chip-{at}")), words.clone())
                    .icon(icons::CLOSE)
                    .name(format!("Remove filter {words}"))
                    .density(Density::Scan)
                    .selected(true)
                    .fit()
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

/// An unfinished filter keeps its own highlighted suggestion and scroll.
/// Escape leaves the words alone. Editing them offers suggestions again.
struct Suggestions {
    words: SharedString,
    picker: Option<Hosted<SplatRoot, Options>>,
}

fn dismiss(state: &Entity<Suggestions>, window: &mut Window, cx: &mut App) {
    state.update(cx, |state, _| state.picker = None);
    window.refresh();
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
        if !input.focused(window, cx) || kit::menu::any_open(window, cx) {
            return field;
        }
        let Some(at) = pending(&query, view.read(cx).app.lookup.index().as_deref()) else {
            return field;
        };
        let filter = &query.filters[at];
        let kept = window.use_keyed_state(host.id("suggestions"), cx, |_, _| Suggestions {
            words: SharedString::default(),
            picker: None,
        });
        if kept.read(cx).words != input.words {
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
            kept.update(cx, |state, _| {
                state.words = input.words.clone();
                state.picker = Some(picker);
            });
        }
        let Some(picker) = kept.read(cx).picker.clone() else {
            return field;
        };
        let content = picker
            .list(cx)
            .unwrap_or_else(|| kit::secondary_text("No matching values.").into_any_element());
        // The field retains its keyboard while the choices are open. Take
        // list keys before its own results and Escape before its parent.
        let keys = kept.clone();
        let field = field
            .key_context("FilledSearch")
            .capture_key_down(move |event, window, cx| {
                if input.composing(cx) || event.keystroke.modifiers.modified() {
                    return;
                }
                if event.keystroke.key == "escape" {
                    dismiss(&keys, window, cx);
                    cx.stop_propagation();
                } else if picker.key(&event.keystroke, window, cx) || event.keystroke.key == "enter"
                {
                    cx.stop_propagation();
                }
            });
        kit::layer::attach(field, &host.id("choices"), true, move |widest, tallest| {
            let layer = kit::raised()
                .id(host.id("layer"))
                .relative()
                .occlude()
                .w(width.min(widest))
                .max_h(tallest)
                .overflow_hidden()
                .p(XS)
                // Keep focus in the field before the list can take it on press.
                // Losing focus would hide the row before its click on release.
                .capture_any_mouse_down(|_, window, _| window.prevent_default())
                .child(content)
                .child(kit::menu::dismiss_outside(move |window, cx| {
                    dismiss(&kept, window, cx)
                }));
            kit::surface::raised(layer).into_any_element()
        })
    }
}
