use super::{
    FoldHeading,
    button::{Press, element_name},
    target, v_flex,
};
use crate::gui::icons;
use crate::gui::theme::{
    Density, FOCUS_WIDTH, ICON_SLOT, L, LIST_MEASURE, M, MARK_WIDTH, MIN_TARGET, RADIUS_CONTROL, S,
    Type, TypeExt, XS, colors,
};
use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::*,
};

type Stop = Option<(gpui::FocusHandle, bool)>;
type Draw = Box<dyn FnOnce(Stop, &mut Option<gpui::Div>) -> AnyElement>;

fn with_stop(row: gpui::Stateful<gpui::Div>, stop: Stop) -> gpui::Stateful<gpui::Div> {
    row.when_some(stop, |row, (focus, due)| {
        super::focus::tab_stop_due(row, &focus, super::focus::Ring::None, due)
    })
}

/// A list chooses its one Tab stop after it knows the visible rows. Keep the name
/// and the control together until then, even inside a tooltip or drag target.
pub struct Item {
    pub(super) name: Option<SharedString>,
    pub(super) draw: Draw,
}

impl Item {
    /// A row of controls that has no `Row` of its own.
    pub fn custom(name: impl Into<SharedString>, row: gpui::Stateful<gpui::Div>) -> Self {
        let name = name.into();
        let row = control_row(row)
            .role(gpui::Role::ListBoxOption)
            .aria_label(name.clone());
        Self {
            name: Some(name),
            draw: Box::new(move |stop, _| with_stop(row, stop).into_any_element()),
        }
    }

    /// A heading or message the arrows skip.
    pub fn heading(heading: impl IntoElement) -> Self {
        let heading = heading.into_any_element();
        Self {
            name: None,
            draw: Box::new(move |_, _| heading),
        }
    }
}

impl From<Row> for Item {
    fn from(row: Row) -> Self {
        row.wrap(std::convert::identity)
    }
}

/// What a row takes from its list.
#[derive(Clone)]
pub struct Listed {
    /// The level in a tree, and whether the branch is open.
    tree: Option<(usize, Option<bool>)>,
    menu: bool,
    /// The row whose button stands with no pointer on it, and the place of this row.
    open: OpenRow,
    at: Option<usize>,
    stop: Stop,
}

/// The list writes its row with the keyboard or an open menu here before the row is drawn.
pub(super) type OpenRow = std::rc::Rc<std::cell::Cell<Option<usize>>>;

impl Listed {
    pub(super) fn in_list(tree: bool, menu: bool, open: OpenRow) -> Self {
        let tree = tree.then_some((1, None));
        let at = None;
        Self {
            tree,
            menu,
            open,
            at,
            stop: None,
        }
    }

    /// A row of a list that does not use `Keys`.
    fn by_hand() -> Self {
        Self::in_list(false, false, OpenRow::default())
    }
}

enum Menu {
    Edge,
    OverWords,
    AfterContent(Option<AnyElement>),
}

#[derive(IntoElement)]
pub struct Row {
    press: Press,
    detail: Option<(SharedString, bool)>,
    height: Pixels,
    indent: Pixels,
    selected: bool,
    unsaved: bool,
    grows: bool,
    steady: bool,
    menu: Menu,
    picker: bool,
    listed: Option<Listed>,
    children: Vec<AnyElement>,
    object: Option<(super::link_card::Destination, bool)>,
    drag: Option<(super::drag::Entry, super::drag::Ghost)>,
    whole_note: Option<(super::drag::WholeNote, super::drag::Ghost)>,
}

