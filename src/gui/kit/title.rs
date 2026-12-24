//! The header of a page. A page hands in values. The part draws them in one line of one height, with
//! the rule under it at one place.
use crate::design;
use crate::gui::kit::{
    self, Button, Dropdown, MenuButton, MenuItem, Segmented, Switch, WithTooltip as _, flex_row,
    message::MessageAction,
    status::{ICON_WIDTH, Status, StatusLink},
    v_flex, wrapping_row,
};
use crate::gui::theme::{Density, L, LINE_GAP, M, S, Type, XS, colors};
use gpui::{
    AnyElement, App, Div, IntoElement, ParentElement, Pixels, SharedString, Styled, Window, div,
    prelude::*, px,
};
use std::fmt::Debug;

/// A control in a header: a button, a link that names a state, or a control that opens a layer.
pub enum Part {
    Button(Button),
    Link(StatusLink),
    Menu(Box<MenuButton>),
}

impl From<Button> for Part {
    fn from(button: Button) -> Self {
        Self::Button(button)
    }
}

impl From<StatusLink> for Part {
    fn from(link: StatusLink) -> Self {
        Self::Link(link)
    }
}

impl From<MenuButton> for Part {
    fn from(menu: MenuButton) -> Self {
        Self::Menu(Box::new(menu))
    }
}

impl Part {
    fn map_button(self, map: impl FnOnce(Button) -> Button) -> Self {
        match self {
            Self::Button(button) => Self::Button(map(button)),
            Self::Menu(menu) => menu.map_button(map).into(),
            link => link,
        }
    }

    fn new_key(self, window: &mut Window, cx: &mut App) -> Self {
        match self {
            Self::Button(button) => Self::Button(button.new_key(window, cx)),
            Self::Menu(menu) => menu.new_key(window, cx).into(),
            link => link,
        }
    }

    /// The icon of a state alone. The words go into the hint.
    fn brief(self) -> Self {
        match self {
            Self::Link(link) => Self::Link(link.brief()),
            Self::Menu(menu) => menu.brief().into(),
            button => button,
        }
    }

    fn width(&self, window: &Window) -> Pixels {
        match self {
            Self::Button(button) => button.width(window),
            Self::Link(link) => link.width(window),
            Self::Menu(menu) => menu.width(window),
        }
    }

    /// The part of the width that [`Self::brief`] takes away.
    fn words_width(&self, window: &Window) -> Pixels {
        match self {
            Self::Button(_) => px(0.0),
            Self::Link(link) => link.words_width(window),
            Self::Menu(menu) => menu.words_width(window),
        }
    }

    fn draw(self) -> AnyElement {
        match self {
            Self::Button(button) => button.into_any_element(),
            Self::Link(link) => link.into_any_element(),
            Self::Menu(menu) => menu.into_any_element(),
        }
    }
}

/// How much of a header shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shown {
    /// The quiet buttons beside the main act. The others are in the `⋯` menu.
    quiet: usize,
    count: bool,
    sign_words: bool,
    tab_row: bool,
}

impl Shown {
    /// The next part to give up: the last quiet button first, the words of a state last.
    fn less(self) -> Option<Self> {
        let mut less = self;
        if self.quiet > 0 {
            less.quiet -= 1;
        } else if self.count {
            less.count = false;
        } else if self.tab_row {
            less.tab_row = false;
        } else if self.sign_words {
            // The words of a switch and of the news too.
            less.sign_words = false;
        } else {
            return None;
        }
        Some(less)
    }
}

/// The most that the menu of the scope takes.
const SCOPE_MAX: Pixels = px(280.0);
/// The room that the words of the news have at least, else the icon stands alone.
const NEWS_LEAST: Pixels = px(96.0);

struct Scope {
    menu: AnyElement,
    least: Pixels,
    whole: Pixels,
}

