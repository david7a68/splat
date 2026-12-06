//! A quiet section (`design::quiet_section`): a caret and `Small` muted words that open or close
//! the section's content under them. It keeps its own open state under its id and starts
//! closed. Use it for what most readers skip: Technical
//! details, Source and identifiers, a form that waits (`New location…`). A caller that keeps the
//! open state itself (to build a costly body only while open, or to remember it per record)
//! gives `.open(bool)` and `.on_toggle(f)`.
use super::{button::element_name, target};
use crate::gui::icons;
use crate::gui::theme::{FOCUS_WIDTH, MIN_TARGET, RADIUS_CONTROL, S, Type, TypeExt, XS, colors};
use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::*,
};

/// `QuietSection::new(("tech", id), "Technical details").child(…)`.
#[derive(IntoElement)]
pub struct QuietSection {
    id: ElementId,
    title: SharedString,
    open: bool,
    on_toggle: Option<OnToggle>,
    children: Vec<AnyElement>,
    later: Option<Later>,
}

type OnToggle = std::rc::Rc<dyn Fn(&bool, &mut Window, &mut App)>;

/// Content made only while the section is open (`children_when_open`).
type Later = Box<dyn FnOnce(&mut Window, &mut App) -> Vec<AnyElement>>;

impl QuietSection {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            open: false,
            on_toggle: None,
            children: Vec::new(),
            later: None,
        }
    }

    /// The caller keeps whether it is open: it shows `open`, and a press gives the new state to
    /// `on_toggle` (give both).
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// The DM opened (`true`) or closed it; with `open`, the caller keeps the state.
    pub fn on_toggle(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(std::rc::Rc::new(handler));
        self
    }

    /// Content that `make` makes only while the section is open, after its children: a closed
    /// section of many rows costs its frame nothing for them.
    pub fn children_when_open(
        mut self,
        make: impl FnOnce(&mut Window, &mut App) -> Vec<AnyElement> + 'static,
    ) -> Self {
        self.later = Some(Box::new(make));
        self
    }

    /// Start open (a short list), until the DM closes it.
    pub fn default_open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }
}

impl ParentElement for QuietSection {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for QuietSection {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors();
        let first = self.open;
        let kept = self.on_toggle.is_none().then(|| {
            window.use_keyed_state(
                ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "open".into()),
                cx,
                move |_, _| first,
            )
        });
        let is_open = kept.as_ref().map_or(self.open, |open| *open.read(cx));
        let on_toggle = self.on_toggle.clone();
        let header = div()
            .id(self.id.clone())
            .flex()
            .flex_row()
            .items_center()
            .gap(XS)
            .min_h(MIN_TARGET)
            .px(XS)
            .ml(-XS)
            .rounded(RADIUS_CONTROL)
            .cursor_pointer()
            .hover(|s| s.bg(c.hover))
            .role(gpui::Role::Button)
            .aria_label(self.title.clone())
            .on_click(move |_, window, cx| {
                match (&kept, &on_toggle) {
                    (Some(open), _) => open.update(cx, |open, _| *open = !*open),
                    (None, Some(on_toggle)) => on_toggle(&!is_open, window, cx),
                    (None, None) => {}
                }
                window.refresh();
            })
            .child(div().icon_font(Type::Small).text_color(c.muted).child(
                SharedString::new_static(if is_open {
                    icons::DOWN
                } else {
                    icons::phosphor::CARET_RIGHT
                }),
            ))
            .child(super::text::text(Type::Small, c.muted, self.title.clone()));
        let keyboard = super::focus::own_handle(&self.id, window, cx).tab_stop(true);
        let header =
            super::focus::tab_stop(header, &keyboard, super::focus::Ring::Border, window, cx);
        let header = target(header, self.title.clone());
        let header = target(header, element_name(&self.id));
        div()
            .flex()
            .flex_col()
            .child(header)
            .when(is_open, |section| {
                let later = self.later.map(|make| make(window, cx)).unwrap_or_default();
                section.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(S)
                        .pl(S)
                        .children(self.children)
                        .children(later),
                )
            })
    }
}