impl Row {
    pub fn title_detail_width(width: Pixels) -> Pixels {
        width - S * 4.0 - MIN_TARGET
    }

    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>) -> Self {
        Self {
            press: Press::new(id, name, gpui::Role::Button),
            detail: None,
            height: Density::Scan.row(),
            indent: Pixels::ZERO,
            selected: false,
            unsaved: false,
            grows: false,
            steady: false,
            menu: Menu::Edge,
            picker: false,
            listed: None,
            children: Vec::new(),
            object: None,
            drag: None,
            whole_note: None,
        }
    }

    pub fn focus_handle(mut self, focus: &gpui::FocusHandle) -> Self {
        self.press.keyboard = Some(focus.clone());
        self
    }

    pub(super) fn in_picker(mut self, active: bool) -> Self {
        self.picker = true;
        self.listed(Listed::by_hand()).selected(active)
    }

    /// Put a tooltip or drag target around this row without taking its name or focus.
    pub fn wrap<E: IntoElement>(mut self, wrap: impl FnOnce(Self) -> E + 'static) -> Item {
        let name = self.press.name.clone();
        Item {
            name: Some(name),
            draw: Box::new(move |stop, button| {
                self.listed.get_or_insert_with(Listed::by_hand).stop = stop;
                if let Menu::AfterContent(slot) = &mut self.menu {
                    *slot = button
                        .take()
                        .map(|button| super::row_control(button.flex_none()).into_any_element());
                }
                wrap(self).into_any_element()
            }),
        }
    }

    pub fn bind<V: 'static>(
        self,
        keys: &super::Keys<V>,
        at: usize,
        owner: gpui::WeakEntity<V>,
    ) -> Self {
        let keys = keys.clone();
        let mut listed = keys.listed();
        listed.at = Some(at);
        self.listed(listed).on_click(move |_, window, cx| {
            let _ = owner.update(cx, |view, cx| keys.act(view, at, window, cx));
        })
    }

    properties! { height(Pixels), listed(Listed), grows, steady, selected(bool), unsaved(bool), }
    properties! { in press: on_click(fn(&gpui::ClickEvent)), }

    pub fn only_words(mut self, words: bool) -> Self {
        self.menu = if words { Menu::OverWords } else { Menu::Edge };
        self
    }

    /// A wide row can keep its menu next to content that takes its natural width.
    pub fn menu_after_content(mut self) -> Self {
        self.menu = Menu::AfterContent(None);
        self
    }

    /// Speech gets the full detail. Show a hint only if the row cut the words.
    pub fn detail(mut self, words: impl Into<SharedString>, cut: bool) -> Self {
        self.detail = Some((words.into(), cut));
        self
    }

    pub fn object(
        mut self,
        to: Option<super::link_card::Destination>,
        list: &super::KeyList,
        row: Option<usize>,
        window: &Window,
    ) -> Self {
        let keyboard = row.is_some() && list.keyboard_row(window) == row;
        self.object = to.map(|to| (to, keyboard));
        self
    }

    pub fn drags(mut self, drag: Option<(super::drag::Entry, super::drag::Ghost)>) -> Self {
        self.drag = drag;
        self
    }

    /// For a row that has no entry to drag.
    pub fn drags_note(
        mut self,
        drag: Option<(super::drag::WholeNote, super::drag::Ghost)>,
    ) -> Self {
        self.whole_note = drag;
        self
    }
}

impl ParentElement for Row {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Row {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let hover = if self.picker {
            colors().raised_hover
        } else {
            colors().hover
        };
        let id = self.press.id.clone();
        // Only words that can be cut may share the edge with a hidden menu button.
        let reserve = self.listed.as_ref().is_some_and(|listed| {
            let stands = listed.at.is_some() && listed.open.get() == listed.at;
            listed.menu && (!matches!(self.menu, Menu::OverWords) || self.unsaved || stands)
        });
        // The gap before an inline menu uses the same S as the right padding.
        let (right, inline) = match self.menu {
            Menu::AfterContent(Some(button)) => (Pixels::ZERO, Some(button)),
            _ if reserve => (S + super::IconButton::SIZE, None),
            _ => (S, None),
        };
        let mut row = super::h_flex()
            .id(id.clone())
            .w_full()
            .when(self.grows, |row| row.min_h(self.height))
            .when(!self.grows, |row| row.h(self.height))
            .flex_none()
            .pl(S + self.indent)
            .pr(right)
            .gap(S)
            .rounded(RADIUS_CONTROL)
            .when(self.steady, |row| {
                row.px(S - FOCUS_WIDTH)
                    .border(FOCUS_WIDTH)
                    .border_color(gpui::transparent_black())
            })
            .relative()
            .when(self.selected, selected_look)
            .when(!self.selected, |row| row.hover(move |s| s.bg(hover)))
            .aria_selected(self.selected)
            .when(self.picker && self.selected, |row| {
                row.aria_active_descendant()
            })
            .children(self.children)
            .child(super::on_prepaint(super::menu::passes))
            .when(self.unsaved, |row| {
                row.child(unsaved_mark((id.clone(), "unsaved")))
            })
            .children(inline);
        match self.detail {
            Some((words, true)) if self.picker => {
                row = super::tooltip::picker_row(row.aria_description(words.clone()), words);
            }
            Some((words, true)) => self.press.hint = Some(words),
            Some((words, false)) => row = row.aria_description(words),
            None => {}
        }
        if let Some(Listed { tree, stop, .. }) = &mut self.listed {
            row = with_stop(row, stop.take());
            self.press.role = gpui::Role::ListBoxOption;
            if let Some((level, open)) = *tree {
                self.press.role = gpui::Role::TreeItem;
                row = row
                    .aria_level(level)
                    .when_some(open, |row, open| row.aria_expanded(open));
            }
        }
        row = match self.drag {
            None => super::drag::source(row, self.whole_note),
            drag => super::drag::source(row, drag),
        };
        if let Some((to, keyboard)) = self.object {
            let to = super::link_card::Subject::Link(to);
            row = super::link_card::with_card(row, &id, to, keyboard, window, cx);
        }
        if self.steady {
            self.press.ring = super::focus::Ring::Edge;
        }
        if self.listed.is_none() || self.press.keyboard.is_some() {
            self.press.on(row, window, cx)
        } else {
            self.press.without_stop(row, false)
        }
    }
}

