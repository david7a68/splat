use super::FoldHeading;
use crate::gui::icons;
use crate::gui::kit::v_flex;
use crate::gui::theme::{ICON_SLOT, S, Type, XS, colors};
use gpui::{
    AnyElement, App, ElementId, IntoElement, ParentElement, RenderOnce, SharedString, Styled,
    Window, div, prelude::*, px,
};
use std::rc::Rc;

type OnToggle = Rc<dyn Fn(&bool, &mut Window, &mut App)>;
type Later = Box<dyn FnOnce(&mut Window, &mut App) -> Vec<AnyElement>>;

/// Words that fold away under their title. It keeps its own state unless `on_toggle` is given.
#[derive(IntoElement)]
pub struct Section {
    id: ElementId,
    title: SharedString,
    open: bool,
    quiet: bool,
    blocked: Option<SharedString>,
    on_toggle: Option<OnToggle>,
    warning: bool,
    focus: bool,
    body: Vec<AnyElement>,
    later: Option<Later>,
}

/// A [`Section`] of small words, closed at first.
pub struct QuietSection;

impl QuietSection {
    #[expect(clippy::new_ret_no_self, reason = "it is a quiet `Section`")]
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Section {
        Section {
            quiet: true,
            ..Section::new(id, title, false)
        }
    }
}

impl Section {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>, open: bool) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            open,
            quiet: false,
            blocked: None,
            on_toggle: None,
            warning: false,
            focus: false,
            body: Vec::new(),
            later: None,
        }
    }

    properties! { open(bool), blocked(reason), warning, focus(bool), }

    pub fn children_when_open(
        mut self,
        make: impl FnOnce(&mut Window, &mut App) -> Vec<AnyElement> + 'static,
    ) -> Self {
        self.later = Some(Box::new(make));
        self
    }

    event_handler!(on_toggle(&bool));
}

impl ParentElement for Section {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.body.extend(elements);
    }
}

impl RenderOnce for Section {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let first = self.open;
        let kept = self.on_toggle.is_none().then(|| {
            let id = ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "open".into());
            window.use_keyed_state(id, cx, move |_, _| first)
        });
        let find = super::find::searching(window, cx);
        let held = find.clone().filter(|find| find.holds(&self.id));
        let open = held.is_some() || kept.as_ref().map_or(self.open, |kept| *kept.read(cx));
        let keyboard = super::focus::own_handle(&self.id, window, cx);
        if self.focus {
            window.focus(&keyboard, cx);
        }
        let on_toggle = self.on_toggle;
        let c = colors();
        let heading = FoldHeading::new(self.id.clone(), self.title.clone(), open)
            .focus_handle(Some(keyboard))
            .blocked(self.blocked)
            .on_toggle(move |to, window, cx| {
                if let Some(find) = &held {
                    find.let_go();
                }
                match (&kept, &on_toggle) {
                    (Some(kept), _) => {
                        kept.update(cx, |open, _| *open = *to);
                        window.refresh();
                    }
                    (None, Some(on_toggle)) => on_toggle(to, window, cx),
                    (None, None) => {}
                }
            });
        let title = super::text(Type::Strong, c.text, self.title.clone());
        let heading = match (self.quiet, self.warning) {
            (true, _) => heading.small().child(super::secondary_text(self.title)),
            (false, false) => heading.child(title),
            (false, true) => heading
                .child(super::icon(icons::WARN, Type::Strong, c.result.warning).pr(XS))
                .child(title.text_color(c.result.warning)),
        };
        v_flex()
            .child(heading)
            .when(open || find.is_some(), |section| {
                let body = if self.quiet {
                    v_flex().gap(S).pl(S)
                } else {
                    // The buttons of a message reach above its words.
                    let top = if self.warning { XS } else { px(0.) };
                    v_flex().gap(XS).pt(top).pl(ICON_SLOT)
                };
                let later = self.later.map(|make| make(window, cx)).unwrap_or_default();
                let body = body.children(self.body).children(later);
                section.child(match &find {
                    Some(find) => super::find::fold(find, self.id, open, body),
                    None => body.into_any_element(),
                })
            })
            .when(self.focus, |section| {
                section
                    .relative()
                    .child(super::reveal::reveal(super::reveal::Align::Top))
            })
    }
}
