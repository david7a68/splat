//! A d20 control's right-click roll menu (egui's `mode_menu`): under the control, headed in
//! muted Small with what it rolls (`Bite`, `Dexterity save`), then each way to roll it (`Roll`,
//! with advantage, with disadvantage, and with inspiration when the roller has it), whose
//! words start at the heading's. Every control that rolls a d20 for a participant gives its
//! menu through this part: a reader's tile, a linked sheet's tile, a compact action chip. The
//! caller says what a choice does (`on_choice`). A right-click opens it and presses nothing.
use super::{Button, menu, text};
use crate::gui::theme::{Density, S, Type, XS, colors};
use crate::rolls::Mode;
use gpui::{
    App, Div, ElementId, InteractiveElement, IntoElement, MouseButton, ParentElement, RenderOnce,
    Styled, Window, div, px,
};
use splat::content::dice_text::RollLink;
use std::rc::Rc;

type OnChoice = Rc<dyn Fn(Mode, bool, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct RollMenu {
    id: ElementId,
    wrapper: Div,
    menu: Option<(String, Vec<crate::rolls::ModeChoice>)>,
    on_choice: Option<OnChoice>,
}

impl RollMenu {
    /// The menu `id` of the control in `wrapper` (the control's own box, which the menu opens
    /// under), for `link`; `inspired` when the roller can spend inspiration for advantage. A
    /// roll with no d20 has no menu, and the wrapper is drawn as it is.
    pub fn new(id: impl Into<ElementId>, wrapper: Div, link: &RollLink, inspired: bool) -> Self {
        Self {
            id: id.into(),
            wrapper,
            menu: crate::rolls::mode_menu(link, inspired),
            on_choice: None,
        }
    }

    /// A choice: the mode, and whether inspiration pays for its advantage.
    pub fn on_choice(
        mut self,
        handler: impl Fn(Mode, bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_choice = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for RollMenu {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let Some((heading, choices)) = self.menu else {
            return self.wrapper;
        };
        let opener = self.id.clone();
        let wrapper = self
            .wrapper
            .on_mouse_down(MouseButton::Right, move |_, window, cx| {
                menu::open_popup(opener.clone(), window, cx);
                cx.stop_propagation();
            });
        if !menu::is_open(&self.id, cx) {
            return wrapper;
        }
        let c = colors();
        let mut content = div()
            .flex()
            .flex_col()
            .min_w(px(crate::rolls::plain::TILE_WIDTH))
            .child(
                div()
                    .px(S)
                    .py(XS)
                    .child(text(Type::Small, c.muted, heading)),
            );
        for (at, (words, mode, inspired)) in choices.into_iter().enumerate() {
            let on_choice = self.on_choice.clone();
            content = content.child(
                Button::quiet(
                    ElementId::NamedChild(
                        std::sync::Arc::new(self.id.clone()),
                        format!("{at}").into(),
                    ),
                    words,
                )
                .plain()
                .density(Density::Read)
                .full_width()
                .on_click(move |_, window, cx| {
                    menu::close_open_popup(window, cx);
                    if let Some(on_choice) = &on_choice {
                        on_choice(mode, inspired, window, cx);
                    }
                    window.refresh();
                }),
            );
        }
        menu::layer_on(wrapper, &self.id, content)
    }
}
