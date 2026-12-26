mod forms;
mod results;
#[cfg(test)]
mod tests;
use crate::gui::kit::{EdgeColumn, edge::Side, v_flex};
use crate::gui::theme::{L, M, S};
pub use forms::FormLayout;
use gpui::{
    AnyElement, App, ElementId, IntoElement, ParentElement, Pixels, RenderOnce, ScrollHandle,
    SharedString, Styled, Window, div, prelude::*,
};
pub use results::message_footer;

/// The DM uses the reader, even if the search still shows its results. Catch activation
/// before a link can take the reader elsewhere. Tabbing past the pane is not a choice.
pub fn on_read<E: InteractiveElement, V: 'static>(
    pane: E,
    cx: &gpui::Context<V>,
    read: fn(&mut V),
) -> E {
    pane.on_scroll(cx.listener(move |view, _, _, _| read(view)))
        .capture_any_mouse_down(
            cx.listener(move |view, event: &gpui::MouseDownEvent, _, _| {
                if event.button == gpui::MouseButton::Left {
                    read(view);
                }
            }),
        )
        .capture_key_down(cx.listener(move |view, event: &gpui::KeyDownEvent, _, _| {
            let key = event.keystroke.key.as_str();
            let activate = matches!(key, "enter" | "space");
            let scroll = matches!(key, "up" | "down" | "left" | "right")
                || matches!(key, "pageup" | "pagedown" | "home" | "end");
            if !event.keystroke.modifiers.modified() && (activate || scroll) {
                read(view);
            }
        }))
}

#[derive(IntoElement)]
pub struct Pane {
    id: ElementId,
    header: Option<AnyElement>,
    body: Vec<AnyElement>,
    review: Option<super::Section>,
    footer: Vec<AnyElement>,
    compared: Option<super::DraftComparison>,
    /// The body fills the pane and does not scroll.
    fixed: bool,
    /// The place that the page keeps. The keyboard can then stop on the body and scroll it.
    scroll: Option<ScrollHandle>,
    ruled: bool,
    foot: Pixels,
    padding: Pixels,
    find: Option<(super::FindHandle, Option<SharedString>)>,
    reads: Option<SharedString>,
    rolls_of: Option<ElementId>,
}

