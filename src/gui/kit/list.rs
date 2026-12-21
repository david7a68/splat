use super::{FoldHeading, OnClick, button::element_name, target, v_flex};
use crate::gui::icons;
use crate::gui::theme::{
    Density, FOCUS_WIDTH, ICON_SLOT, L, M, MARK_WIDTH, MIN_TARGET, RADIUS_CONTROL, S, Type,
    TypeExt, XS, colors,
};
use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::*,
};

#[derive(Clone)]
pub struct Listed {
    tree: Option<TreeItem>,
    menu: Option<MenuSlot>,
}

#[derive(Clone, Copy)]
struct TreeItem {
    level: usize,
    open: Option<bool>,
}

impl Listed {
    pub(super) fn made() -> Self {
        Self::in_list(false, None)
    }

    pub(super) fn in_list(tree: bool, menu: Option<MenuSlot>) -> Self {
        Self {
            tree: tree.then_some(TreeItem {
                level: 1,
                open: None,
            }),
            menu,
        }
    }

    pub fn by_hand() -> Self {
        Self::made()
    }
}

#[derive(Clone, Default)]
pub(super) struct MenuSlot(std::rc::Rc<std::cell::Cell<Option<AnyElement>>>);

impl MenuSlot {
    pub fn attach(&self, row: AnyElement, menu: impl IntoElement) -> AnyElement {
        WithMenu {
            slot: self.clone(),
            row,
            menu: Some(menu.into_any_element()),
        }
        .into_any_element()
    }
}

struct WithMenu {
    slot: MenuSlot,
    row: AnyElement,
    menu: Option<AnyElement>,
}

impl gpui::Element for WithMenu {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, ()) {
        let outer = self.slot.0.replace(self.menu.take());
        let layout = self.row.request_layout(window, cx);
        let unused = self.slot.0.replace(outer);
        debug_assert!(unused.is_none(), "a menu needs a listed row");
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: gpui::Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.row.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: gpui::Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.row.paint(window, cx);
    }
}

#[derive(IntoElement)]
pub struct Row {
    id: ElementId,
    name: SharedString,
    height: Pixels,
    indent: Pixels,
    selected: bool,
    unsaved: bool,
    grows: bool,
    steady: bool,
    listed: Option<Listed>,
    children: Vec<AnyElement>,
    on_click: Option<OnClick>,
    focus: Option<gpui::FocusHandle>,
    object: Option<(super::link_card::Destination, bool)>,
    drag: Option<(super::drag::Entry, super::drag::Ghost)>,
}

impl Row {
    pub fn title_detail_width(width: Pixels) -> Pixels {
        width - S * 4.0 - MIN_TARGET
    }

    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            height: Density::Scan.row(),
            indent: Pixels::ZERO,
            selected: false,
            unsaved: false,
            grows: false,
            steady: false,
            listed: None,
            children: Vec::new(),
            on_click: None,
            focus: None,
            object: None,
            drag: None,
        }
    }

    pub fn focus_handle(mut self, focus: &gpui::FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    properties! {
        height(Pixels),
        grows,
        steady,
    }

    pub fn listed(mut self, listed: Listed) -> Self {
        self.listed = Some(listed);
        self
    }

    pub fn bind<V: 'static>(
        self,
        keys: &super::Keys<V>,
        at: usize,
        owner: gpui::WeakEntity<V>,
    ) -> Self {
        let keys = keys.clone();
        self.listed(keys.listed()).on_click(move |_, window, cx| {
            let _ = owner.update(cx, |view, cx| keys.act(view, at, window, cx));
        })
    }

    properties! {
        selected(bool),
        unsaved(bool),
    }

    event_handler!(on_click(&gpui::ClickEvent));
}

