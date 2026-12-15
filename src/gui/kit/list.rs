//! List rows (`design::row`, `two_line_row`): a fixed-height row with a hover fill, the selected
//! fill and mark when chosen (`selected_mark`), and a focus ring. Use `Row` for any list whose rows are chosen by a press
//! (Library entries, sessions, events); put the row's facts and actions in its `child`ren. A row's
//! actions go in one column `L` after its widest facts (`docs/design-system.md`, Action rows).
use super::{
    FoldHeading, IconButton, OnClick, button::element_name, h_flex, label, target, v_flex,
};
use crate::gui::theme::{
    Density, FOCUS_WIDTH, ICON_SLOT, L, MARK_WIDTH, MIN_TARGET, RADIUS_CONTROL, S, Type, TypeExt,
    XS, colors,
};
use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::*,
};

/// The mark of a row in a key list: [`Row::listed`] takes one, and only a key list makes it
/// (`Keys::listed`), with the arrows, Enter, the row keys and the row menu that come with it.
/// [`Listed::by_hand`] is the named way around, for a list whose keys another part owns; the
/// design lint counts it (`list-row-by-hand`).
#[derive(Clone, Copy)]
pub struct Listed(());

impl Listed {
    pub(super) fn made() -> Self {
        Self(())
    }

    /// A listed row whose list is not a `kit::Keys` list: its keys belong to another part (a
    /// field's suggestions, a dialog's picker). Each use is a named exception in the allowlist.
    pub fn by_hand() -> Self {
        Self(())
    }
}

/// A row of a list. Its name is its accessible name and the harness's name for it.
#[derive(IntoElement)]
pub struct Row {
    id: ElementId,
    name: SharedString,
    height: Pixels,
    selected: bool,
    unsaved: bool,
    grows: bool,
    steady: bool,
    listed: bool,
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
            selected: false,
            unsaved: false,
            grows: false,
            steady: false,
            listed: false,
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
    pub fn listed(mut self, _: Listed) -> Self {
        self.listed = true;
        self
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
    /// A row that opens an object (`to`): resting the pointer on it, or an arrow key making it
    /// the `active` row, shows the object's card (`kit::link_card`), as a link to it does.
    pub fn object(mut self, to: Option<super::link_card::Destination>, active: bool) -> Self {
        self.object = to.map(|to| (to, active));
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
        let card = self.object.map(|(to, active)| {
            let keyboard = active && window.last_input_was_keyboard();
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
            .px(S)
            .gap(S)
            .rounded(RADIUS_CONTROL)
            .when(self.steady, |row| {
                row.px(S - FOCUS_WIDTH)
                    .border(FOCUS_WIDTH)
                    .border_color(gpui::transparent_black())
            })
            .relative()
            .when(self.selected, selected_look)
            .aria_label(self.name.clone())
            .aria_selected(self.selected)
            .children(self.children)
            .when(self.unsaved, |row| {
                row.child(unsaved_mark(ElementId::NamedChild(
                    std::sync::Arc::new(self.id.clone()),
                    "unsaved".into(),
                )))
            })
            .when(!self.selected, |row| {
                let hover = super::surface::row_hover(super::surface::current(cx));
                row.hover(move |s| s.bg(hover))
            })
            .when(self.listed, |row| row.role(gpui::Role::ListBoxOption))
            .when(!self.listed, |row| row.role(gpui::Role::Button));
        // A listed row with no handle of its own takes no keyboard: its list moves the active
        // row (`kit::key_list`).
        let focus = match self.focus {
            Some(focus) => Some(focus),
            None if !self.listed => Some(super::focus::own_handle(&self.id, window, cx)),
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
        target(row, element_name(&self.id))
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
    /// A fold button beside the row, or its empty place for a leaf.
    Fold(Option<FoldHeading>),
    /// Space for an icon button inside a row and the gap after it.
    Icon,
}

impl TreeRow {
    /// Indent the label only, keeping the row's selection and trailing actions in place.
    pub fn inset(&self, depth: usize) -> Pixels {
        let indent = S * depth.min(6) as f32;
        match self {
            Self::Plain => indent,
            Self::Fold(_) => indent + MIN_TARGET,
            Self::Icon => indent + IconButton::SIZE + S,
        }
    }

    /// Indent the whole row. The caller receives the remaining width.
    pub fn show<E: IntoElement>(
        self,
        width: Pixels,
        depth: usize,
        row: impl FnOnce(Pixels) -> E,
    ) -> AnyElement {
        let inset = self.inset(depth);
        let row = row(width - inset);
        if let Self::Fold(Some(fold)) = self {
            h_flex()
                .items_center()
                .pl(inset - MIN_TARGET)
                .child(div().w(MIN_TARGET).flex_none().child(fold))
                .child(div().min_w_0().flex_1().child(row))
                .into_any_element()
        } else {
            div().pl(inset).child(row).into_any_element()
        }
    }
}

/// Keep the heading's words in the same column when folding is unavailable.
pub fn tree_heading(
    title: impl Into<SharedString>,
    count: usize,
    first: bool,
    fold: Option<FoldHeading>,
) -> AnyElement {
    let body = label(title, count);
    let place = div().pt(if first { XS } else { L }).pb(XS);
    match fold {
        Some(fold) => place.child(fold.child(body)),
        None => place.pl(ICON_SLOT).min_h(MIN_TARGET).child(body),
    }
    .into_any_element()
}

/// A row of a title (`Strong` when chosen) over a muted `Small` detail, both cut to one line.
pub fn two_line_row(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    selected: bool,
) -> Row {
    let c = colors();
    let (title, detail) = (title.into(), detail.into());
    Row::new(id, format!("{title} · {detail}"))
        .height(Density::Glance.row())
        .selected(selected)
        .child(
            v_flex()
                .min_w_0()
                .flex_1()
                .child(
                    div()
                        .ty(if selected { Type::Strong } else { Type::Body })
                        .text_color(c.text)
                        .truncate()
                        .child(title),
                )
                .child(
                    div()
                        .ty(Type::Small)
                        .text_color(c.muted)
                        .truncate()
                        .child(detail),
                ),
        )
}
