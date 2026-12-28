use super::menu::Fitting;
use super::{Button, Checkbox, MenuButton, child};
use crate::gui::icons;
use crate::gui::kit::{flex_row, v_flex, wrapping_row};
use crate::gui::theme::{Density, ICON_SLOT, S, SCROLL_BAR_WIDTH, Type, XS, colors};
use gpui::{
    AnyElement, App, ElementId, IntoElement, ParentElement, RenderOnce, SharedString, Styled,
    Window, div, px,
};
use splat_content::content::creature_filter::{Facet, Filter, challenge_value};
use splat_content_ui::creature_filter::{
    chips, choose_challenge, facet_word, filter_word, range_words,
};
use std::rc::Rc;
use std::sync::Arc;

pub use splat_content::content::creature_filter::Choices;

type OnChange = Rc<dyn Fn(&Filter, &mut Window, &mut App)>;

const MENU_WIDTH: gpui::Pixels = px(280.0);

#[derive(IntoElement)]
pub struct FilterBar {
    host: Host,
    choices: Option<(ElementId, Arc<Choices>)>,
    beside: Option<AnyElement>,
    below: Option<AnyElement>,
    search_actions: Option<(AnyElement, usize)>,
    counts_help: Option<SharedString>,
    facts: &'static [Facet],
    entries: &'static str,
    keeps_room: bool,
}

impl FilterBar {
    pub fn new(
        id: impl Into<ElementId>,
        filter: &Filter,
        choices: impl FnOnce() -> Arc<Choices>,
        window: &Window,
        cx: &App,
    ) -> Self {
        Self::with_shortcuts(id, filter, choices, &[], window, cx)
    }

    /// Put frequent choices directly on the bar. Only the open menu asks for values.
    pub fn with_shortcuts(
        id: impl Into<ElementId>,
        filter: &Filter,
        choices: impl FnOnce() -> Arc<Choices>,
        shortcuts: &'static [Facet],
        window: &Window,
        cx: &App,
    ) -> Self {
        let id = id.into();
        let menus = shortcuts.iter().map(|facet| child(&id, facet.label()));
        let choices = std::iter::once(Self::menu_id(&id))
            .chain(menus)
            .find(|menu| super::menu::is_open(menu, window, cx))
            .map(|menu| (menu, choices()));
        Self {
            host: Host {
                id,
                filter: filter.clone(),
                shortcuts,
                fits: None,
                on_change: None,
            },
            choices,
            beside: None,
            below: None,
            search_actions: None,
            counts_help: None,
            facts: &Facet::ALL,
            entries: "creatures",
            keeps_room: false,
        }
    }

