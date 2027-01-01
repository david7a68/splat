use super::button::Press;
use crate::gui::kit::flex_row;
use crate::gui::theme::{MIN_TARGET, RADIUS_CONTROL, S, Type, TypeExt, XS, colors};
use gpui::{
    App, Div, ElementId, Hsla, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, Styled, Window, div, prelude::*,
};

pub fn page_notice() -> Div {
    let c = colors();
    super::v_flex()
        .w_full()
        .flex_none()
        .bg(c.raised)
        .border_t(crate::gui::theme::HAIRLINE_WIDTH)
        .border_color(c.hairline)
        .px(crate::gui::theme::M)
        .py(XS)
}

/// The words of a status in the rail stand under the names of the pages.
pub const ICON_WIDTH: gpui::Pixels = gpui::px(16.0);

#[derive(Clone, Debug)]
pub struct Status {
    pub icon: SharedString,
    pub word: SharedString,
    pub color: Hsla,
    pub icon_color: Option<Hsla>,
}

impl Status {
    pub fn new(icon: impl Into<SharedString>, word: impl Into<SharedString>, color: Hsla) -> Self {
        Self {
            icon: icon.into(),
            word: word.into(),
            color,
            icon_color: None,
        }
    }

    pub fn of(status: &crate::design::Status<'_>) -> Self {
        Self::new(
            status.icon.to_owned(),
            status.word.to_owned(),
            crate::gui::theme::color(status.color),
        )
    }

    properties! { icon_color(Hsla), }
}

pub fn searching() -> Div {
    status(&Status::new(
        crate::gui::icons::BUSY,
        "Searching…",
        colors().connection.busy,
    ))
}

/// A page or a tile that has nothing to show before a read ends.
pub fn reading(words: impl Into<SharedString>) -> Div {
    let busy = colors().connection.busy;
    super::h_flex()
        .gap(S)
        .child(super::icon(crate::gui::icons::BUSY, Type::Body, busy))
        .child(super::text(Type::Body, colors().muted, words))
}

pub fn status(status: &Status) -> Div {
    status_line(status, false, None)
}

fn status_line(status: &Status, underlined: bool, draft_name: Option<SharedString>) -> Div {
    flex_row()
        .items_start()
        .min_w_0()
        .gap(XS)
        .text_color(status.color)
        .child(
            div()
                .icon_font(Type::Small)
                .min_w(ICON_WIDTH)
                .flex_none()
                .text_color(status.icon_color.unwrap_or(status.color))
                .child(status.icon.clone()),
        )
        .children((!status.word.is_empty()).then(|| {
            let word = div()
                .ty(Type::Small)
                .min_w_0()
                .when(underlined, |word| word.underline());
            #[cfg(feature = "test-support")]
            let word = super::shown_text(word, &status.word);
            let label = super::markdown::select::label(status.word.clone());
            word.child(match draft_name {
                Some(name) => label.cut_hint(super::markdown::select::CutHint::DraftName(name)),
                None => label,
            })
        }))
}

#[derive(IntoElement)]
pub struct StatusLink {
    press: Press,
    status: Status,
    draft_name: Option<SharedString>,
    opens: Option<(bool, &'static str)>,
}

pub fn status_link(id: impl Into<ElementId>, status: Status) -> StatusLink {
    StatusLink {
        press: Press::new(id, status.word.clone(), gpui::Role::Link),
        status,
        draft_name: None,
        opens: None,
    }
}

impl StatusLink {
    pub(super) fn draft_name(mut self, name: &str) -> Self {
        self.draft_name = (!name.trim().is_empty()).then(|| name.trim().to_owned().into());
        self
    }

    pub(super) fn named(mut self, id: ElementId) -> Self {
        self.press.id = id;
        self
    }

    pub(super) fn width(&self, window: &Window) -> gpui::Pixels {
        let icon = super::measure::icon_width(window, Type::Small, &self.status.icon);
        XS * 2. + icon.max(ICON_WIDTH) + self.words_width(window)
    }

    /// The part of the width that [`Self::brief`] takes away.
    pub(super) fn words_width(&self, window: &Window) -> gpui::Pixels {
        XS + super::measure::width(window, Type::Small, &self.status.word)
    }

    /// The icon alone, with the words in the hint.
    pub(super) fn brief(mut self) -> Self {
        let words = std::mem::take(&mut self.status.word);
        self.press.hint = Some(match self.press.hint.take() {
            Some(hint) => format!("{words}. {hint}").into(),
            None => words,
        });
        self
    }

    /// The link opens a layer, which its glyph shows.
    pub fn opens(mut self, open: bool, glyph: &'static str) -> Self {
        self.opens = Some((open, glyph));
        self.press.role = gpui::Role::Button;
        self
    }

    properties! { in press: hint(text), on_click(fn(&gpui::ClickEvent)), }
}

impl RenderOnce for StatusLink {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors();
        let link = div()
            .id(self.press.id.clone())
            .flex()
            .items_center()
            .min_w_0()
            .min_h(MIN_TARGET)
            .px(XS)
            .rounded(RADIUS_CONTROL)
            .cursor_pointer()
            .hover(|s| s.bg(c.hover));
        let link = match self.opens {
            None => link.child(status_line(&self.status, true, self.draft_name)),
            Some((open, glyph)) => super::menu::trigger(link, open)
                .gap(XS)
                .child(status(&self.status))
                .child(super::icon(glyph, Type::Small, self.status.color)),
        };
        self.press.on(link, window, cx)
    }
}
