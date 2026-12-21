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

pub use splat_content::content::creature_filter::Choices;

type OnChange = Rc<dyn Fn(&Filter, &mut Window, &mut App)>;

const MENU_WIDTH: gpui::Pixels = px(280.0);

#[derive(Default)]
pub(super) struct State {
    open: std::collections::HashMap<ElementId, Vec<Facet>>,
    scroll: std::collections::HashMap<(ElementId, Facet), gpui::UniformListScrollHandle>,
}

fn heading_focus(bar: &ElementId, facet: Facet, window: &mut Window, cx: &mut App) -> FocusHandle {
    super::focus::own_handle(&child(bar, format!("fact:{}", facet.label())), window, cx)
}

fn collapse(
    bar: &ElementId,
    facet: Facet,
    heading: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(open) = super::layer::of(window, cx).filters.open.get_mut(bar) {
        open.retain(|f| *f != facet);
    }
    window.focus(heading, cx);
    window.refresh();
}

fn open_facts(id: &ElementId, window: &Window, cx: &mut App) -> Vec<Facet> {
    super::layer::of(window, cx)
        .filters
        .open
        .get(id)
        .cloned()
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
    facts: &'static [Facet],
    entries: &'static str,
    on_change: Option<OnChange>,
}

impl FilterBar {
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
        facts(&'static [Facet]),
        entries(&'static str),
    }

    pub fn beside(mut self, controls: impl IntoElement) -> Self {
        self.beside = Some(controls.into_any_element());
        self
    }

    pub fn below(mut self, status: impl IntoElement) -> Self {
        self.below = Some(status.into_any_element());
        self
    }

    pub fn search_actions(mut self, actions: impl IntoElement, count: usize) -> Self {
        self.search_actions = Some((actions.into_any_element(), count));
        self
    }

    pub fn menu_id(id: &ElementId) -> ElementId {
        child(id, "menu")
    }

    event_handler!(on_change(&Filter));
}

fn child(id: &ElementId, name: impl Into<SharedString>) -> ElementId {
    ElementId::NamedChild(Arc::new(id.clone()), name.into())
}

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
                        let last =
                            open_facts(&bar, window, cx)
                                .into_iter()
                                .rev()
                                .find_map(|open| {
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
    let opened = open_facts(id, window, cx);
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
            if open_facts(&bar, window, cx).contains(&facet) {
                collapse(&bar, facet, &heading, window, cx);
            } else {
                super::layer::of(window, cx)
                    .filters
                    .open
                    .entry(bar.clone())
                    .or_default()
                    .push(facet);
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
                long_values(id, facet, filter, choices, on_change, window, cx)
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

const LONG_VALUES: usize = 40;

const LONG_ROWS: f32 = 10.0;

fn long_values(
    id: &ElementId,
    facet: Facet,
    filter: &Filter,
    choices: &Arc<Choices>,
    on_change: &Option<OnChange>,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let handle = super::layer::of(window, cx)
        .filters
        .scroll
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