pub struct Header {
    name: SharedString,
    title: Option<(AnyElement, Pixels)>,
    scope: Option<Scope>,
    tabs: Option<Segmented>,
    count: Option<SharedString>,
    status: Vec<Part>,
    switch: Option<Switch>,
    news: Option<Status>,
    quiet: Vec<Part>,
    main: Option<Part>,
    more: Vec<MenuItem>,
}

impl Header {
    pub fn new(name: impl Into<SharedString>) -> Self {
        Self {
            name: name.into(),
            title: None,
            scope: None,
            tabs: None,
            count: None,
            status: Vec::new(),
            switch: None,
            news: None,
            quiet: Vec::new(),
            main: None,
            more: Vec::new(),
        }
    }

    /// A control in place of the name, and its width.
    pub fn title(mut self, title: impl IntoElement, width: Pixels) -> Self {
        self.title = Some((title.into_any_element(), width));
        self
    }

    /// What the page shows: a menu directly after the name. When every other part gave way, it
    /// gets as narrow as `least`, and its words are cut.
    pub fn scope<K: PartialEq + Debug + 'static>(
        mut self,
        menu: Option<Dropdown<K>>,
        least: Pixels,
        window: &Window,
    ) -> Self {
        self.scope = menu.map(|menu| {
            let whole = menu.whole_width(window).clamp(least, SCOPE_MAX);
            let menu = menu.one_line().into_any_element();
            Scope { menu, least, whole }
        });
        self
    }

    /// A picker of what the page shows, directly after the name. It keeps its width.
    pub fn picker(mut self, picker: Option<impl IntoElement>, width: Pixels) -> Self {
        self.scope = picker.map(|picker| Scope {
            menu: picker.into_any_element(),
            least: width,
            whole: width,
        });
        self
    }

    /// The views of the page.
    pub fn tabs(mut self, tabs: Segmented) -> Self {
        self.tabs = Some(tabs);
        self
    }

    /// A few plain words about what the page holds. A narrow header leaves them out.
    pub fn count(mut self, words: Option<impl Into<SharedString>>) -> Self {
        self.count = words.map(Into::into);
        self
    }

    pub fn status(mut self, sign: Option<impl Into<Part>>) -> Self {
        self.status.extend(sign.map(Into::into));
        self
    }

    /// A setting of the whole page. The narrowest header shows its mark alone.
    pub fn switch(mut self, switch: Option<Switch>) -> Self {
        self.switch = switch;
        self
    }

    /// What work in the background says now. It has the room that the other parts leave, so new
    /// words never move a control. The hint always has all the words.
    pub fn news(mut self, news: Status) -> Self {
        self.news = Some(news);
        self
    }

    /// An act beside the main one. A header has two at most; a button goes into the `⋯` menu when
    /// the room ends, and a button with a layer stays.
    pub fn quiet(mut self, act: impl Into<Part> + MessageAction) -> Self {
        self.quiet
            .push(act.into().map_button(|button| button.framed(false)));
        debug_assert!(self.quiet.len() <= 2, "a header has two quiet acts");
        self
    }

    /// The act that the DM came to do. Ctrl+N presses it, unless the page gave the key away.
    pub fn main(mut self, act: impl Into<Part> + MessageAction) -> Self {
        self.main = Some(act.into().map_button(|button| button.framed(true)));
        self
    }

    /// A rare act, in the `⋯` menu.
    pub fn more(mut self, item: impl Into<MenuItem>) -> Self {
        self.more.push(item.into());
        self
    }

    /// Call it while the page is built: it names the act of Ctrl+N. `room` is the page's width.
    pub fn draw(mut self, room: Pixels, window: &mut Window, cx: &mut App) -> Div {
        self.main = self.main.map(|main| main.new_key(window, cx));
        let shown = self.fit(room, window);
        let news = self.news.map(|news| {
            let words = news.word.clone();
            let word = match shown.sign_words {
                true => words.clone(),
                false => Default::default(),
            };
            let line = kit::status(&Status { word, ..news }).id("page-news");
            let line = line.flex_1().truncate().with_tooltip(words.clone());
            kit::named_target(line, gpui::Role::Status, words)
        });
        let (title, _) = self.title.unwrap_or_else(|| {
            let words = kit::text(Type::Title, colors().text, self.name.clone());
            (words.truncate().into_any_element(), px(0.0))
        });
        let beside = match self.tabs.is_some() || self.switch.is_some() {
            true => Type::Body,
            false => Type::Title,
        };
        let baseline = |ty| kit::measure::baseline(window, ty);
        let count = self.count.filter(|_| shown.count);
        let facts = flex_row()
            .relative()
            .top(baseline(beside) - baseline(Type::Small))
            .map(|facts| match news.is_some() {
                true => facts.flex_1().min_w_0(),
                false => facts.flex_none(),
            })
            .items_center()
            .gap(S)
            .children(count.map(|words| kit::secondary_text(words).whitespace_nowrap()))
            .children(self.status.into_iter().map(|sign| match shown.sign_words {
                true => sign.draw(),
                false => sign.brief().draw(),
            }))
            .children(news);
        let switch = self.switch.map(|switch| match shown.sign_words {
            true => switch,
            false => switch.brief(),
        });
        let tabs = self.tabs.map(|row| row.listed(!shown.tab_row));
        let title = div().min_w_0().child(title);
        let title = title.when(self.scope.is_some(), |title| title.flex_none());
        let scope = self.scope.map(|scope| {
            let menu = div().w(scope.whole).min_w(scope.least);
            menu.child(scope.menu)
        });
        let left = flex_row()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(M)
            .child(title)
            .children(scope)
            .children(tabs)
            .children(switch.map(|switch| div().flex_none().child(switch)))
            .child(facts);

        let mut buttons = shown.quiet;
        let (mut quiet, mut items) = (Vec::new(), Vec::new());
        for act in self.quiet {
            match act {
                Part::Button(button) if buttons == 0 => items.push(button.into()),
                act => {
                    buttons -= usize::from(matches!(act, Part::Button(_)));
                    quiet.push(act.draw());
                }
            }
        }
        items.extend(self.more);
        let more = (!items.is_empty()).then(|| {
            let id = |part: &str| SharedString::from(format!("{part}-{}", self.name));
            let menu = MenuButton::more(id("page-more"), id("page-more-button"), &self.name);
            items.into_iter().fold(menu, MenuButton::item)
        });
        let right = flex_row()
            .flex_none()
            .items_center()
            .gap(S)
            .children(quiet)
            .children(self.main.map(Part::draw))
            .children(more);
        let row = flex_row()
            .relative()
            .w_full()
            .h(Density::Scan.control())
            .items_center()
            .gap(L)
            .child(kit::layer::room_start(px(0.0)))
            .child(left)
            .child(right)
            .child(kit::layer::room_end());
        kit::target(ruled(row), "Page header")
    }

    /// The most that `room` can show in one line. Below that, the title is cut.
    fn fit(&self, room: Pixels, window: &Window) -> Shown {
        let title = match &self.title {
            Some((_, width)) => *width,
            None => kit::measure::width(window, Type::Title, &self.name),
        };
        let scope = self.scope.as_ref().map_or(px(0.0), |scope| M + scope.whole);
        let count = self.count.as_ref();
        let count = count.map(|words| kit::measure::width(window, Type::Small, words));
        let signs = self.status.iter().map(|sign| {
            let width = sign.width(window);
            (width, width - sign.words_width(window))
        });
        let signs: Vec<_> = signs.collect();
        let switch = self.switch.as_ref().map(|switch| {
            let width = switch.width(window);
            (width, width - switch.words_width(window))
        });
        // Its room does not come from its words, so new words never change the row.
        let icon = ICON_WIDTH + XS;
        let news = self.news.as_ref().map(|_| (icon + NEWS_LEAST, icon));
        let row = self.tabs.as_ref().map(|row| row.width(window));
        let list = self.tabs.as_ref().map(|row| row.list_width(window));
        let is_button = |act: &&Part| matches!(act, Part::Button(_));
        let width = |act: &Part| act.width(window);
        let quiet: Vec<_> = self.quiet.iter().filter(is_button).map(width).collect();
        let layers = self.quiet.iter().filter(|act| !is_button(act));
        let fixed: Vec<_> = layers.chain(&self.main).map(width).collect();

        let line = |parts: Vec<Pixels>| -> Pixels {
            let gaps = S * parts.len().saturating_sub(1) as f32;
            parts.into_iter().sum::<Pixels>() + gaps
        };
        let needs = |shown: Shown| {
            let tabs = if shown.tab_row { row } else { list };
            let sign = |&(words, icon)| if shown.sign_words { words } else { icon };
            let count = count.filter(|_| shown.count).into_iter();
            let signs = signs.iter().chain(&news).map(sign);
            let facts = line(count.chain(signs).collect());
            let switch = switch.as_ref().map_or(px(0.0), |switch| M + sign(switch));
            let more = !self.more.is_empty() || shown.quiet < quiet.len();
            let more = more.then_some(kit::IconButton::SIZE);
            let quiet = quiet[..shown.quiet].iter();
            let acts = line(quiet.chain(&fixed).copied().chain(more).collect());
            let tabs = tabs.map_or(px(0.0), |width| M + width);
            title + scope + tabs + switch + M + facts + L + acts
        };
        let mut shown = Shown {
            quiet: quiet.len(),
            count: count.is_some(),
            sign_words: !signs.is_empty() || switch.is_some() || news.is_some(),
            tab_row: row.is_some(),
        };
        while needs(shown) > room
            && let Some(less) = shown.less()
        {
            shown = less;
        }
        shown
    }
}

