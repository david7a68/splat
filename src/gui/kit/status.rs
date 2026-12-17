//! A status: an icon, a word and a colour (`design::Status`). Never a pill badge, never colour
//! alone. `status` shows it; `status_link` is one that opens where the DM can act on it.
use super::{OnClick, button::element_name, target, tooltip::tip};
use crate::gui::kit::flex_row;
use crate::gui::theme::{MIN_TARGET, RADIUS_CONTROL, Type, TypeExt, TypeFace, XS, colors};
use gpui::{
    App, Div, ElementId, Hsla, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::*,
};

/// One raised band below the page for a file warning, a pin result or a session notice.
pub(crate) fn page_notice() -> Div {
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

/// What a status says.
#[derive(Clone, Debug)]
pub struct Status {
    /// Its icon (`gui::icons`).
    pub icon: SharedString,
    /// Its word.
    pub word: SharedString,
    /// Its colour token.
    pub color: Hsla,
    /// The icon's own colour when the status's kind gives it one (R5: a live recording paints
    /// only its record icon in the recording colour).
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

    /// A state method's status (`design::Status`) in the theme's colours.
    pub fn of(status: &crate::design::Status<'_>) -> Self {
        Self::new(
            status.icon.to_owned(),
            status.word.to_owned(),
            crate::gui::theme::color(status.color),
        )
    }

    /// One line of a status link, including its icon, gap and both hit margins.
    pub fn link_width(&self, window: &Window) -> gpui::Pixels {
        super::measure::icon_width(window, Type::Small, &self.icon)
            + super::measure::width(window, Type::Small, &self.word)
            + XS * 3.
    }

    /// The icon in its own colour.
    pub fn icon_color(mut self, color: Hsla) -> Self {
        self.icon_color = Some(color);
        self
    }
}

/// Library and Lookup show this while the text index checks for matches.
pub fn searching() -> Div {
    status(&Status::new(
        crate::gui::icons::BUSY,
        "Searching…",
        colors().connection.busy,
    ))
}

/// The icon and the word in `Small` type and the status colour. Wrapped lines start at the word,
/// never under the icon.
pub fn status(status: &Status) -> Div {
    status_line(status, false)
}

/// Reserve both lines on the row itself. Discard and review can replace the
/// status entirely without moving the editor under the pointer.
pub fn manual_save_row(id: &'static str, word: Option<crate::design::save_row::SaveWord>) -> Div {
    super::h_flex()
        .min_h(Type::Small.line_px() * 2.)
        .children(word.map(|word| manual_save_status(id, word)))
}

/// Markdown and notes inside a form stay in the draft until the whole form
/// passes Save.
fn manual_save_status(id: &'static str, word: crate::design::save_row::SaveWord) -> Div {
    let line = status(&Status::of(&word.status()));
    super::v_flex().flex_none().child(line).when(
        word == crate::design::save_row::SaveWord::Unsaved,
        |column| {
            column.child(super::secondary_text("Draft only").id(id).tooltip(tip(
                "Splat keeps a local draft. Choose Save to update the file.".into(),
            )))
        },
    )
}

/// The status, its word underlined when it is a link's (`StatusLink`). It gives way to its
/// parent's width (`min_w_0`), so a long word wraps at the parent's edge, and is never cut there
/// (the rail's `Session folder not found`).
fn status_line(status: &Status, underlined: bool) -> Div {
    flex_row()
        .items_start()
        .min_w_0()
        .gap(XS)
        .text_color(status.color)
        .child(
            div()
                .icon_font(Type::Small)
                .flex_none()
                .text_color(status.icon_color.unwrap_or(status.color))
                .child(status.icon.clone()),
        )
        .child({
            let word = div()
                .ty(Type::Small)
                .min_w_0()
                .when(underlined, |word| word.underline());
            #[cfg(test)]
            let word = super::shown_text(word, &status.word);
            word.child(status.word.clone())
        })
}

/// A navigation link is underlined. Raised controls show what they open
/// and expose their expanded state to the keyboard and screen reader.
#[derive(Clone, Copy)]
enum Destination {
    Link,
    Choices(bool),
    Details(bool),
}

/// A status that opens where the DM can act on it: the status with a hover fill, a 24 px target
/// and hover words.
#[derive(IntoElement)]
pub struct StatusLink {
    id: ElementId,
    status: Status,
    hint: Option<SharedString>,
    show_hint_on_focus: bool,
    destination: Destination,
    on_click: Option<OnClick>,
}

/// A status link (`design::status_link`).
pub fn status_link(id: impl Into<ElementId>, state: Status) -> StatusLink {
    StatusLink {
        id: id.into(),
        status: state,
        hint: None,
        show_hint_on_focus: false,
        destination: Destination::Link,
        on_click: None,
    }
}

impl StatusLink {
    pub(super) fn choices(mut self, open: bool) -> Self {
        self.destination = Destination::Choices(open);
        self
    }

    pub(crate) fn details(mut self, open: bool) -> Self {
        self.destination = Destination::Details(open);
        self
    }

    /// Hover words (the long form of its word).
    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// Show a failure's reason as soon as the keyboard reaches it.
    pub fn show_hint_on_focus(mut self) -> Self {
        self.show_hint_on_focus = true;
        self
    }

    event_handler!(on_click(&gpui::ClickEvent));
}

impl RenderOnce for StatusLink {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors();
        let keyboard = super::focus::own_handle(&self.id, window, cx).tab_stop(true);
        let mut link = div()
            .id(self.id.clone())
            .flex()
            .items_center()
            .min_w_0()
            .min_h(MIN_TARGET)
            .px(XS)
            .rounded(RADIUS_CONTROL)
            .cursor_pointer()
            .hover(|s| s.bg(c.hover))
            .aria_label(self.status.word.clone());
        link = match self.destination {
            Destination::Link => link
                .role(gpui::Role::Link)
                .child(status_line(&self.status, true)),
            Destination::Choices(open) | Destination::Details(open) => {
                let glyph = if matches!(self.destination, Destination::Choices(_)) {
                    crate::gui::icons::DOWN
                } else {
                    crate::gui::icons::INFO
                };
                super::menu::trigger(link, open)
                    .role(gpui::Role::Button)
                    .gap(XS)
                    .child(status(&self.status))
                    .child(super::icon(glyph, Type::Small, self.status.color))
            }
        };
        link = super::focus::tab_stop(link, &keyboard, super::focus::Ring::Border, window, cx);
        if let Some(hint) = self.hint {
            if self.show_hint_on_focus
                && keyboard.is_focused(window)
                && window.last_input_was_keyboard()
            {
                link = link
                    .relative()
                    .child(super::tooltip::anchored("blocked-reason", hint.clone()));
            }
            link = link.aria_description(hint.clone()).tooltip(tip(hint));
        }
        if let Some(on_click) = self.on_click {
            link = link.on_click(move |event, window, cx| on_click(event, window, cx));
        }
        let link = target(link, self.status.word.clone());
        target(link, element_name(&self.id))
    }
}
