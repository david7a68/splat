use super::{button::Press, h_flex, target};
use crate::gui::theme::{
    Density, MARK_WIDTH, MIN_TARGET, RADIUS_CONTROL, Type, TypeExt, XS, colors,
};
use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};

/// So that the names stand over the words of the statuses.
const ICON_WIDTH: Pixels = px(24.);

/// A page of the rail, or, with a key, a panel beside the page.
#[derive(IntoElement)]
pub struct NavItem {
    press: Press,
    icon: &'static str,
    label: SharedString,
    key: Option<SharedString>,
    selected: bool,
    waiting: bool,
    compact: bool,
    count: Option<super::Button>,
    room: Pixels,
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
            compact: false,
            count: None,
            room: Pixels::MAX,
        }
    }

    /// `count` is a button of its own before the key. In a narrow rail (`room`) the key gives way,
    /// and the hint still has it.
    pub fn count(mut self, count: Option<super::Button>, room: Pixels) -> Self {
        (self.count, self.room) = (count, room);
        self
    }

    properties! { key(text), selected(bool), waiting(bool), compact, }
    properties! { in press: hint(text), on_click(fn(&gpui::ClickEvent)), }
}

impl RenderOnce for NavItem {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors();
        let (open, waiting) = (self.selected, self.waiting);
        let panel = self.key.is_some();
        let words = if open { c.text } else { c.muted };
        let ty = if open && !panel {
            Type::Strong
        } else {
            Type::Body
        };
        if let (Some(count), Some(key)) = (&self.count, &self.key) {
            use super::measure::width;
            let words = width(window, ty, &self.label) + width(window, Type::Small, key);
            let needed = ICON_WIDTH + words + count.width(window) + XS * 2.;
            self.key.take_if(|_| needed > self.room);
        }
        let icon = if waiting {
            crate::gui::icons::EDIT
        } else {
            self.icon
        };
        // The icon stands clear of the mark of the open page and of the name.
        let icon = super::icon(icon, Type::Prose, words).w(ICON_WIDTH).pl(XS);
        let mark = (open || waiting).then(|| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .h_full()
                .w(MARK_WIDTH)
                .rounded(px(1.))
                .bg(if waiting { c.muted } else { c.accent })
        });
        let key = self.key.map(|key| {
            let color = if open { c.text } else { c.faint };
            super::text(Type::Small, color, key).flex_none().pr(XS)
        });
        let (key, key_after) = match self.count {
            None => (key, None),
            Some(_) => (None, key),
        };
        let label = div().flex_1().min_w_0().ty(ty).truncate();
        // A test compares these places while a count or a key beside them changes.
        let icon = super::target(icon, format!("icon of {}", self.label));
        let label = super::target(label, format!("word of {}", self.label));
        let item = h_flex()
            .id(self.press.id.clone())
            .relative()
            .w_full()
            .h(if self.compact {
                MIN_TARGET
            } else {
                Density::Scan.control()
            })
            .flex_none()
            .rounded(RADIUS_CONTROL)
            .text_color(words)
            .when(open, |item| item.bg(c.selected))
            .when(!open, |item| item.hover(|s| s.bg(c.hover)))
            .child(icon)
            .child(label.child(super::markdown::select::label(self.label.clone())))
            .children(key)
            .children(mark)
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
        let click = self.press.on_click.clone();
        let after = ElementId::from((self.press.id.clone(), "key"));
        let item = self.press.on(item, window, cx);
        let Some(count) = self.count else {
            return item.into_any_element();
        };
        let key = key_after.map(|key| {
            let key = div().id(after).child(key);
            key.when_some(click, |key, click| {
                key.on_click(move |event, window, cx| click(event, window, cx))
            })
        });
        h_flex()
            .rounded(RADIUS_CONTROL)
            .when(open, |row| row.bg(c.selected))
            .child(div().flex_1().min_w_0().child(item))
            .child(count)
            .children(key)
            .into_any_element()
    }
}