fn ruled(row: Div) -> Div {
    v_flex()
        .w_full()
        .flex_none()
        .child(row)
        .child(kit::target(kit::rule().mt(LINE_GAP), "Page header rule"))
        .child(kit::gap(L))
}

pub struct Action(AnyElement);

impl<T: IntoElement> From<T> for Action {
    fn from(control: T) -> Self {
        Self(control.into_any_element())
    }
}

/// The header of a session while it records or while its form is open. It can take more lines.
pub fn header(heading: Div, actions: Vec<Action>) -> Div {
    framed(wrapping_row(), heading, actions)
}

/// A header that stays on one line: the heading gives way before the actions.
pub fn header_line(heading: Div, actions: Vec<Action>) -> Div {
    framed(kit::h_flex(), heading, actions)
}

fn framed(row: Div, heading: Div, actions: Vec<Action>) -> Div {
    let mut row = row.min_h(Density::Scan.control()).gap_y(XS).child(heading);
    if !actions.is_empty() {
        row = row.gap_x(L).child(action_group(actions));
    }
    ruled(row)
}

pub fn action_group(actions: Vec<Action>) -> Div {
    wrapping_row()
        .flex_none()
        .max_w_full()
        .gap(px(design::ACTION_GAP))
        .children(actions.into_iter().map(|action| action.0))
}

#[cfg(test)]
mod tests {
    use super::Shown;

    #[test]
    fn a_header_gives_up_its_quiet_acts_first_and_the_words_of_a_state_last() {
        let mut shown = Shown {
            quiet: 2,
            count: true,
            sign_words: true,
            tab_row: true,
        };
        let mut steps = Vec::new();
        while let Some(less) = shown.less() {
            steps.push((less.quiet, less.count, less.tab_row, less.sign_words));
            shown = less;
        }
        let expected = [
            (1, true, true, true),
            (0, true, true, true),
            (0, false, true, true),
            (0, false, false, true),
            (0, false, false, false),
        ];
        assert_eq!(steps, expected);
    }
}
