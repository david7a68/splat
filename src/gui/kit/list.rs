//! List rows (`design::row`, `two_line_row`): a fixed-height row with a hover fill, the selected
//! fill and mark when chosen (`selected_mark`), and a focus ring. Use `Row` for any list whose rows are chosen by a press
//! (Library entries, sessions, events); put the row's facts and actions in its `child`ren. A row's
//! actions go in one column `L` after its widest facts (`docs/design-system.md`, Action rows).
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

/// The mark of a row in a key list: [`Row::listed`] takes one, and only a key list makes it
/// (`Keys::listed`), with the arrows, Enter, the row keys and the row menu that come with it.
/// [`Listed::by_hand`] is the named way around, for a list whose keys another part owns; the
/// design lint counts it (`list-row-by-hand`).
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

    /// A listed row whose list is not a `kit::Keys` list: its keys belong to another part (a
    /// field's suggestions, a dialog's picker). Each use is a named exception in the allowlist.
    pub fn by_hand() -> Self {
        Self::made()
    }
}

/// A key list makes its menu after the page has built the row. Pass it through
/// any page wrappers (a tooltip, a heading or a gap) to the listed row itself.
/// Only layout builds the row. Nothing is kept between rows or frames.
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

/// A row of a list. Its name is its accessible name and the harness's name for it.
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
    /// The object the row opens, and whether the keyboard made it the active row: its card
    /// (`object`).
    object: Option<(super::link_card::Destination, bool)>,
    /// The entry a drag of the row carries, and what follows the pointer (`drags`).
    drag: Option<(super::drag::Entry, super::drag::Ghost)>,
}

impl Row {
    /// Room for a title and detail on one line. Keep the two insets, two gaps and
    /// space for the unsaved mark even when clean, so edits do not move rows.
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

    /// Its keyboard focus is this handle, which the caller keeps: a list that moves the
    /// keyboard from row to row (a DM screen tile's rows) focuses the row it chose.
    pub fn focus_handle(mut self, focus: &gpui::FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    properties! {
        /// Its height (default a `Scan` row). Use `Density::row()` or a run scale's row.
        height(Pixels),
        /// Its height is the least it takes: words that wrap make it taller (a path and a cause
        /// that must stay whole).
        grows,
        /// Its ring takes no room from its content: the ring's width is kept clear at its edge
        /// whether or not it shows, so the content does not move when the keyboard comes (a DM screen
        /// tile's rows, where Up and Down move the ring from row to row). Its content then starts
        /// [`STEADY_INSET`] in from its edge.
        steady,
    }

    /// A row of a [`super::key_list`] list: the list holds the keyboard and its one Tab stop, so
    /// the row takes no focus; the active row is the `selected` one. Only a key list gives the
    /// [`Listed`] it takes (`Keys::listed`), so a page's list of rows is a key list.
    pub fn listed(mut self, listed: Listed) -> Self {
        self.listed = Some(listed);
        self
    }

    /// Use the list's focus, menu and Enter action for a press on this row.
    /// Take the weak owner directly so rows built during layout can bind too.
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
        /// Its object has unsaved work or a kept draft: the row ends with the quiet mark
        /// ([`unsaved_mark`]). The caller asks the object's owner, the same answer its title and the
        /// leave question read.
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
    /// A pointer can preview any object. Pass the row number for keyboard
    /// previews, or None until the first arrow key in a search.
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
    /// A row of an entry that a drag takes elsewhere (`kit::drag::Entry`): into a note as its
    /// link, into an encounter as a creature. `None`: the row does not drag.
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
        // A listed row with no handle of its own takes no keyboard: its list moves the active
        // row (`kit::key_list`).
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

/// The mark of an object with unsaved work or a kept draft: the draft icon in the `unsaved`
/// tone, named `Unsaved` (`SaveWord::Unsaved`) for a screen reader and on hover, so the state is
/// not a colour alone. A list row ends with it ([`Row::unsaved`]), and the object's title shows
/// the same mark.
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

/// The selected state's mark: a bar at the start of a selected row, over its fill. The fill alone
/// differs from a hovered row's by little (faint words on it keep 4.5:1); the mark carries the
/// state. Every list row that is selected draws it, through [`selected_look`]; a fight's turn row
/// draws it beside its turn bar. The parent is `relative`.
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

/// A selected row's look: the selected fill and its mark ([`selected_mark`]). A row that is not
/// a [`Row`] (a fight's roster and setup rows) takes it here; the design lint bans a selected
/// fill written by hand on a page (`selected-fill`). The row is `relative`.
pub fn selected_look<E: Styled + ParentElement>(row: E) -> E {
    row.bg(colors().selected).child(selected_mark())
}

/// How far a [`Row::steady`] row's content starts in from its edge: its padding, with its ring's
/// room in it.
pub const STEADY_INSET: Pixels = S;

/// Space before a tree label. Use the same column for every sibling, even a
/// top-level leaf with no button of its own.
pub enum TreeRow {
    /// No fold column, as in a session outline or search results.
    Plain,
    /// A fold button inside the row, or its empty place for a leaf.
    Fold(Option<FoldHeading>),
}

impl TreeRow {
    /// Space before the content inside a full-width row.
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

    /// The button and label share the row's fill. Reserve the same slot and gap for a leaf.
    pub fn show(self, width: Pixels, depth: usize, row: impl FnOnce(Pixels) -> Row) -> AnyElement {
        // Use one step throughout the tree. Leave room for a name beside the draft mark
        // even at the deepest indent in a narrow pane.
        let room = Row::title_detail_width(width) - MIN_TARGET;
        let step = [M, S]
            .into_iter()
            .find(|&step| self.fitted_inset(Self::LEVELS, step) <= room)
            .unwrap_or(XS);
        let inset = self.fitted_inset(depth, step);
        self.inside(row(width - inset), depth, inset)
            .into_any_element()
    }

    /// Compact trees (inventory containers) always indent by S.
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

/// Keep the heading's words in the same column when folding is unavailable.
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

/// The title of a row, with optional marks for the search terms.
pub fn title(words: impl Into<SharedString>, selected: bool, terms: &[String]) -> gpui::Div {
    let ty = if selected { Type::Strong } else { Type::Body };
    if terms.is_empty() {
        super::text::one_line(ty, colors().text, words)
    } else {
        super::marked(ty, colors().text, words, terms)
    }
}

/// The content of a two-line row. Either line can include its own marks or controls.
pub fn two_lines(title: impl IntoElement, detail: impl IntoElement) -> gpui::Div {
    v_flex().min_w_0().flex_1().child(title).child(detail)
}

/// A detail that may start with a warning or error. Keep the icon whole while
/// the page fits or marks the words that follow it.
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

/// A row of a title (`Strong` when chosen) over a muted `Small` detail, both cut to one line.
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
