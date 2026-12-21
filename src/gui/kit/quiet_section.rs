use crate::gui::kit::v_flex;
use crate::gui::theme::{S, XS, colors};
use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, prelude::*,
};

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

    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    event_handler!(on_toggle(&bool));

    pub fn children_when_open(
        mut self,
        make: impl FnOnce(&mut Window, &mut App) -> Vec<AnyElement> + 'static,
    ) -> Self {
        self.later = Some(Box::new(make));
        self
    }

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
        let on_toggle = self.on_toggle;
        let header = super::fold::compact_header(
            self.id.clone(),
            self.title.clone(),
            is_open,
            super::text::secondary_text(self.title),
        )
        .pr(XS)
        .cursor_pointer()
        .hover(|s| s.bg(c.hover))
        .on_click(move |_, window, cx| {
            match (&kept, &on_toggle) {
                (Some(open), _) => open.update(cx, |open, _| *open = !*open),
                (None, Some(on_toggle)) => on_toggle(&!is_open, window, cx),
                (None, None) => {}
            }
            window.refresh();
        });
        let keyboard = super::focus::own_handle(&self.id, window, cx).tab_stop(true);
        let header =
            super::focus::tab_stop(header, &keyboard, super::focus::Ring::Border, window, cx);
        v_flex().child(header).when(is_open, |section| {
            let later = self.later.map(|make| make(window, cx)).unwrap_or_default();
            section.child(
                v_flex()
                    .gap(S)
                    .pl(S)
                    .children(self.children)
                    .children(later),
            )
        })
    }
}
