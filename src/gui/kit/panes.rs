mod forms;
mod results;
#[cfg(test)]
mod tests;
use crate::gui::kit::v_flex;
use crate::gui::theme::{L, M, S};
pub use forms::FormLayout;
use gpui::{
    AnyElement, App, ElementId, IntoElement, ParentElement, Pixels, RenderOnce, ScrollHandle,
    SharedString, Styled, Window, div, prelude::*, px,
};
pub use results::{footer_width, message_footer};
use std::ops::Range;

#[derive(Default)]
enum BodyScroll {
    Fixed,
    #[default]
    Column,
    Tracked(ScrollHandle),
    Ruled(ScrollHandle),
}

enum Padding {
    Flush,
    Sides,
    All,
}

#[derive(IntoElement)]
pub struct Pane {
    id: ElementId,
    header: Option<AnyElement>,
    body: Vec<AnyElement>,
    review: Option<super::Section>,
    footer: Vec<AnyElement>,
    scroll: BodyScroll,
    fit: bool,
    padding: Padding,
    find: Option<(super::FindHandle, Option<SharedString>)>,
    scope: Option<super::UndoScope>,
}

impl Pane {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            header: None,
            body: Vec::new(),
            review: None,
            footer: Vec::new(),
            scroll: BodyScroll::default(),
            fit: false,
            padding: Padding::Sides,
            find: None,
            scope: None,
        }
    }

    pub fn form(id: impl Into<ElementId>, scope: &super::UndoScope) -> Self {
        Self {
            scope: Some(scope.clone()),
            ..Self::new(id).flush()
        }
    }

    pub fn editor(
        id: impl Into<ElementId>,
        scope: &super::UndoScope,
        header: impl IntoElement,
        body: impl IntoElement,
    ) -> Self {
        Self::form(id, scope)
            .fixed()
            .header(header)
            .child(div().flex_1().min_h_0().child(body))
    }

    properties! { fit, }

    pub fn scroll(mut self, handle: &ScrollHandle) -> Self {
        self.scroll = BodyScroll::Tracked(handle.clone());
        self
    }

    pub fn scroll_ruled(mut self, handle: &ScrollHandle) -> Self {
        self.scroll = BodyScroll::Ruled(handle.clone());
        self
    }

    pub fn header(mut self, header: impl IntoElement) -> Self {
        self.header = Some(header.into_any_element());
        self
    }

    pub fn find(mut self, find: &super::FindHandle, placeholder: impl Into<SharedString>) -> Self {
        self.find = Some((find.clone(), Some(placeholder.into())));
        self
    }

    pub fn find_in_header(mut self, find: &super::FindHandle) -> Self {
        self.find = Some((find.clone(), None));
        self
    }

    pub fn footer(mut self, message: impl IntoElement) -> Self {
        self.footer.push(message.into_any_element());
        self
    }

    properties! { review(super::Section), }

    pub fn messages(mut self, messages: Vec<AnyElement>) -> Self {
        self.footer.extend(messages);
        self
    }

    pub fn fixed(mut self) -> Self {
        self.scroll = BodyScroll::Fixed;
        self
    }

    pub fn note_column(self) -> gpui::Div {
        div().size_full().flex_1().min_w_0().child(self)
    }

    pub fn inset(mut self) -> Self {
        self.padding = Padding::All;
        self
    }

    pub fn padded(mut self) -> Self {
        self.padding = Padding::Sides;
        self
    }

    pub fn flush(mut self) -> Self {
        self.padding = Padding::Flush;
        self
    }
}

impl ParentElement for Pane {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.body.extend(elements);
    }
}

impl RenderOnce for Pane {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let body = v_flex().w_full().children(self.body);
        let body_id = (self.id.clone(), "body").into();
        let mut lines = self.footer;
        let share = if let Some(section) = self.review {
            lines.insert(0, section.into_any_element());
            0.5
        } else {
            results::SHARE
        };
        let handle = match &self.scroll {
            BodyScroll::Fixed => None,
            BodyScroll::Column => Some(super::scroll::offset(&body_id, window, cx)),
            BodyScroll::Tracked(handle) | BodyScroll::Ruled(handle) => Some(handle.clone()),
        };
        let lane = if handle.is_some() {
            crate::gui::theme::SCROLL_BAR_WIDTH
        } else {
            Pixels::ZERO
        };
        let fit = !lines.is_empty() && handle.is_some();
        let compact = fit || self.fit;
        let room = handle
            .as_ref()
            .filter(|_| fit)
            .map(|handle| results::Room::new(&self.id, handle, window, cx));
        let below = room
            .as_ref()
            .map(results::Room::below_form)
            .unwrap_or_default();
        let body = match &handle {
            None => body.size_full().into_any_element(),
            Some(handle) => {
                let column = super::scroll_column(body_id, body).tracked(handle);
                let column = column.ruled(fit || matches!(self.scroll, BodyScroll::Ruled(_)));
                let column = if compact { column.fit() } else { column };
                match self.scroll {
                    BodyScroll::Column => column,
                    _ => column.reading(),
                }
                .into_any_element()
            }
        };
        let (find, bar, reader) = match self.find {
            None => (None, None, None),
            Some((find, None)) => {
                let reader = find.reader_focus(cx);
                (Some(find), None, Some(reader))
            }
            Some((find, Some(words))) => {
                let id = (self.id.clone(), "find");
                let bar = super::FindBar::new(id, &find).placeholder(words);
                (Some(find), Some(bar), None)
            }
        };
        let pane = div();
        let pane = match &self.scope {
            Some(scope) => scope.surface(pane),
            None => super::pane_step::stop(self.id.to_string(), pane),
        };
        let pane = match self.padding {
            Padding::Flush => pane,
            Padding::Sides => pane.px(M),
            Padding::All => pane.p(M),
        };
        pane.flex()
            .flex_col()
            .relative()
            .w_full()
            .when(!self.fit, |pane| pane.h_full())
            .min_h_0()
            .when_some(reader, |pane, focus| pane.track_focus(&focus))
            .when_some(find, |pane, find| {
                pane.relative()
                    .on_action(find.on_find())
                    .on_action(find.on_replace())
                    .child(find.region())
            })
            .children(self.header)
            .children(bar)
            .child(
                div()
                    .relative()
                    .when(compact, |frame| frame.flex().flex_col().flex_shrink(1.))
                    .when(!compact, |frame| frame.flex_1())
                    .min_h_0()
                    .child(super::layer::body_room_start(lane, below))
                    .child(body)
                    .child(super::layer::room_end()),
            )
            .children(results::footer(self.id, lines, share, room.as_ref()))
            .children(room.map(|room| room.watch(share)))
    }
}

