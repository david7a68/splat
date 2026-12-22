//! A stand-alone kit window. It never constructs Splat or restores a window.
use super::{Gallery, Host, kit};
use crate::gui::{self, keys, keys::AppKey, theme};
use gpui::{
    Context, FocusHandle, InteractiveElement, IntoElement, ParentElement, Render, Styled, Window,
};

pub(super) struct Browser {
    samples: Gallery,
    focus: FocusHandle,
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
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let lost = cx.on_focus_lost(window, |root, window, cx| {
            kit::menu::take_lost_focus(&root.focus, window, cx);
        });
        let escape = cx.intercept_keystrokes(|event, window, cx| {
            if event.keystroke.key == "escape"
                && !event.keystroke.modifiers.modified()
                && !kit::field::clears_on_escape(window)
                && (kit::menu::close_open_popup(window, cx)
                    || kit::dialog::escape_open_dialog(window, cx))
            {
                cx.stop_propagation();
            }
        });
        Self {
            samples: Gallery::default(),
            focus,
            _keys: vec![lost, escape, kit::menu::watch_keys(cx)],
        }
    }
}

impl Render for Browser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        gui::begin_kit_frame(window, cx);
        kit::focus::note_focus(window, cx);
        kit::find::begin_frame(window, cx);
        kit::undo_key::begin_frame(window, cx);
        if window.focused(cx).is_none() {
            window.focus(&self.focus, cx);
        }
        gui::window_surface()
            .key_context("SplatRoot")
            .px(theme::M)
            .py(theme::S)
            .capture_any_mouse_down(move |event, window, cx| {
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
            .on_action(
                cx.listener(|root, &keys::Press(key), window, cx| match key {
                    AppKey::Quit => window.remove_window(),
                    AppKey::FullScreen => window.toggle_fullscreen(),
                    AppKey::NextPane => keys::step_pane(true, &root.focus, window, cx),
                    AppKey::PreviousPane => keys::step_pane(false, &root.focus, window, cx),
                    AppKey::NextTab => keys::step_tab(true, window, cx),
                    AppKey::PreviousTab => keys::step_tab(false, window, cx),
                    _ => {}
                }),
            )
            .on_key_down(cx.listener(|root, event, window, cx| {
                if keys::is(AppKey::Undo, event, cx) {
                    gui::press_undo(event, &root.focus, window, cx);
                }
            }))
            .child(super::render(self, window, cx).track_focus(&self.focus))
            .child(kit::undo_key::end_frame(self.focus.clone()))
    }
}
