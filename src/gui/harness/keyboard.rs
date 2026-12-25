//! Where the keyboard is after each input. Every test of the window runs this check.
use super::kit::{self, probe};
use super::{Pixels, PlatformInput, SplatRoot};
use gpui::{App, Bounds, FocusHandle, Keystroke, Point, WeakFocusHandle, Window, px, size};

/// These keys move the view and not the keyboard, or leave the caret at an end that can be far away.
const VIEW_KEYS: [&str; 3] = ["pageup", "pagedown", "ctrl-s"];
const ROW_KEYS: [&str; 4] = ["up", "down", "home", "end"];

struct Holder {
    focus: WeakFocusHandle,
    names: Vec<String>,
    text: bool,
    /// The page chose it after a control went away, so it is no place to go back to.
    chosen: bool,
}

impl Holder {
    fn is(&self, now: &FocusHandle, names: &[String]) -> bool {
        self.focus == *now || self.names.iter().any(|name| names.contains(name))
    }

    fn on(&self, page: &FocusHandle, window: &Window) -> bool {
        let focus = self.focus.upgrade();
        focus.is_some_and(|focus| page.contains(&focus, window))
    }

    fn drawn(&self, window: &Window) -> bool {
        let focus = self.focus.upgrade();
        focus.is_some_and(|focus| focus.is_rendered(window))
    }
}

#[derive(Default)]
pub(super) struct Keyboard {
    /// The DM did something that no check has seen, and the key if it was one.
    acted: bool,
    key: Option<String>,
    page: Option<(crate::Page, Option<uuid::Uuid>)>,
    trail: Vec<Holder>,
    caret: Option<Point<Pixels>>,
}

impl Keyboard {
    pub(super) fn sends(&mut self, input: &PlatformInput) {
        match input {
            PlatformInput::KeyUp(_) | PlatformInput::MouseUp(_) => {}
            PlatformInput::KeyDown(event) => self.key(&event.keystroke),
            _ => self.begins(None),
        }
    }

    pub(super) fn key(&mut self, key: &Keystroke) {
        let held = key.modifiers;
        let held = [
            (held.control, "ctrl-"),
            (held.alt, "alt-"),
            (held.shift, "shift-"),
        ];
        let held = held.iter().filter_map(|(on, name)| on.then_some(*name));
        self.begins(Some(held.chain([&*key.key]).collect()));
    }

    fn begins(&mut self, key: Option<String>) {
        // What the test did inside the app since the last check is no answer to this input.
        probe::take_landed();
        (self.acted, self.key) = (true, key);
    }

    pub(super) fn check(&mut self, root: &SplatRoot, window: &Window, cx: &App) {
        let (key, landed) = (self.key.take(), probe::take_landed());
        let acted = std::mem::take(&mut self.acted);
        let now = window.focused(cx);
        let Some(now) = now.filter(|_| root.pages.reader.preview.is_none()) else {
            return;
        };
        let here = probe::focused();
        let mut names = here.map_or_else(Vec::new, |(at, _)| probe::names_at(at));
        names.truncate(4);
        let shown = (root.app.page, root.app.campaigns.active_id());
        if self.page.replace(shown) != Some(shown) {
            self.trail.clear();
        }
        // The page of a session opens at the caret that the DM left, and its view stays.
        let in_place = landed == Some("in place");
        let arrived = self.trail.last().is_none_or(|last| last.focus != now)
            && landed != Some("back")
            && !in_place;
        let moved = (arrived, in_place);
        if let Err(place) = self.in_view(key.as_deref(), moved, here, window, cx) {
            panic!(
                "After {key:?} on {shown:?} the DM does not see the keyboard on {names:?}: {place}"
            );
        }

        // The first place of the page is for a page that just opened. A canvas takes the keyboard
        // itself, and words beside a page go into the note.
        let own = kit::field::typing(window)
            || crate::gui::pages::canvas::board_focus(root).as_ref() == Some(&now);
        let chosen = matches!(landed, Some("home" | "first"));
        let passed = acted && !own && chosen;
        let last = self.trail.last();
        let gone = last.filter(|old| passed && old.focus != now && !old.drawn(window));
        if let Some(old) = gone {
            // The fields of a form go with it. No words go into a text that the DM left.
            let mut before = self.trail.iter().rev().skip(1);
            let before = before.find(|held| !held.text || held.is(&now, &names));
            let before = before.filter(|held| !held.chosen && !held.is(&now, &names));
            if let Some(before) = before.filter(|held| held.on(&root.focus, window)) {
                panic!(
                    "{:?} went away on {shown:?}, and the keyboard went to {names:?}, not back to {:?}",
                    old.names, before.names
                );
            }
        }
        let mut chosen = chosen && !self.trail.is_empty();
        if let Some(at) = self.trail.iter().position(|held| held.is(&now, &names)) {
            chosen |= self.trail[at].chosen;
            self.trail.truncate(at);
        }
        let (focus, text) = (now.downgrade(), kit::pane_step::in_text(window));
        let once = kit::pane_step::no_return(window, cx);
        assert!(
            !once || landed != Some("back"),
            "The keyboard came back by itself to {names:?}, which acts again on Enter"
        );
        self.trail.push(Holder {
            focus,
            names,
            text,
            chosen: chosen || once,
        });
    }

    /// A key that moves the keyboard or the caret ends with it in view. A return keeps the place of
    /// its pane.
    fn in_view(
        &mut self,
        key: Option<&str>,
        (arrived, in_place): (bool, bool),
        control: Option<(Bounds<Pixels>, Bounds<Pixels>)>,
        window: &Window,
        cx: &App,
    ) -> Result<(), String> {
        let caret = probe::caret();
        let inside = caret.map(|(at, field, _)| at.origin - field.origin);
        let typed = std::mem::replace(&mut self.caret, inside) != inside && !in_place;
        let Some(key) = key.filter(|key| !VIEW_KEYS.contains(key)) else {
            return Ok(());
        };
        let row = probe::seen("Keyboard row").pop();
        let (at, view) = match (caret, row, control) {
            (Some((at, _, view)), ..) if typed || arrived => (at, view),
            (None, Some(row), _) if arrived || ROW_KEYS.contains(&key) => row,
            (None, None, Some(control)) if arrived => control,
            _ => return Ok(()),
        };
        if cut(
            at,
            view.intersect(&Bounds::new(Default::default(), window.viewport_size())),
        ) {
            return Err(format!("{at:?} is cut off by {view:?}"));
        }
        // A tile or a page reaches around the bar.
        let bar = kit::results::beside_keyboard(window, cx).filter(|bar| {
            caret.is_none()
                && at.size.height < bar.size.height * 2.
                && bar.dilate(px(-1.)).intersects(&at)
        });
        bar.map_or(Ok(()), |bar| {
            Err(format!("{at:?} is under the result bar {bar:?}"))
        })
    }
}

/// A control that fits shows whole. A larger one shows a part that the DM can read.
fn cut(at: Bounds<Pixels>, room: Bounds<Pixels>) -> bool {
    let least = size(px(24.), px(24.));
    let seen = at.intersect(&room).size;
    let short = |seen: Pixels, own: Pixels, room: Pixels, least: Pixels| {
        seen + px(1.) < if own <= room { own } else { least }
    };
    short(seen.width, at.size.width, room.size.width, least.width)
        || short(seen.height, at.size.height, room.size.height, least.height)
}
