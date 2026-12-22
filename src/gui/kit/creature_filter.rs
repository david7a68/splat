use super::{Button, Checkbox, MenuButton};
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

#[derive(IntoElement)]
pub struct FilterBar {
    host: Host,
    choices: Option<Arc<Choices>>,
    beside: Option<AnyElement>,
    below: Option<AnyElement>,
    search_actions: Option<(AnyElement, usize)>,
    facts: &'static [Facet],
    entries: &'static str,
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
            host: Host {
                id,
                filter: filter.clone(),
                on_change: None,
            },
            choices,
            beside: None,
            below: None,
            search_actions: None,
            facts: &Facet::ALL,
            entries: "creatures",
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

    properties! { in host: on_change(fn(&Filter)), }
}

fn child(id: &ElementId, name: impl Into<SharedString>) -> ElementId {
    (id.clone(), name).into()
}

/// The bar's id, its filter and what hears a new one.
#[derive(Clone)]
struct Host {
    id: ElementId,
    filter: Filter,
    on_change: Option<OnChange>,
}

impl Host {
    fn press(
        &self,
        change: impl Fn(&mut Filter) + 'static,
    ) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
        let (filter, on_change) = (self.filter.clone(), self.on_change.clone());
        move |_, window, cx| {
            let mut next = filter.clone();
            change(&mut next);
            if let Some(on_change) = &on_change {
                on_change(&next, window, cx);
            }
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
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let (host, filter) = (&self.host, &self.host.filter);
        let (search_actions, search_count) = self.search_actions.unzip();
        let facts = filter.count();
        let count = facts + search_count.unwrap_or_default();
        let words = format!("{} {}", filter_word(count), icons::DOWN);
        let mut trigger = Button::quiet(child(&host.id, "button"), words)
            // Keep the trigger inside the bar so its frame clears the splitter.
            .selected(count > 0)
            .name(format!("Filter {}", self.entries));
        if self.beside.is_some() {
            trigger = trigger.reserve_label(format!("Filter (99) {}", icons::DOWN));
        }
        let menu = self.choices.as_ref().map(|choices| {
            let of = (choices, self.facts, self.entries);
            menu(host, of, search_actions, window)
        });
        let menu_id = Self::menu_id(&host.id);
        let trigger = MenuButton::popover(menu_id, trigger, div().children(menu));
        let mut chips: Vec<_> = chips(filter)
            .into_iter()
            .map(|(facet, value, label)| {
                let id = format!("chip:{}:{value}", facet.label());
                let off = host.press(move |filter| filter.toggle(facet, &value));
                chip(child(&host.id, id), &label).on_click(off)
            })
            .collect();
        if filter.challenge != (None, None) {
            let off = host.press(|filter| filter.challenge = (None, None));
            let label = range_words(filter.challenge);
            chips.push(chip(child(&host.id, "chip:challenge"), &label).on_click(off));
        }
        if facts > 1 {
            let clear = Button::quiet(child(&host.id, "clear"), "Clear filters");
            chips.push(clear.on_click(host.press(|filter| *filter = Filter::default())));
        }
        let Some(controls) = self.beside else {
            return wrapping_row().gap(S).child(trigger).children(chips);
        };
        let top = wrapping_row().gap(XS).child(trigger).child(controls);
        let bar = wrapping_row().min_h(Density::Scan.control()).gap(XS);
        let bar = bar.children(chips).children(self.below);
        v_flex().gap(XS).child(top).child(bar)
    }
}

fn menu(
    host: &Host,
    (choices, facts, entries): (&Arc<Choices>, &[Facet], &str),
    search_actions: Option<AnyElement>,
    window: &Window,
) -> AnyElement {
    let shown = |facet: &Facet| facts.contains(facet) && choices.contains_key(facet);
    let mut shown = Facet::ALL.into_iter().filter(shown).peekable();
    if search_actions.is_none() && shown.peek().is_none() {
        let words = super::secondary_text(format!("No {entries} to filter."));
        return div().p(S).child(words).into_any_element();
    }
    let mut rows = v_flex().w(MENU_WIDTH).max_w_full();
    let mut group = None;
    for facet in shown {
        if facts == Facet::ALL && group.replace(facet.filtered()) != Some(facet.filtered()) {
            let title = facet.filtered().plural();
            rows = rows.child(super::text(Type::Label, colors().muted, title).px(S).pt(S));
        }
        let (of, choices) = (host.clone(), choices.clone());
        let row_id = child(&host.id, format!("fact:{}", facet.label()));
        let section = super::QuietSection::new(row_id, facet_word(&host.filter, facet));
        rows = rows
            .child(section.children_when_open(move |window, cx| {
                vec![values(of, facet, choices, window, cx)]
            }));
    }
    // The menu scrolls its facts when the open ones are tall, with its bar in its own lane.
    let rows = rows.children(search_actions);
    div()
        .id(child(&host.id, "facts"))
        .max_h(window.viewport_size().height * 0.6)
        .overflow_y_scrollbar()
        .child(div().pr(SCROLL_BAR_WIDTH).child(rows))
        .into_any_element()
}

/// The values of one fact. A long list scrolls by itself and draws only the rows in view.
fn values(
    host: Host,
    facet: Facet,
    choices: Arc<Choices>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    if facet == Facet::Challenge {
        return challenge(&host, &choices[&facet]).into_any_element();
    }
    let count = choices[&facet].len();
    let label = facet.label();
    let list_id = child(&host.id, format!("values:{label}"));
    let make = move |i: usize| {
        let (value, count) = choices[&facet][i].clone();
        let id = child(&host.id, format!("value:{label}:{value}"));
        Checkbox::new(id, value.clone(), host.filter.is_chosen(facet, &value))
            // Offer the full label even when a long list needs its own scrollbar.
            .counted(count, MENU_WIDTH - S - SCROLL_BAR_WIDTH)
            .name(format!("Filter {label}: {value}"))
            .on_click(host.press(move |filter| filter.toggle(facet, &value)))
    };
    if count <= 40 {
        return v_flex().children((0..count).map(make)).into_any_element();
    }
    let new = |_: &mut Window, _: &mut gpui::Context<_>| gpui::UniformListScrollHandle::default();
    let handle = window.use_keyed_state(list_id.clone(), cx, new);
    let height = Density::Read.control();
    let row = move |i| div().h(height).child(make(i));
    let rows = move |range: std::ops::Range<usize>, _: &mut Window, _: &mut App| {
        range.map(&row).collect::<Vec<_>>()
    };
    let list = super::uniform_column(list_id, handle.read(cx), count, rows);
    div().h(height * 10.).child(list).into_any_element()
}

fn challenge(host: &Host, values: &[(String, usize)]) -> gpui::Div {
    let (lowest, highest) = host.filter.challenge;
    let bound = |title, high, bound| {
        let values = values.iter().filter_map(|(value, _)| {
            let number = challenge_value(value)?;
            let id = child(&host.id, format!("cr:{title}:{value}"));
            let choose = host.press(move |filter| choose_bound(filter, high, number));
            let button = Button::quiet(id, value.clone())
                .density(Density::Scan)
                .selected(bound == Some(number))
                .name(format!("{title} CR {value}"));
            Some(button.on_click(choose))
        });
        let row = flex_row().flex_wrap().gap(XS).children(values);
        [super::secondary_text(title), row]
    };
    v_flex()
        .pl(ICON_SLOT)
        .gap(XS)
        .children(bound("Lowest", false, lowest))
        .children(bound("Highest", true, highest))
}