impl Pane {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            header: None,
            body: Vec::new(),
            review: None,
            footer: Vec::new(),
            compared: None,
            fixed: false,
            scroll: None,
            ruled: false,
            foot: Pixels::ZERO,
            padding: Pixels::ZERO,
            find: None,
            reads: None,
            rolls_of: None,
        }
    }

    pub fn editor(
        id: impl Into<ElementId>,
        header: impl IntoElement,
        body: impl IntoElement,
    ) -> Self {
        Self::new(id)
            .fixed()
            .header(header)
            .child(div().flex_1().min_h_0().child(body))
    }

    properties! {
        fixed,
        /// `ScrollColumn::foot` of the body.
        foot(Pixels),
        review(super::Section),
        /// Name the document. Its FindHandle can give the keyboard to this pane.
        reads(text),
        /// What the answer of a roll belongs to, in a pane that keeps its id when it shows another
        /// document.
        rolls_of(ElementId),
    }

    pub fn scroll(mut self, handle: &ScrollHandle) -> Self {
        self.scroll = Some(handle.clone());
        self
    }

    pub fn scroll_ruled(mut self, handle: &ScrollHandle) -> Self {
        self.ruled = true;
        self.scroll(handle)
    }

    pub fn header(mut self, header: impl IntoElement) -> Self {
        self.header = Some(header.into_any_element());
        self
    }

    pub fn find(mut self, find: &super::FindHandle, placeholder: impl Into<SharedString>) -> Self {
        self.find = Some((find.clone(), Some(placeholder.into())));
        self
    }

    pub fn find_in_header(
        mut self,
        find: &super::FindHandle,
        title: impl Into<SharedString>,
    ) -> Self {
        self.find = Some((find.clone(), None));
        self.reads(title)
    }

    pub fn footer(mut self, message: impl IntoElement) -> Self {
        self.footer.push(message.into_any_element());
        self
    }

    pub fn messages(mut self, messages: Vec<AnyElement>) -> Self {
        self.footer.extend(messages);
        self
    }

    /// Both versions of the words that a message asks about. They stand below the messages, in the
    /// room that those leave. In a low pane they scroll together with the messages.
    pub fn compared(mut self, texts: Option<super::DraftComparison>) -> Self {
        self.compared = texts;
        self
    }

    pub fn note_column(self) -> gpui::Div {
        div().size_full().flex_1().min_w_0().child(self)
    }

    pub fn inset(mut self) -> Self {
        self.padding = M;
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
        let body_id = ElementId::from((self.id.clone(), "body"));
        let mut lines = self.footer;
        if let Some(section) = self.review {
            lines.insert(0, section.into_any_element());
        }
        let compact = !self.fixed && !lines.is_empty();
        let scope = super::PaneStop::new(self.id.clone());
        let rolls = self.rolls_of.as_ref().unwrap_or(&self.id);
        let rolled = super::roll_link::answer(rolls, window, cx);
        let mut lane = Pixels::ZERO;
        let body = if self.fixed {
            body.size_full().into_any_element()
        } else {
            lane = crate::gui::theme::SCROLL_BAR_WIDTH;
            let mut column = super::scroll_column(body_id, body)
                .ruled(self.ruled)
                .foot(self.foot);
            if rolled.is_none() {
                column = column.reveal_foot(super::roll_link::first_answer_room(&scope, window));
            }
            if let Some(handle) = &self.scroll {
                column = column.tracked(handle).reading();
            }
            column
                .when(compact, |column| column.fit().on_page())
                .into_any_element()
        };
        let (mut bar, mut reader) = (None, None);
        let find = self.find.map(|(find, words)| {
            if self.reads.is_some() {
                reader = Some(find.reader_focus(cx));
            }
            if let Some(words) = words {
                let id = (self.id.clone(), "find");
                bar = Some(super::FindBar::new(id, &find).placeholder(words));
            }
            find
        });
        let pane = super::roll_link::place(scope.surface(div()), rolls);
        let compared = self.compared.map(|texts| results::compared(texts, window));
        let footer = results::footer(self.id.clone(), lines, compared);
        let pane = pane
            .p(self.padding)
            .flex()
            .flex_col()
            .relative()
            .w_full()
            .h_full()
            .min_h_0()
            .when_some(reader, |pane, focus| pane.track_focus(&focus))
            .when_some(find, |pane, find| {
                pane.on_action(find.on_find())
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
                    .child(super::layer::room_start(lane))
                    .child(body)
                    .child(super::layer::room_end()),
            )
            .children(rolled)
            .children(footer);
        match self.reads {
            Some(title) => pane
                .id((self.id, "document"))
                .role(gpui::Role::Document)
                .aria_label(title)
                .into_any_element(),
            None => pane.into_any_element(),
        }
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

    pub fn new(id: impl Into<ElementId>, size: EdgeColumn, list: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            columns: Vec::new(),
        }
        .list(size, list)
    }

    pub fn list(self, size: EdgeColumn, content: impl IntoElement) -> Self {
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
                room - list.width(Pixels::MAX, cx)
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
        size: EdgeColumn,
        aside: impl IntoElement,
    ) -> Self {
        let detail = div().pr(Self::LIST_GUTTER).child(detail);
        let aside = div().pl(Self::DETAIL_GUTTER).child(aside);
        let id = id.into();
        let columns = Vec::new();
        let page = Self { id, columns }.column(None, detail);
        page.column(Some(size), aside)
    }

    fn column(mut self, size: Option<EdgeColumn>, content: gpui::Div) -> Self {
        let content = content.size_full().into_any_element();
        self.columns.push(Column { size, content });
        self
    }
}

struct Column {
    size: Option<EdgeColumn>,
    content: AnyElement,
}

impl RenderOnce for ListDetail {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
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
            .fold(width, |room, size| room - *size.range.start());
        for (at, column) in self.columns.into_iter().enumerate() {
            let name = format!("{}-column-{at}", self.id);
            if let Some(mut panel) = column.size {
                let least = *panel.range.start();
                let room = (spare + least).max(Pixels::ZERO);
                let content = column.content;
                #[cfg(test)]
                let content = super::target(
                    div().size_full().child(content),
                    format!("column {}", panel.key),
                );
                panel.side = side;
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