#[derive(Clone)]
pub struct ListSize {
    key: super::edge::ColumnId,
    natural: Pixels,
    range: Range<Pixels>,
}

impl ListSize {
    pub fn new(key: super::edge::ColumnId, natural: Pixels, range: Range<Pixels>) -> Self {
        Self {
            key,
            natural,
            range,
        }
    }

    pub fn width(&self, cx: &App) -> Pixels {
        super::edge::column_width(self.key.key, cx)
            .map_or(self.natural, px)
            .clamp(self.range.start, self.range.end)
    }
}

/// Columns beside the page's own: lists on its left, an aside on its right.
#[derive(IntoElement)]
pub struct ListDetail {
    id: ElementId,
    columns: Vec<Column>,
}

impl ListDetail {
    pub const LIST_GUTTER: Pixels = M;
    pub const DETAIL_GUTTER: Pixels = L;

    pub fn new(id: impl Into<ElementId>, size: ListSize, list: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            columns: Vec::new(),
        }
        .list(size, list)
    }

    pub fn list(self, size: ListSize, content: impl IntoElement) -> Self {
        let list = div()
            .pr(Self::LIST_GUTTER)
            .when(!self.columns.is_empty(), |list| list.pl(Self::LIST_GUTTER))
            .child(super::KeyList::menu_room(content));
        self.column(Some(size), list)
    }

    pub fn detail_width(&self, room: Pixels, cx: &App) -> Pixels {
        self.columns
            .iter()
            .filter_map(|column| column.size.as_ref())
            .fold(room - Self::DETAIL_GUTTER, |room, list| {
                room - list.width(cx)
            })
    }

    pub fn detail(self, content: impl IntoElement) -> Self {
        let detail = div().pl(Self::DETAIL_GUTTER).child(content);
        self.column(None, detail)
    }

    pub fn inset_detail(self, content: impl IntoElement) -> Self {
        let detail = div().pl(Self::DETAIL_GUTTER - S).child(content);
        self.column(None, detail)
    }

    pub fn with_aside(
        id: impl Into<ElementId>,
        detail: impl IntoElement,
        size: ListSize,
        aside: impl IntoElement,
    ) -> Self {
        let detail = div().pr(Self::LIST_GUTTER).child(detail);
        let aside = div().pl(Self::DETAIL_GUTTER).child(aside);
        let columns = Self {
            id: id.into(),
            columns: Vec::new(),
        };
        columns.column(None, detail).column(Some(size), aside)
    }

    fn column(mut self, size: Option<ListSize>, content: gpui::Div) -> Self {
        let content = content.size_full().into_any_element();
        self.columns.push(Column { size, content });
        self
    }
}

struct Column {
    size: Option<ListSize>,
    content: AnyElement,
}

impl RenderOnce for ListDetail {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        use super::edge::{EdgeColumn, Side};
        // Fields must take focus during layout, before the accessibility tree is drawn.
        let room = window.use_keyed_state((self.id.clone(), "room"), cx, |window, _| {
            window.viewport_size().width
        });
        let width = *room.read(cx);
        let mut group = super::flex_row()
            .relative()
            .size_full()
            .id(self.id.clone())
            .child(super::on_prepaint(move |bounds, window, cx| {
                if width != bounds.size.width {
                    room.update(cx, |room, _| *room = bounds.size.width);
                    window.defer(cx, |window, _| window.refresh());
                }
            }));
        let mut side = Side::Left;
        // Reserve the other lists' minimum widths before fitting each splitter.
        let mut spare = self
            .columns
            .iter()
            .filter_map(|c| c.size.as_ref())
            .fold(width, |room, size| room - size.range.start);
        for (at, column) in self.columns.into_iter().enumerate() {
            let name = format!("{}-column-{at}", self.id);
            if let Some(size) = column.size {
                let room = (spare + size.range.start).max(Pixels::ZERO);
                let content = column.content;
                #[cfg(test)]
                let content = super::target(
                    div().size_full().child(content),
                    format!("column {}", size.key.key),
                );
                let natural = size.natural.clamp(size.range.start, size.range.end);
                let range = size.range.start..=size.range.end;
                let panel = EdgeColumn::new(size.key, side, natural, range);
                spare = room - panel.width(room, cx);
                group = group.child(panel.render(room, content, window, cx));
            } else {
                side = Side::Right;
                group = group.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .child(super::pane_step::column(name, column.content)),
                );
            }
        }
        group
    }
}

pub const KEY_HELP: &str =
    "Left and Right move the edge. Home or a double-click restores the natural width.";
