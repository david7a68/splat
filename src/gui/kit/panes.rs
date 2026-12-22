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
    review: Option<super::QuietSection>,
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

    properties! { review(super::QuietSection), }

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
        let rule = handle
            .as_ref()
            .filter(|_| fit || matches!(self.scroll, BodyScroll::Ruled(_)))
            .map(super::scroll::foot_rule);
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
            Some(handle) => super::scroll::pane(
                body_id,
                handle,
                body,
                !compact,
                !matches!(self.scroll, BodyScroll::Column),
                window,
                cx,
            ),
        };
        let (find, bar, reader) = match self.find {
            None => (None, None, None),
            Some((find, None)) => {
                let reader = find.reader_focus(cx);
                (Some(find), None, Some(reader))
            }
            Some((find, Some(words))) => {
                let id = (self.id.clone(), "find");
                let narrow = handle.as_ref().is_some_and(|scroll| {
                    scroll.bounds().size.width < crate::gui::theme::PANEL_MIN_WIDTH
                });
                let bar = super::FindBar::new(id, &find)
                    .placeholder(words)
                    .stacked(narrow);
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
                    .children(rule)
                    .child(super::layer::room_end()),
            )
            .children(results::footer(self.id, lines, share, room.as_ref()))
            .children(room.map(|room| room.watch(share)))
    }
}

#[derive(Clone)]
pub struct ListSize {
    key: Option<super::edge::ColumnId>,
    natural: Pixels,
    range: Range<Pixels>,
}

impl ListSize {
    pub fn new(key: super::edge::ColumnId, natural: Pixels, range: Range<Pixels>) -> Self {
        Self {
            key: Some(key),
            natural,
            range,
        }
    }

    pub fn width(&self, cx: &App) -> Pixels {
        self.key
            .and_then(|key| super::edge::column_width(key.key, cx))
            .map_or(self.natural, px)
            .clamp(self.range.start, self.range.end)
    }
}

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

    pub fn list(mut self, size: ListSize, content: impl IntoElement) -> Self {
        let list = div()
            .size_full()
            .pr(Self::LIST_GUTTER)
            .when(!self.columns.is_empty(), |list| list.pl(Self::LIST_GUTTER))
            .child(super::KeyList::menu_room(content));
        self.columns.push(Column {
            size: Some(size),
            content: list.into_any_element(),
        });
        self
    }

    pub fn preview(
        _sample: crate::gui::gallery::Sample,
        id: impl Into<ElementId>,
        natural: Pixels,
        range: Range<Pixels>,
        list: impl IntoElement,
    ) -> Self {
        Self::new(
            id,
            ListSize {
                key: None,
                natural,
                range,
            },
            list,
        )
    }

    pub fn detail_width(&self, room: Pixels, cx: &App) -> Pixels {
        self.columns
            .iter()
            .filter_map(|column| column.size.as_ref())
            .fold(room - Self::DETAIL_GUTTER, |room, list| {
                room - list.width(cx)
            })
    }

    pub fn detail(self, content: impl IntoElement) -> impl IntoElement {
        self.finish(Self::DETAIL_GUTTER, content)
    }

    pub fn inset_detail(self, content: impl IntoElement) -> impl IntoElement {
        self.finish(Self::DETAIL_GUTTER - S, content)
    }

    fn finish(mut self, gutter: Pixels, content: impl IntoElement) -> Columns {
        let detail = div().size_full().pl(gutter).child(content);
        self.columns.push(Column {
            size: None,
            content: detail.into_any_element(),
        });
        Columns {
            id: self.id,
            columns: self.columns,
        }
    }

    pub fn with_aside(
        id: impl Into<ElementId>,
        detail: impl IntoElement,
        natural: Pixels,
        range: Range<Pixels>,
        aside: impl IntoElement,
    ) -> impl IntoElement {
        Columns {
            id: id.into(),
            columns: vec![
                Column {
                    size: None,
                    content: div()
                        .size_full()
                        .pr(Self::LIST_GUTTER)
                        .child(detail)
                        .into_any_element(),
                },
                Column {
                    size: Some(ListSize {
                        key: None,
                        natural,
                        range,
                    }),
                    content: div()
                        .size_full()
                        .pl(Self::DETAIL_GUTTER)
                        .child(aside)
                        .into_any_element(),
                },
            ],
        }
    }
}

struct Column {
    size: Option<ListSize>,
    content: AnyElement,
}

#[derive(IntoElement)]
struct Columns {
    id: ElementId,
    columns: Vec<Column>,
}

impl RenderOnce for Columns {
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
                let content = match size.key {
                    Some(key) => super::target(
                        div().size_full().child(content),
                        format!("column {}", key.key),
                    )
                    .into_any_element(),
                    None => content,
                };
                let panel =
                    EdgeColumn::panel(name, size.key, side, size.natural, size.range, window, cx);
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
