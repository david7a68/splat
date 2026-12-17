//! The entry filter: a Filter menu with a submenu for
//! each fact, a removable chip for each chosen value, and `Clear filters` when two or more are
//! chosen. The Library (creatures, spells, items and search results) and the encounter's creature
//! search share it.
//!
//! The caller keeps the filter (the Encounters page: in the state context) and gives the changed
//! filter back in
//! `on_change`:
//!
//! ```ignore
//! kit::FilterBar::new("library-filter", &library.filter(), || library.filter_choices(), window, cx)
//!     .entries("spells")
//!     .on_change(cx.listener(|root, filter: &Filter, _, cx| { root.app.library.set_filter(filter.clone()); cx.notify() }))
//! ```
use super::{Button, Checkbox, Popover};
use crate::gui::icons;
use crate::gui::kit::{flex_row, v_flex, wrapping_row};
use crate::gui::theme::{Density, ICON_SLOT, S, SCROLL_BAR_WIDTH, Type, XS, colors};
use gpui::{
    AnyElement, App, ElementId, FocusHandle, IntoElement, ParentElement, RenderOnce, SharedString,
    Styled, Window, div, prelude::*, px,
};
use gpui_component::scroll::ScrollableElement as _;
use splat_content::content::creature_filter::{Facet, Filter, challenge_value};
use splat_content_ui::creature_filter::{
    chips, choose_bound, facet_word, filter_word, range_words,
};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

/// Each fact's values among the creatures the filter counts, with how many have each
/// (`creature_filter::choices`).
pub use splat_content::content::creature_filter::Choices;

type OnChange = Rc<dyn Fn(&Filter, &mut Window, &mut App)>;

/// The menu's width: room for a value and its count, and for the challenge ratings, which wrap.
const MENU_WIDTH: gpui::Pixels = px(280.0);

/// Each bar's open facts, in the order they opened, by the bar's id. They stay as the DM left
/// them when the menu closes and opens again.
#[derive(Default)]
struct OpenFacts(std::collections::HashMap<ElementId, Vec<Facet>>);

impl gpui::Global for OpenFacts {}

/// The keyboard focus of a fact's heading in `bar`'s menu.
fn heading_focus(bar: &ElementId, facet: Facet, window: &mut Window, cx: &mut App) -> FocusHandle {
    super::focus::own_handle(&child(bar, format!("fact:{}", facet.label())), window, cx)
}

/// The one way a fact closes (its heading's press, or Escape inside the menu): its values go, and
/// its heading takes the keyboard, so a value that had it never leaves the open menu without it.
fn collapse(
    bar: &ElementId,
    facet: Facet,
    heading: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(open) = cx.default_global::<OpenFacts>().0.get_mut(bar) {
        open.retain(|f| *f != facet);
    }
    window.focus(heading, cx);
    window.refresh();
}

fn open_facts(id: &ElementId, cx: &App) -> Vec<Facet> {
    cx.try_global::<OpenFacts>()
        .and_then(|facts| facts.0.get(id).cloned())
        .unwrap_or_default()
}

#[derive(IntoElement)]
pub struct FilterBar {
    id: ElementId,
    filter: Filter,
    choices: Option<Arc<Choices>>,
    beside: Option<AnyElement>,
    below: Option<AnyElement>,
    search_actions: Option<(AnyElement, usize)>,
    /// The facts the menu offers, of those `choices` has: every fact unless `facts` says.
    facts: &'static [Facet],
    /// What the bar finds, in its name and empty menu: `creatures` unless `entries` says.
    entries: &'static str,
    on_change: Option<OnChange>,
}

impl FilterBar {
    /// The bar of `filter`. `choices` gives the facts the menu offers, shared with the page
    /// that keeps them; it runs only while the menu is open.
    pub fn new(
        id: impl Into<ElementId>,
        filter: &Filter,
        choices: impl FnOnce() -> Arc<Choices>,
        window: &Window,
        cx: &App,
    ) -> Self {
        let id = id.into();
        let choices = super::menu::is_open(&Self::menu_id(&id), window, cx).then(choices);
        Self {
            id,
            filter: filter.clone(),
            choices,
            beside: None,
            below: None,
            search_actions: None,
            facts: &Facet::ALL,
            entries: "creatures",
            on_change: None,
        }
    }

