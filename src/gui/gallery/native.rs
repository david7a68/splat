//! A stand-alone kit window. It never constructs Splat or restores a window.
use super::{Gallery, Host, kit};
use crate::gui::{self, keys, theme};
use gpui::{
    Context, FocusHandle, InteractiveElement, IntoElement, ParentElement, Render, Styled, Window,
};

pub(super) struct Browser {
    samples: Gallery,
    focus: FocusHandle,
    cards: kit::link_card::Owner,
    _keys: Vec<gpui::Subscription>,
}

impl Host for Browser {
    fn page_focus(&self) -> &FocusHandle {
        &self.focus
    }

    fn gallery(&self) -> &Gallery {
        &self.samples
    }

    fn gallery_mut(&mut self) -> &mut Gallery {
        &mut self.samples
    }
}

impl Browser {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // The built-in spell link in Controls needs no campaign.
        let context = crate::state_context::StateContext::new();
        if let Ok(index) = crate::lookup::ContentIndex::load(&[], None) {
            context.set(crate::requests::LINK_INDEX, std::sync::Arc::new(index));
        }
        cx.set_global(kit::markdown::Host(context));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let lost = cx.on_focus_lost(window, |root, window, cx| {
            window.focus(&root.focus, cx);
        });
        let activation = cx.observe_window_activation(window, |_, window, cx| {
            kit::undo_key::activation(window, cx);
            if !window.is_window_active() {
                kit::markdown::select::cancel(window, cx);
            }
        });
        let cards = kit::link_card::Owner::default();
        let owner = cards.clone();
        let escape = cx.intercept_keystrokes(move |event, window, cx| {
            if kit::link_card::page_key(&owner, &event.keystroke, window) {
                cx.stop_propagation();
                return;
            }
            if event.keystroke.key == "escape"
                && !event.keystroke.modifiers.modified()
                && (kit::link_card::escape(&owner, window, cx)
                    || (!kit::field::clears_on_escape(window)
                        && (kit::menu::escape_open_popup(window, cx)
                            || kit::dialog::escape_open_dialog(window, cx))))
            {
                cx.stop_propagation();
            }
        });
        Self {
            samples: Gallery {
                map: super::ford(),
                ..Gallery::default()
            },
            focus,
            cards,
            _keys: vec![lost, activation, escape, kit::menu::watch_keys(cx)],
        }
    }

    fn view(&self) -> u64 {
        self.samples.page as u64 * 2 + u64::from(self.samples.dialog)
    }
}

impl Render for Browser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        gui::begin_kit_frame(&self.cards, window, cx);
        let context = &cx.global::<kit::markdown::Host>().0;
        if let Some(ask) = crate::rolls::take_ask(context, None)
            && let Some(crate::rolls::RailPreview::Number(roll)) =
                crate::rolls::preview(context, &ask)
        {
            self.samples.receipt = Some(roll.detail.into());
        }
        kit::focus::note_focus(window, cx);
        kit::find::begin_frame(window, cx);
        kit::undo_key::begin_frame(self.view(), window, cx);
        if window.focused(cx).is_none() {
            window.focus(&self.focus, cx);
        }
        let cards = self.cards.clone();
        gui::window_surface()
            .key_context("SplatRoot")
            .px(theme::M)
            .py(theme::S)
            .capture_any_mouse_down(move |event, window, cx| {
                kit::link_card::pressed(&cards, window, cx);
                if kit::menu::press_outside(event.position, event.button, window, cx) {
                    cx.stop_propagation();
                }
            })
            .on_any_mouse_down(cx.listener(|root, _, window, cx| {
                if !window.default_prevented() {
                    window.focus(&root.focus, cx);
                    window.prevent_default();
                }
            }))
            .capture_key_down(|_, _, _| {})
            .on_action(|_: &keys::Quit, window, _| window.remove_window())
            .on_action(|_: &keys::FullScreen, window, _| window.toggle_fullscreen())
            .on_action(cx.listener(|root, _: &keys::NextPane, window, cx| {
                kit::pane_step::step(true, &root.focus, window, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|root, _: &keys::PreviousPane, window, cx| {
                kit::pane_step::step(false, &root.focus, window, cx);
                cx.notify();
            }))
            .on_action(|_: &keys::NextTab, window, cx| keys::step_tab(true, window, cx))
            .on_action(|_: &keys::PreviousTab, window, cx| keys::step_tab(false, window, cx))
            .on_action(kit::markdown::select::copy)
            .on_key_down(cx.listener(|root, event, window, cx| {
                if keys::is(keys::AppKey::Undo, event, cx) {
                    gui::press_undo(event, &root.focus, root.view(), window, cx);
                }
            }))
            .capture_key_up(|event, window, cx| kit::undo_key::key_up(event, window, cx))
            .child(super::render(self, window, cx).track_focus(&self.focus))
            .child(kit::undo_key::end_frame(self.focus.clone()))
            .child(kit::markdown::select::end_frame(self.focus.clone()))
    }
}
