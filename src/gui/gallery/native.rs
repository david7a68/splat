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

    fn room(&self, window: &Window, _: &gpui::App) -> gpui::Pixels {
        window.viewport_size().width - theme::M * 2.0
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
            // Check before dispatch, even if the last press moved focus into a field.
            // A window with panel shortcuts calls keys::hold_panel_toggle after this check.
            if kit::key_table::waiting(&event.keystroke, window, cx) {
                return cx.stop_propagation();
            }
            if event.keystroke.key == "escape"
                && !event.keystroke.modifiers.modified()
                && !kit::field::keeps_escape(window)
                && (kit::menu::close_open_popup(window, cx)
                    || kit::dialog::escape_open_dialog(window, cx))
            {
                cx.stop_propagation();
            }
        });
        let activation = cx.observe_window_activation(window, |_, window, cx| {
            if !window.is_window_active() {
                kit::key_table::deactivate(window, cx);
            }
        });
        Self {
            samples: Gallery::default(),
            focus,
            _keys: vec![lost, escape, activation, kit::menu::watch_keys(cx)],
        }
    }
}

impl Render for Browser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        gui::begin_kit_frame(window, cx);
        kit::focus::note_focus(window, cx);
        kit::find::begin_frame(window, cx);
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
            .child(
                super::render(self, window, cx)
                    .track_focus(&self.focus)
                    .on_any_mouse_down(|_, window, _| window.prevent_default()),
            )
    }
}