    properties! {
        /// The facts the menu offers (`Filtered::facets`): the others in `choices` are not drawn.
        facts(&'static [Facet]),
        /// What the bar finds, as the DM says it: `spells` names the button `Filter spells`.
        entries(&'static str),
    }

    /// Keep these controls beside Filter, above any removable chips.
    pub fn beside(mut self, controls: impl IntoElement) -> Self {
        self.beside = Some(controls.into_any_element());
        self
    }

    /// Keep feedback about the open note beside the removable chips.
    pub fn below(mut self, status: impl IntoElement) -> Self {
        self.below = Some(status.into_any_element());
        self
    }

    /// Include the search field's filters in the button's count. The field owns
    /// their edits and Undo, so Clear filters still clears only the chosen facts.
    pub fn search_actions(mut self, actions: impl IntoElement, count: usize) -> Self {
        self.search_actions = Some((actions.into_any_element(), count));
        self
    }

    /// The id of the Filter menu of the bar `id` (for `kit::menu::is_open`).
    pub fn menu_id(id: &ElementId) -> ElementId {
        child(id, "menu")
    }

    event_handler!(
        /// The DM changed the filter: the handler gets the whole new filter.
        on_change(&Filter)
    );
}

fn child(id: &ElementId, name: impl Into<SharedString>) -> ElementId {
    ElementId::NamedChild(Arc::new(id.clone()), name.into())
}

/// A press that changes the filter by `change` and hands the result to `on_change`.
fn press(
    filter: &Filter,
    on_change: &Option<OnChange>,
    change: impl Fn(&mut Filter) + 'static,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
    let (filter, on_change) = (filter.clone(), on_change.clone());
    move |_, window, cx| {
        let mut next = filter.clone();
        change(&mut next);
        if let Some(on_change) = &on_change {
            on_change(&next, window, cx);
        }
    }
}

/// A chosen value's chip: its words after a close icon; a press removes it.
pub(crate) fn chip(id: ElementId, label: &str) -> Button {
    Button::quiet(id, label.to_owned())
        .icon(icons::CLOSE)
        .density(Density::Scan)
        .selected(true)
        .name(remove_label(label))
        .fit()
}

pub(crate) fn remove_label(label: &str) -> String {
    format!("Remove filter {label}")
}

impl RenderOnce for FilterBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let filter = &self.filter;
        let (search_actions, search_count) = self.search_actions.unzip();
        let fact_count = filter.count();
        let count = fact_count + search_count.unwrap_or_default();
        let trigger = Button::quiet(
            child(&self.id, "button"),
            format!("{} {}", filter_word(count), icons::DOWN),
        )
        // Keep the trigger inside the bar so its frame clears the splitter.
        .selected(count > 0)
        .name(format!("Filter {}", self.entries));
        let menu = match &self.choices {
            Some(choices) => {
                // Escape closes the last opened fact that the menu shows first, then the menu. A
                // fact these creatures lack is not drawn: it keeps its state for a scope that has
                // it.
                let bar = self.id.clone();
                let facts = self.facts;
                let shown: Vec<(Facet, FocusHandle)> = choices
                    .keys()
                    .copied()
                    .filter(|facet| facts.contains(facet))
                    .map(|facet| (facet, heading_focus(&self.id, facet, window, cx)))
                    .collect();
                super::menu::on_inner_escape(
                    &Self::menu_id(&self.id),
                    move |window, cx| {
                        let last = open_facts(&bar, cx).into_iter().rev().find_map(|open| {
                            shown.iter().find(|(facet, _)| *facet == open).cloned()
                        });
                        match last {
                            Some((facet, heading)) => {
                                collapse(&bar, facet, &heading, window, cx);
                                true
                            }
                            None => false,
                        }
                    },
                    window,
                    cx,
                );
                menu(
                    &self.id,
                    filter,
                    (choices, self.facts, self.entries),
                    &self.on_change,
                    search_actions,
                    window,
                    cx,
                )
            }
            None => div().into_any_element(),
        };
        let trigger = if self.beside.is_some() {
            trigger.reserve_label(format!("Filter (99) {}", icons::DOWN))
        } else {
            trigger
        };
        let trigger = Popover::new(Self::menu_id(&self.id), trigger, menu);
        let (top, mut bar) = if let Some(controls) = self.beside {
            // Count changes must not shift the controls beside this button.
            (
                Some(wrapping_row().gap(XS).child(trigger).child(controls)),
                wrapping_row().min_h(Density::Scan.control()).gap(XS),
            )
        } else {
            (None, wrapping_row().gap(S).child(trigger))
        };
        for (facet, value, label) in chips(filter) {
            let id = child(&self.id, format!("chip:{}:{value}", facet.label()));
            bar = bar.child(chip(id, &label).on_click(press(
                filter,
                &self.on_change,
                move |filter| filter.toggle(facet, &value),
            )));
        }
        if filter.challenge != (None, None) {
            bar = bar.child(
                chip(
                    child(&self.id, "chip:challenge"),
                    &range_words(filter.challenge),
                )
                .on_click(press(filter, &self.on_change, |filter| {
                    filter.challenge = (None, None);
                })),
            );
        }
        if fact_count > 1 {
            bar = bar.child(
                Button::quiet(child(&self.id, "clear"), "Clear filters").on_click(press(
                    filter,
                    &self.on_change,
                    |filter| {
                        *filter = Filter::default();
                    },
                )),
            );
        }
        match top {
            Some(top) => v_flex().gap(XS).child(top).child(bar.children(self.below)),
            None => bar,
        }
    }
}