pub fn unsaved_mark(id: impl Into<ElementId>) -> gpui::Stateful<gpui::Div> {
    use super::WithTooltip as _;
    let word = crate::design::SaveWord::Unsaved.words();
    let id = id.into();
    let name = element_name(&id);
    let mark = div()
        .id(id)
        .flex_none()
        .ty(Type::Body)
        .text_color(colors().document.unsaved)
        .child(crate::gui::icons::DRAFT)
        .with_tooltip(word);
    // Found by its words, and by its id: a test tells the title's mark from a row's.
    target(super::named_target(mark, gpui::Role::Label, word), name)
}

/// Keep the same space for the bar as a Row, even before the list marks this result.
pub fn control_row<E: Styled>(row: E) -> E {
    row.relative().px(S)
}

pub fn selected_mark() -> gpui::Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .h_full()
        .w(MARK_WIDTH)
        .rounded(gpui::px(1.0))
        .bg(colors().selected_mark)
}

pub fn selected_look<E: Styled + ParentElement>(row: E) -> E {
    row.bg(colors().selected).child(selected_mark())
}

pub enum TreeRow {
    Plain,
    Fold(Option<Box<FoldHeading>>),
}

impl TreeRow {
    pub fn inset(&self, depth: usize) -> Pixels {
        self.fitted_inset(depth, M)
    }

    const LEVELS: usize = 6;

    fn fitted_inset(&self, depth: usize, step: Pixels) -> Pixels {
        let levels = depth.min(Self::LEVELS) as f32;
        match self {
            Self::Plain => S * levels,
            Self::Fold(_) => S + step * levels + MIN_TARGET + S,
        }
    }

    pub fn show(self, width: Pixels, depth: usize, row: impl FnOnce(Pixels) -> Row) -> Row {
        let room = Row::title_detail_width(width) - MIN_TARGET;
        let fits = self.fitted_inset(Self::LEVELS, S) <= room;
        let step = if fits { S } else { XS };
        let inset = self.fitted_inset(depth, step);
        self.inside(row(width - inset), depth, inset)
    }

    pub fn compact(self, row: Row, depth: usize) -> Row {
        let inset = self.fitted_inset(depth, S);
        self.inside(row, depth, inset)
    }

    fn inside(self, mut row: Row, depth: usize, inset: Pixels) -> Row {
        if let Self::Fold(fold) = self {
            if let Some(tree) = row.listed.as_mut().and_then(|listed| listed.tree.as_mut()) {
                *tree = (depth + 1, fold.as_ref().map(|fold| fold.open()));
            }
            let slot = div()
                .w(inset - S)
                .pl(inset - S - MIN_TARGET)
                .flex_none()
                .children(fold.map(|fold| fold.in_row()));
            row.children.insert(0, slot.into_any_element());
        } else {
            row.indent = inset;
        }
        row
    }
}

pub fn tree_heading(
    title: impl Into<SharedString>,
    count: usize,
    first: bool,
    fold: Option<FoldHeading>,
) -> AnyElement {
    let body = super::text::group_label(title, count);
    let place = div().pt(if first { XS } else { L }).pb(XS);
    match fold {
        Some(fold) => place.child(fold.child(body)),
        None => place.pl(ICON_SLOT).min_h(MIN_TARGET).child(body),
    }
    .into_any_element()
}

pub fn title(words: impl Into<SharedString>, selected: bool, terms: &[String]) -> gpui::Div {
    let ty = if selected { Type::Strong } else { Type::Body };
    if terms.is_empty() {
        super::text::one_line(ty, colors().text, words)
    } else {
        super::marked(ty, colors().text, words, terms)
    }
}

pub fn two_lines(title: impl IntoElement, detail: impl IntoElement) -> gpui::Div {
    v_flex().min_w_0().flex_1().child(title).child(detail)
}

/// Keep the actions beside the words, even when the row spans a wider pane.
pub fn with_actions(words: impl IntoElement, actions: impl IntoElement) -> gpui::Div {
    super::h_flex()
        .max_w(LIST_MEASURE)
        .gap(S)
        .child(div().min_w_0().child(words))
        .child(div().flex_none().child(actions))
}

pub fn detail(words: &str, line: impl FnOnce(&str, gpui::Hsla) -> gpui::Div) -> gpui::Div {
    let c = colors();
    let row = super::h_flex().gap(XS).min_w_0();
    if let Some(rest) = words.strip_prefix(icons::ERROR) {
        row.child(super::icon(icons::ERROR, Type::Small, c.result.error))
            .child(line(rest.trim_start(), c.result.error))
    } else if let Some(rest) = words.strip_prefix(icons::WARN) {
        row.child(super::icon(icons::WARN, Type::Small, c.result.warning))
            .child(line(rest.trim_start(), c.muted))
    } else {
        row.child(line(words, c.muted))
    }
}

pub fn two_line_row(
    id: impl Into<ElementId>,
    words: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    selected: bool,
) -> Row {
    let (words, detail) = (words.into(), detail.into());
    Row::new(id, format!("{words} · {detail}"))
        .height(Density::Glance.row())
        .selected(selected)
        .child(two_lines(
            title(words, selected, &[]),
            super::secondary_text(detail).truncate(),
        ))
}
