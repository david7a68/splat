use super::{button::Press, h_flex, target};
use crate::gui::theme::{Density, MARK_WIDTH, RADIUS_CONTROL, Type, TypeExt, XS, colors};
use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};

/// A page of the rail, or, with a key, a panel beside the page.
#[derive(IntoElement)]
pub struct NavItem {
    press: Press,
    icon: &'static str,
    label: SharedString,
    key: Option<SharedString>,
    selected: bool,
    waiting: bool,
    count: Option<super::Button>,
}

impl NavItem {
    pub fn new(
        id: impl Into<ElementId>,
        icon: &'static str,
        label: impl Into<SharedString>,
    ) -> Self {
        let label = label.into();
        Self {
            press: Press::new(id, label.clone(), gpui::Role::Button),
            icon,
            label,
            key: None,
            selected: false,
            waiting: false,
            count: None,
        }
    }

    properties! { key(text), selected(bool), waiting(bool), count(Option<super::Button>), }
    properties! { in press: hint(text), on_click(fn(&gpui::ClickEvent)), }
}

impl RenderOnce for NavItem {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors();
        let (open, waiting) = (self.selected, self.waiting);
        let panel = self.key.is_some();
        let words = if open { c.text } else { c.muted };
        // Keep the whole word beside the key even when the count grows to 99+.
        let count = self.count.as_ref().map(|count| count.width(window));
        let ty = if count.is_some_and(|width| width > Density::Read.control()) {
            Type::Small
        } else if open && !panel {
            Type::Strong
        } else {
            Type::Body
        };
        let icon = if waiting {
            crate::gui::icons::EDIT
        } else {
            self.icon
        };
        let icon = super::icon(icon, Type::Body, words).w(px(22.)).pl(XS);
        let edge = if count.is_some() { XS } else { px(0.) };
        let mut mark = (open || waiting).then(|| {
            div()
                .absolute()
                .top_0()
                .left(edge)
                .h_full()
                .w(MARK_WIDTH)
                .rounded(px(1.))
                .bg(if waiting { c.muted } else { c.accent })
        });
        let key = self.key.map(|key| {
            let color = if open { c.text } else { c.faint };
            super::text(Type::Small, color, key).flex_none().pr(XS)
        });
        let label = div().flex_1().min_w_0().ty(ty).truncate();
        #[cfg(test)]
        let label = target(label, format!("id:{}-label", self.press.id));
        let item = h_flex()
            .id(self.press.id.clone())
            .relative()
            .w_full()
            .h(Density::Scan.control())
            .flex_none()
            .rounded(RADIUS_CONTROL)
            .text_color(words)
            .when(open, |item| item.bg(c.selected))
            .when(!open, |item| item.hover(|s| s.bg(c.hover)))
            .children(count.is_none().then_some(icon))
            .child(label.child(self.label.clone()))
            .children(key)
            .children(mark.take_if(|_| count.is_none()))
            .when(!panel, |item| item.aria_selected(open))
            .when(panel, |item| super::expanded(item, &self.label, open));
        let item = if waiting {
            self.press.name = format!("{} (waiting)", self.label).into();
            target(item, self.label)
        } else {
            item
        };
        // A press hides the hint until the pointer leaves, so it never covers the page it opened.
        let quiet = ElementId::from((self.press.id.clone(), "quiet"));
        let quiet = window.use_keyed_state(quiet, cx, |_, _| false);
        if *quiet.read(cx) {
            self.press.hint = None;
        }
        if let Some(click) = self.press.on_click.take() {
            let quiet = quiet.clone();
            self.press.on_click = Some(std::rc::Rc::new(move |event, window, cx| {
                quiet.write(cx, event.mouse_position().is_some());
                click(event, window, cx);
            }));
        }
        let item = item.on_hover(move |over, _, cx| {
            if !over {
                quiet.write(cx, false);
            }
        });
        let item = self.press.on(item, window, cx);
        match self.count {
            Some(count) => h_flex()
                .relative()
                .ml(-XS)
                .child(count)
                .child(div().flex_1().min_w_0().child(item))
                .children(mark)
                .into_any_element(),
            None => item.into_any_element(),
        }
    }
}