    properties! {
        counts_help(text),
        facts(&'static [Facet]),
        entries(&'static str),
        /// The button has the room of a count up to 9, so that a filter does not move `beside`.
        keeps_room(bool),
    }

    /// Controls in the line of the button. The chips then have the line under it.
    pub fn beside(mut self, controls: impl IntoElement) -> Self {
        self.beside = Some(controls.into_any_element());
        self
    }

    /// The line under the button also shows without a chip, and ends with `status`.
    pub fn below(mut self, status: impl IntoElement) -> Self {
        self.below = Some(status.into_any_element());
        self
    }

    pub fn search_actions(mut self, actions: impl IntoElement, count: usize) -> Self {
        self.search_actions = Some((actions.into_any_element(), count));
        self
    }

    /// The room that a line of `room` leaves beside a button with the room of its count.
    pub fn room_beside(room: gpui::Pixels, window: &Window) -> gpui::Pixels {
        room - trigger("filter", 0)
            .reserve_label(widest_trigger())
            .width(window)
            - XS
    }

    pub fn menu_id(id: &ElementId) -> ElementId {
        child(id, "menu")
    }

    properties! { in host: on_change(fn(&Filter)), }

    /// The highest rating that fits the party. The ratings then start with one press for it.
    pub fn fits(mut self, rating: Option<f64>) -> Self {
        self.host.fits = rating;
        self
    }
}

fn trigger(id: impl Into<ElementId>, count: usize) -> Button {
    Button::quiet(id, format!("{} {}", filter_word(count), icons::DOWN))
}

/// The room of a count of one digit: more leaves too little beside it in the narrowest list.
fn widest_trigger() -> String {
    format!("Filter (9) {}", icons::DOWN)
}

/// The bar's id, its filter and what hears a new one.
#[derive(Clone)]
struct Host {
    id: ElementId,
    filter: Filter,
    shortcuts: &'static [Facet],
    fits: Option<f64>,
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
        .of_line(label.to_owned())
        .fit()
}

pub(crate) fn remove_label(label: &str) -> String {
    format!("Remove filter {label}")
}

impl RenderOnce for FilterBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (host, filter) = (&self.host, &self.host.filter);
        let (search_actions, search_count) = self.search_actions.unzip();
        let facts = filter.count();
        let count = facts + search_count.unwrap_or_default();
        let mut trigger = trigger(child(&host.id, "button"), count)
            // Keep the trigger inside the bar so its frame clears the splitter.
            .selected(count > 0)
            .name(format!("Filter {}", self.entries));
        // With a filter on it has a fill, which needs its padding.
        if count == 0 {
            trigger = trigger.flush();
        }
        if self.keeps_room {
            trigger = trigger.reserve_label(widest_trigger());
        }
        if !host.shortcuts.is_empty() {
            trigger = trigger.compact();
        }
        let choices_for = |id: &ElementId| {
            let (menu, choices) = self.choices.as_ref()?;
            (id == menu).then_some(choices)
        };
        let menu_id = Self::menu_id(&host.id);
        let menu = choices_for(&menu_id).map(|choices| {
            let of = (choices, self.facts, self.entries);
            menu(host, of, self.counts_help.as_ref(), search_actions, window)
        });
        let trigger = MenuButton::fitting(menu_id, trigger, menu.unwrap_or_else(|| short(div())));
        let shortcuts = host.shortcuts.iter().map(|&facet| {
            let id = child(&host.id, facet.label());
            let label = if facet == Facet::Challenge {
                "CR"
            } else {
                facet.label()
            };
            let button = Button::quiet(child(&id, "button"), format!("{label} {}", icons::DOWN))
                .name(format!("Filter by {label}"))
                .compact();
            let body = choices_for(&id).map(|choices| {
                if !choices.contains_key(&facet) {
                    return short(super::secondary_text("No values to filter."));
                }
                let rows = values(
                    host.clone(),
                    facet,
                    choices.clone(),
                    self.counts_help.as_ref(),
                    window,
                    cx,
                );
                scroll(&id, div().w(MENU_WIDTH).max_w_full().child(rows), window)
            });
            MenuButton::fitting(id, button, body.unwrap_or_else(|| short(div())))
        });
        let mut chips: Vec<_> = chips(filter)
            .into_iter()
            .map(|(facet, value, label)| {
                let id = format!("chip:{facet:?}:{value}");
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
            let gap = if host.shortcuts.is_empty() { S } else { XS };
            return wrapping_row()
                .gap(gap)
                .child(trigger)
                .children(shortcuts)
                .children(chips);
        };
        let top = wrapping_row()
            .gap(XS)
            .child(trigger)
            .children(shortcuts)
            .child(controls);
        let bar = (!chips.is_empty() || self.below.is_some()).then(|| {
            let bar = wrapping_row().min_h(Density::Scan.control()).gap(XS);
            bar.children(chips).children(self.below)
        });
        v_flex().gap(XS).child(top).children(bar)
    }
}

fn menu(
    host: &Host,
    (choices, facts, entries): (&Arc<Choices>, &[Facet], &str),
    counts_help: Option<&SharedString>,
    search_actions: Option<AnyElement>,
    window: &Window,
) -> Fitting {
    let shown = |facet: &Facet| {
        facts.contains(facet) && !host.shortcuts.contains(facet) && choices.contains_key(facet)
    };
    let mut shown = Facet::ALL.into_iter().filter(shown).peekable();
    if search_actions.is_none() && shown.peek().is_none() {
        let words = super::secondary_text(format!("No {entries} to filter."));
        return short(div().p(S).child(words));
    }
    let mut rows = v_flex().w(MENU_WIDTH).max_w_full();
    let mut group = None;
    for facet in shown {
        if facts == Facet::ALL && group.replace(facet.filtered()) != Some(facet.filtered()) {
            let title = facet.filtered().plural();
            rows = rows.child(super::text(Type::Label, colors().muted, title).px(S).pt(S));
        }
        let (of, choices) = (host.clone(), choices.clone());
        let row_id = child(&host.id, format!("fact:{facet:?}"));
        let section = super::QuietSection::new(row_id, facet_word(&host.filter, facet))
            .open(facet == Facet::Challenge && facts != Facet::ALL);
        let help = counts_help.cloned();
        rows = rows.child(section.children_when_open(move |window, cx| {
            vec![values(of, facet, choices, help.as_ref(), window, cx)]
        }));
    }
    // The menu scrolls its facts when the open ones are tall, with its bar in its own lane.
    scroll(&host.id, rows.children(search_actions), window)
}

/// This needs no scroll.
fn short(content: impl IntoElement + 'static) -> Fitting {
    Box::new(|_, _| content.into_any_element())
}

fn scroll(id: &ElementId, rows: impl IntoElement, window: &Window) -> Fitting {
    let most = window.viewport_size().height * 0.7;
    let rows = super::scroll_column(child(id, "facts"), rows).fit();
    Box::new(move |_, room| {
        let rows = super::v_flex().max_h(most.min(room)).child(rows);
        rows.into_any_element()
    })
}

/// The values of one fact. A long list scrolls by itself and draws only the rows in view.
fn values(
    host: Host,
    facet: Facet,
    choices: Arc<Choices>,
    counts_help: Option<&SharedString>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    if facet == Facet::Challenge {
        return challenge(&host, &choices).into_any_element();
    }
    let scope = counts_help.map(|words| super::secondary_text(words.clone()).px(S).py(XS));
    let rows = v_flex().children(scope);
    let count = choices[&facet].len();
    let label = facet.label();
    let list_id = child(&host.id, format!("values:{facet:?}"));
    let make = move |i: usize| {
        let (value, count) = choices[&facet][i].clone();
        let id = child(&host.id, format!("value:{facet:?}:{value}"));
        Checkbox::new(id, value.clone(), host.filter.is_chosen(facet, &value))
            // Offer the full label even when a long list needs its own scrollbar.
            .counted(count, MENU_WIDTH - S - SCROLL_BAR_WIDTH)
            .name(format!("Filter {label}: {value}"))
            .on_click(host.press(move |filter| filter.toggle(facet, &value)))
    };
    if count <= 40 {
        return rows.children((0..count).map(make)).into_any_element();
    }
    let new = |_: &mut Window, _: &mut gpui::Context<_>| gpui::UniformListScrollHandle::default();
    let handle = window.use_keyed_state(list_id.clone(), cx, new);
    let height = Density::Read.control();
    let row = move |i| div().h(height).child(make(i));
    let visible = move |range: std::ops::Range<usize>, _: &mut Window, _: &mut App| {
        range.map(&row).collect::<Vec<_>>()
    };
    let list = super::uniform_column(list_id, handle.read(cx), count, visible);
    rows.child(div().h(height * 10.).child(list))
        .into_any_element()
}

/// One press chooses a rating, and a press on another makes the range between them.
fn challenge(host: &Host, choices: &Choices) -> gpui::Div {
    let range = host.filter.challenge;
    let (low, high) = range;
    let values = choices[&Facet::Challenge].iter().filter_map(|(value, _)| {
        let number = challenge_value(value)?;
        let within = low.is_none_or(|low| low <= number) && high.is_none_or(|high| number <= high);
        let id = child(&host.id, format!("cr:{value}"));
        let button = Button::quiet(id, value.clone())
            .density(Density::Scan)
            .selected(range != (None, None) && within)
            .name(format!("Filter CR {value}"));
        Some(button.on_click(host.press(move |filter| choose_challenge(filter, number))))
    });
    let help = super::secondary_text("Choose one, or two for a range.");
    let row = flex_row().flex_wrap().gap(XS).children(values);
    let fits = host.fits.map(|most| {
        let own = (None, Some(most));
        let button = Button::quiet(child(&host.id, "cr:fits"), "Fits the party")
            .density(Density::Scan)
            .selected(range == own)
            .on_click(host.press(move |filter| {
                filter.challenge = if range == own { (None, None) } else { own };
            }));
        let words = format!("{}. Hides only what is too strong alone.", range_words(own));
        let words = super::secondary_text(words);
        v_flex().items_start().child(button).child(words)
    });
    let rows = v_flex().pl(ICON_SLOT).gap(XS).children(fits);
    rows.child(row).child(help)
}