/// The menu: a row for each fact the entries have (`design::Submenus`), whose values open
/// under it, each on its own; the challenge opens two rows of ratings, Lowest and Highest.
fn menu(
    id: &ElementId,
    filter: &Filter,
    (choices, facts, entries): (&Arc<Choices>, &[Facet], &str),
    on_change: &Option<OnChange>,
    search_actions: Option<AnyElement>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let c = colors();
    if search_actions.is_none() && !choices.keys().any(|facet| facts.contains(facet)) {
        return div()
            .p(S)
            .child(super::secondary_text(format!("No {entries} to filter.")))
            .into_any_element();
    }
    // The open facts, in the order they opened.
    let opened = open_facts(id, cx);
    let mut rows = v_flex().w(MENU_WIDTH).max_w_full();
    let mut group = None;
    for facet in Facet::ALL.into_iter().filter(|facet| facts.contains(facet)) {
        let Some(values) = choices.get(&facet) else {
            continue;
        };
        if facts == Facet::ALL && group != Some(facet.filtered()) {
            group = Some(facet.filtered());
            rows = rows.child(
                super::text(Type::Label, c.muted, facet.filtered().plural())
                    .px(S)
                    .pt(S),
            );
        }
        let here = opened.contains(&facet);
        let bar = id.clone();
        let word: SharedString = facet_word(filter, facet).into();
        let row_id = child(id, format!("fact:{}", facet.label()));
        let keyboard = heading_focus(id, facet, window, cx).tab_stop(true);
        let heading = keyboard.clone();
        let row = super::fold::header(row_id, word.clone(), here, |row| {
            row.child(super::text(Type::Strong, c.text, word))
        })
        .h(Density::Read.control())
        .px(S)
        .when(here, |row| row.bg(c.selected))
        .cursor_pointer()
        .on_click(move |_, window, cx| {
            if open_facts(&bar, cx).contains(&facet) {
                collapse(&bar, facet, &heading, window, cx);
            } else {
                let open = cx.default_global::<OpenFacts>();
                open.0.entry(bar.clone()).or_default().push(facet);
                window.refresh();
            }
        });
        let row = super::focus::tab_stop(row, &keyboard, super::focus::Ring::Border, window, cx);
        // Its hover is its layer's (`kit::surface`), chosen as the layer draws it.
        rows = rows.child(super::surface::hovered(row, true));
        if here {
            let block = if facet == Facet::Challenge {
                challenge(id, filter, values, on_change).into_any_element()
            } else if values.len() > LONG_VALUES {
                long_values(id, facet, filter, choices, on_change, cx)
            } else {
                values_block(id, facet, filter, values, on_change).into_any_element()
            };
            // The checkbox uses the heading's caret column. Keep the rest for the value and count.
            rows = rows.child(div().pl(S).pb(XS).child(block));
        }
    }
    // The menu scrolls its facts when the open ones are tall, with its bar in its own lane.
    let room = window.viewport_size().height * 0.6;
    div()
        .id(child(id, "facts"))
        .max_h(room)
        .overflow_y_scrollbar()
        .child(
            div()
                .pr(SCROLL_BAR_WIDTH)
                .child(rows.children(search_actions)),
        )
        .into_any_element()
}

