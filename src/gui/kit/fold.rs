use super::button::Press;
use super::target;
use crate::gui::icons;
use crate::gui::theme::TypeFace;
use crate::gui::theme::{
    Density, ICON_SLOT, MIN_TARGET, RADIUS_CONTROL, Type, TypeExt, XS, colors,
};
use gpui::{
    AnyElement, App, Div, ElementId, IntoElement, ParentElement, Pixels, RenderOnce, SharedString,
    Stateful, Styled, Window, div, prelude::*,
};
use std::rc::Rc;

pub fn caret(open: bool) -> &'static str {
    if open { icons::DOWN } else { icons::NEXT }
}

fn row(press: &Press, open: bool, slot: Pixels) -> Stateful<Div> {
    let arrow = div()
        .icon_font(Type::Small)
        .w(slot)
        .flex_none()
        .child(caret(open));
    let arrow = target(arrow, format!("Fold caret: {}", press.name));
    super::flex_row()
        .id(press.id.clone())
        .items_center()
        .min_h(MIN_TARGET)
        .rounded(RADIUS_CONTROL)
        .text_color(colors().muted)
        .aria_expanded(open)
        .child(arrow)
}

pub(super) fn title(words: AnyElement, toggle: Option<(Pixels, AnyElement)>) -> AnyElement {
    div()
        .relative()
        .w_full()
        .pl(MIN_TARGET)
        .child(words)
        .when_some(toggle, |row, (line, control)| {
            row.child(
                div()
                    .absolute()
                    .left_0()
                    .top((line - MIN_TARGET) / 2.0)
                    .child(control),
            )
        })
        .into_any_element()
}

type OnToggle = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct FoldHeading {
    press: Press,
    open: bool,
    small: bool,
    on_toggle: Option<OnToggle>,
    body: Vec<AnyElement>,
}

impl FoldHeading {
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>, open: bool) -> Self {
        Self {
            press: Press::new(id, name, gpui::Role::Button),
            open,
            small: false,
            on_toggle: None,
            body: Vec::new(),
        }
    }

    properties! { in press: blocked(reason), }
    properties! { small, }
    event_handler!(on_toggle(&bool));

    pub fn focus_handle(mut self, focus: Option<gpui::FocusHandle>) -> Self {
        self.press.keyboard = focus;
        self
    }

    pub(super) fn open(&self) -> bool {
        self.open
    }

    /// The caret alone, in a list's row.
    pub(super) fn in_row(self) -> Stateful<Div> {
        let (open, on_toggle) = (self.open, self.on_toggle);
        let row = row(&self.press, open, Type::Small.size_px()).justify_center();
        let press = Press {
            on_click: Some(Rc::new(move |_, window, cx| {
                cx.stop_propagation();
                if let Some(toggle) = &on_toggle {
                    toggle(&!open, window, cx);
                }
            })),
            ..self.press
        };
        let row = row.hover(|s| s.text_color(colors().text));
        super::row_control(press.without_stop(row, false))
    }
}

impl ParentElement for FoldHeading {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.body.extend(elements);
    }
}

impl RenderOnce for FoldHeading {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let open = self.open;
        let slot = if self.small {
            Type::Small.size_px() + XS
        } else {
            ICON_SLOT
        };
        let heading = row(&self.press, open, slot)
            .children(self.body)
            .min_h(Density::Read.control())
            .pr(XS);
        let toggle = self.on_toggle.filter(|_| self.press.blocked.is_none());
        let heading = heading.when_some(toggle.clone(), |heading, toggle| {
            let hover = colors().hover;
            heading
                .hover(move |s| s.bg(hover))
                .on_key_down(move |event, window, cx| {
                    let to = match event.keystroke.key.as_str() {
                        _ if event.keystroke.modifiers.modified() => return,
                        "left" => false,
                        "right" => true,
                        _ => return,
                    };
                    cx.stop_propagation();
                    if to != open {
                        toggle(&to, window, cx);
                    }
                })
        });
        self.press.on_click = toggle.map(|toggle| -> super::OnClick {
            Rc::new(move |_, window, cx| toggle(&!open, window, cx))
        });
        self.press.on(heading, window, cx)
    }
}
