//! Ctrl+N. The page shown names one act for it while the page is built, and the key presses that act.
use super::{Button, Chord, MenuButton, OnAct};
use gpui::{App, ClickEvent, SharedString, Window};
use std::rc::Rc;

pub const CHORD: Chord = Chord::Ctrl("n");

#[derive(Clone)]
pub(super) struct NewAct {
    words: SharedString,
    press: OnAct,
}

/// The first act that asks for the key in a frame has it. Returns whether this one does.
pub fn claim(
    words: impl Into<SharedString>,
    press: impl Fn(&mut Window, &mut App) + 'static,
    window: &Window,
    cx: &mut App,
) -> bool {
    let place = &mut super::layer::of(window, cx).new_act;
    let free = place.is_none();
    if free {
        let (words, press) = (words.into(), Rc::new(press));
        *place = Some(NewAct { words, press });
    }
    free
}

/// What the key does on this page.
pub fn words(window: &Window, cx: &App) -> Option<SharedString> {
    let act = super::layer::get(window, cx)?.new_act.as_ref()?;
    Some(act.words.clone())
}

pub fn press(window: &mut Window, cx: &mut App) {
    let act = super::layer::get(window, cx).and_then(|layers| layers.new_act.clone());
    if let Some(act) = act {
        (act.press)(window, cx);
    }
}

/// The hint of a button that does what the key does on its page.
pub fn hint(words: &str) -> String {
    format!("{words} ({})", CHORD.words())
}

impl Button {
    /// Ctrl+N presses this button, and its hint says so. When the button is blocked, the key moves
    /// the keyboard to it, which shows the reason.
    pub fn new_key(self, window: &mut Window, cx: &mut App) -> Self {
        let click = self.press.on_click.clone();
        self.new_key_for(window, cx, move |window, cx| {
            if let Some(click) = &click {
                click(&ClickEvent::default(), window, cx);
            }
        })
    }

    pub(super) fn new_key_for(
        mut self,
        window: &mut Window,
        cx: &mut App,
        press: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        let (keyboard, _) = self.press.keyboard(window, cx);
        let blocked = self.press.blocked.is_some();
        let act = move |window: &mut Window, cx: &mut App| {
            if blocked {
                window.focus(&keyboard, cx);
                window.refresh();
            } else {
                press(window, cx);
            }
        };
        if claim(self.press.name.clone(), act, window, cx) {
            let words = self.press.hint.as_ref().unwrap_or(&self.press.name);
            self.press.hint = Some(hint(words).into());
        }
        self
    }
}

impl MenuButton {
    /// Ctrl+N opens this menu.
    pub fn new_key(self, window: &mut Window, cx: &mut App) -> Self {
        let id = self.id.clone();
        self.map_button(|button| {
            button.new_key_for(window, cx, move |window, cx| {
                super::menu::open_popup(id.clone(), window, cx);
            })
        })
    }
}
