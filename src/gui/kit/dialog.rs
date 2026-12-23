use crate::gui::theme::{DIALOG_INSET, FORM_WIDTH, L, S, Type, XS, colors};
use gpui::{
    AnyElement, App, ElementId, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, anchored, deferred, div,
    point, prelude::*, px,
};
use gpui_component::FocusTrapElement;
use std::rc::Rc;

pub fn escape_open_dialog(window: &mut Window, cx: &mut App) -> bool {
    let escape = super::layer::get(window, cx).and_then(|layers| layers.dialog.clone());
    let open = escape.is_some();
    if let Some(escape) = escape {
        window.defer(cx, move |window, cx| escape(window, cx));
    }
    open
}

pub fn open_layer(window: &Window, cx: &mut App, escape: super::OnAct) {
    super::layer::of(window, cx).dialog = Some(escape);
}

pub fn any_open(window: &Window, cx: &App) -> bool {
    super::layer::get(window, cx).is_some_and(|layers| layers.dialog.is_some())
}

#[derive(IntoElement)]
pub struct Dialog {
    id: ElementId,
    title: SharedString,
    wide: gpui::Pixels,
    review_height: Option<gpui::Pixels>,
    body: Vec<AnyElement>,
    choices: super::message::Choices<super::Button>,
    lead: Option<super::Button>,
    on_escape: Option<super::OnAct>,
    on_save: Option<super::OnAct>,
    initial_focus: Option<FocusHandle>,
}

impl Dialog {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            wide: FORM_WIDTH,
            review_height: None,
            body: Vec::new(),
            choices: super::message::Choices::new(),
            lead: None,
            on_escape: None,
            on_save: None,
            initial_focus: None,
        }
    }

    pub fn present(self, window: &Window, cx: &mut App) -> AnyElement {
        // The buttons of the page behind are not primary.
        let mut safe = self.choices.safe.iter().rev();
        let action = safe.find(|action| action.is_primary());
        let owner = action.map_or(&self.id, |action| action.element_id());
        super::layer::of(window, cx).primary = Some(owner.clone());
        self.into_any_element()
    }

    pub fn action(mut self, action: super::Button) -> Self {
        self.choices.push(action, std::convert::identity);
        self
    }

    properties! {
        wide(gpui::Pixels),
        /// The body keeps this height whatever it shows.
        review_height(gpui::Pixels),
        initial_focus(FocusHandle),
        /// A quiet action at the start of the line. The other actions stay in their places when it
        /// comes and goes.
        lead(super::Button),
        on_save(fn()),
        on_escape(fn()),
    }
}

impl ParentElement for Dialog {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.body.extend(elements);
    }
}

impl RenderOnce for Dialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors();
        let child = |name: &'static str| ElementId::from((self.id.clone(), name));
        let focus = super::focus::own_handle(&self.id, window, cx);
        let safe = super::focus::own_handle(&child("safe"), window, cx);
        let opened = window.use_keyed_state(child("opened"), cx, |_, _| false);
        // Give the keyboard to the first safe action.
        let mut choices = self.choices;
        let safe_at = choices.safe.iter().position(|action| !action.is_primary());
        if let Some(at) = safe_at {
            let action = choices.safe.remove(at).focus_handle(&safe);
            choices.safe.insert(at, action);
        }
        if !*opened.read(cx) {
            opened.update(cx, |opened, _| *opened = true);
            let first = safe_at.map_or(&focus, |_| &safe);
            window.focus(self.initial_focus.as_ref().unwrap_or(first), cx);
        }
        let viewport = window.viewport_size();
        let width = (viewport.width - DIALOG_INSET * 2.0).min(self.wide);
        let escape = self.on_escape.unwrap_or_else(|| Rc::new(|_, _| {}));
        open_layer(window, cx, escape);
        let line = choices
            .row()
            .when(self.review_height.is_none(), |line| line.justify_end());
        let lead = self.lead.map(super::Button::at_text_edge);
        let line = super::h_flex()
            .flex_none()
            .pt(S)
            .gap(L)
            .children(lead)
            .child(line.flex_1());
        let body = super::v_flex().gap(XS).children(self.body);
        let body = super::scroll_column(child("body"), body).reading();
        let frame = div().min_h_0().flex_shrink(1.);
        let body = match self.review_height {
            Some(height) => frame.h(height).child(body),
            None => frame.flex().flex_col().child(body.fit()),
        };
        let frame = super::menu::raised()
            .id(self.id.clone())
            .track_focus(&focus)
            .when_some(self.on_save, |frame, save| {
                frame.on_action(move |_: &crate::gui::Save, window, cx| save(window, cx))
            })
            .role(gpui::Role::Dialog)
            .aria_label(self.title.clone())
            .flex()
            .flex_col()
            .gap(XS)
            .w(width)
            .max_h(viewport.height - DIALOG_INSET * 2.0)
            .p(L)
            .child(super::text::text(Type::Section, c.text, self.title.clone()))
            .child(body)
            .child(line)
            .focus_trap(child("trap"), &focus);
        let backdrop = div()
            .id(child("backdrop"))
            .w(viewport.width)
            .h(viewport.height)
            .bg(c.backdrop)
            .occlude();
        // Tests: text painted before the backdrop is covered (`kit::covered`).
        #[cfg(test)]
        let backdrop = super::covered(backdrop);
        deferred(
            anchored().position(point(px(0.0), px(0.0))).child(
                backdrop
                    // Ctrl+F finds only in the dialog while it is open (`kit::find`).
                    .child(super::find::layer_start())
                    .flex()
                    .flex_col()
                    .items_center()
                    .pt(DIALOG_INSET)
                    .child(frame),
            ),
        )
        .with_priority(2)
    }
}