impl ParentElement for Row {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Row {
    pub fn object(
        mut self,
        to: Option<super::link_card::Destination>,
        list: &super::KeyList,
        row: Option<usize>,
        window: &Window,
    ) -> Self {
        self.object = to.map(|to| {
            (
                to,
                row.is_some_and(|at| list.keyboard_row(window) == Some(at)),
            )
        });
        self
    }
}

impl Row {
    pub fn drags(mut self, drag: Option<(super::drag::Entry, super::drag::Ghost)>) -> Self {
        self.drag = drag;
        self
    }
}

impl RenderOnce for Row {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let menu = self
            .listed
            .as_ref()
            .and_then(|listed| listed.menu.as_ref())
            .and_then(|slot| slot.0.take());
        let hover = super::surface::row_hover(super::surface::current(cx));
        let card = self.object.map(|(to, keyboard)| {
            let to = super::link_card::Subject::Link(to);
            let drawn = super::link_card::prepare(&self.id, &to, keyboard, window, cx);
            (to, drawn)
        });
        let mut row = div()
            .id(self.id.clone())
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .when(self.grows, |row| row.min_h(self.height))
            .when(!self.grows, |row| row.h(self.height))
            .flex_none()
            .pl(S + self.indent)
            .pr(S)
            .gap(S)
            .rounded(RADIUS_CONTROL)
            .when(self.steady, |row| {
                row.px(S - FOCUS_WIDTH)
                    .border(FOCUS_WIDTH)
                    .border_color(gpui::transparent_black())
            })
            .relative()
            .when(menu.is_none() && self.selected, selected_look)
            .aria_label(self.name.clone())
            .aria_selected(self.selected)
            .children(self.children)
            .when(self.unsaved, |row| {
                row.child(unsaved_mark(ElementId::NamedChild(
                    std::sync::Arc::new(self.id.clone()),
                    "unsaved".into(),
                )))
            })
            .when(menu.is_none() && !self.selected, |row| {
                row.hover(move |s| s.bg(hover))
            });
        row = match &self.listed {
            Some(Listed {
                tree: Some(item), ..
            }) => row
                .role(gpui::Role::TreeItem)
                .aria_level(item.level)
                .when_some(item.open, |row, open| row.aria_expanded(open)),
            Some(_) => row.role(gpui::Role::ListBoxOption),
            None => row.role(gpui::Role::Button),
        };
        let focus = match self.focus {
            Some(focus) => Some(focus),
            None if self.listed.is_none() => Some(super::focus::own_handle(&self.id, window, cx)),
            None => None,
        };
        if let Some(focus) = focus {
            let focus = focus.tab_stop(true);
            let ring = if self.steady {
                super::focus::Ring::Edge
            } else {
                super::focus::Ring::Border
            };
            row = super::focus::tab_stop(row, &focus, ring, window, cx);
        }
        if let Some(on_click) = self.on_click {
            row = row
                .cursor_pointer()
                .on_click(move |event, window, cx| on_click(event, window, cx));
        }
        let mut row = super::drag::source(row, self.drag);
        if let Some((to, drawn)) = card {
            row = super::link_card::hook(row, self.id.clone(), self.id.clone(), to, &drawn)
                .children(super::link_card::layer(&drawn, None, false));
        }
        let row = target(row, self.name.clone());
        let row = target(row, element_name(&self.id));
        let Some(menu) = menu else {
            return row.into_any_element();
        };
        // Keep the menu out of the row's press, drag and link preview targets.
        super::h_flex()
            .relative()
            .w_full()
            .rounded(RADIUS_CONTROL)
            .when(self.selected, selected_look)
            .when(!self.selected, |line| line.hover(move |s| s.bg(hover)))
            .child(div().flex_1().min_w_0().child(row))
            .child(menu)
            .into_any_element()
    }
}

pub fn unsaved_mark(id: impl Into<ElementId>) -> gpui::Stateful<gpui::Div> {
    use super::WithTooltip as _;
    let word = crate::design::save_row::SaveWord::Unsaved.words();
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

pub const STEADY_INSET: Pixels = S;

pub enum TreeRow {
    Plain,
    Fold(Option<FoldHeading>),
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

    pub fn show(self, width: Pixels, depth: usize, row: impl FnOnce(Pixels) -> Row) -> AnyElement {
        let room = Row::title_detail_width(width) - MIN_TARGET;
        let step = [M, S]
            .into_iter()
            .find(|&step| self.fitted_inset(Self::LEVELS, step) <= room)
            .unwrap_or(XS);
        let inset = self.fitted_inset(depth, step);
        self.inside(row(width - inset), depth, inset)
            .into_any_element()
    }

    pub fn compact(self, row: Row, depth: usize) -> Row {
        let inset = self.fitted_inset(depth, S);
        self.inside(row, depth, inset)
    }

    fn inside(self, mut row: Row, depth: usize, inset: Pixels) -> Row {
        if let Self::Fold(fold) = self {
            if let Some(Listed {
                tree: Some(item), ..
            }) = &mut row.listed
            {
                item.level = depth + 1;
                item.open = fold.as_ref().map(FoldHeading::open);
            }
            let slot = div()
                .w(inset - S)
                .pl(inset - S - MIN_TARGET)
                .flex_none()
                .children(fold.map(FoldHeading::in_row));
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