/// A fact with more values than this shows them in a column of its own height that builds
/// only the rows in view (`long_values`): a spell's classes are the DM's words, so they can grow
/// with the spells.
const LONG_VALUES: usize = 40;

/// How many rows a long fact's column shows at once.
const LONG_ROWS: f32 = 10.0;

/// Each long fact's column scroll, by the bar's id and the fact, as the DM left it.
#[derive(Default)]
struct LongScrolls(std::collections::HashMap<(ElementId, Facet), gpui::UniformListScrollHandle>);

impl gpui::Global for LongScrolls {}

/// A long fact's values as check boxes in a column of `LONG_ROWS` rows that builds only the
/// rows in view (`uniform_column`); the menu shares `choices` with it, uncopied.
fn long_values(
    id: &ElementId,
    facet: Facet,
    filter: &Filter,
    choices: &Arc<Choices>,
    on_change: &Option<OnChange>,
    cx: &mut App,
) -> AnyElement {
    let handle = cx
        .default_global::<LongScrolls>()
        .0
        .entry((id.clone(), facet))
        .or_default()
        .clone();
    let count = choices.get(&facet).map_or(0, Vec::len);
    let list_id = child(id, format!("values:{}", facet.label()));
    let (id, filter, choices, on_change) = (
        id.clone(),
        filter.clone(),
        choices.clone(),
        on_change.clone(),
    );
    let row_height = Density::Read.control();
    let rows = move |range: std::ops::Range<usize>, _: &mut Window, _: &mut App| {
        let values = choices.get(&facet).map_or(&[][..], Vec::as_slice);
        values[range.start.min(values.len())..range.end.min(values.len())]
            .iter()
            .map(|(value, count)| {
                div().h(row_height).child(value_box(
                    &id,
                    facet,
                    &filter,
                    (value, *count),
                    &on_change,
                ))
            })
            .collect::<Vec<_>>()
    };
    div()
        .h(row_height * LONG_ROWS)
        .child(super::uniform_column(list_id, &handle, count, rows))
        .into_any_element()
}

/// One value's check box: `Underdark (12)`.
fn value_box(
    id: &ElementId,
    facet: Facet,
    filter: &Filter,
    (value, count): (&str, usize),
    on_change: &Option<OnChange>,
) -> Checkbox {
    let label = facet.label();
    let chosen = value.to_owned();
    Checkbox::new(
        child(id, format!("value:{label}:{value}")),
        value.to_owned(),
        filter.is_chosen(facet, value),
    )
    // Offer the full label even when a long list needs its own scrollbar.
    .counted(count, MENU_WIDTH - S - SCROLL_BAR_WIDTH)
    .name(format!("Filter {label}: {value}"))
    .on_click(press(filter, on_change, move |filter| {
        filter.toggle(facet, &chosen)
    }))
}

/// A fact's values as check boxes: `Underdark (12)`.
fn values_block(
    id: &ElementId,
    facet: Facet,
    filter: &Filter,
    values: &[(String, usize)],
    on_change: &Option<OnChange>,
) -> gpui::Div {
    let mut block = v_flex();
    for (value, count) in values {
        block = block.child(value_box(id, facet, filter, (value, *count), on_change));
    }
    block
}

/// Two rows of challenge ratings, the lowest and the highest. A second press on a bound removes
/// it.
fn challenge(
    id: &ElementId,
    filter: &Filter,
    values: &[(String, usize)],
    on_change: &Option<OnChange>,
) -> gpui::Div {
    let mut block = v_flex().pl(ICON_SLOT).gap(XS);
    for (title, high) in [("Lowest", false), ("Highest", true)] {
        let bound = if high {
            filter.challenge.1
        } else {
            filter.challenge.0
        };
        let mut row = flex_row().flex_wrap().gap(XS);
        for (value, _) in values {
            let Some(number) = challenge_value(value) else {
                continue;
            };
            row = row.child(
                Button::quiet(child(id, format!("cr:{title}:{value}")), value.clone())
                    .density(Density::Scan)
                    .selected(bound == Some(number))
                    .name(format!("{title} CR {value}"))
                    .on_click(press(filter, on_change, move |filter| {
                        choose_bound(filter, high, number)
                    })),
            );
        }
        block = block.child(super::secondary_text(title)).child(row);
    }
    block
}
