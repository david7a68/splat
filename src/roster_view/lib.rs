//! The rows of a fight, their menus and the fight's keys. The desktop holds the fight.
use encounter_run::{Participant, Phase, Run};
use gpui::{App, ClickEvent, ElementId, IntoElement, Pixels, Window, div, prelude::*, px};
use splat_content::content;
use splat_content_ui::{library, lookup, rolls};
use splat_design::{design, state_context::StateContext};
use splat_encounters_ui::encounter_run;
use splat_gui_kit::gui;
use std::rc::Rc;

#[path = "../gui/pages/run/roster.rs"]
pub mod roster;
#[path = "../gui/pages/run/run_key.rs"]
mod run_key;
pub use run_key::{KEYS, RunKey};

/// Below this width who is next stands under the turn, and `Log` and `Prep` are in the menu.
pub const NARROW: Pixels = px(560.0);

/// A connected account does not mean that changes reach the players.
pub const COMBAT_SYNC_OFF: &str = "Combat sync off";

pub type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
pub type OnPlain = Box<dyn Fn(&mut Window, &mut App)>;
type Change<'a> = &'a dyn Fn(&mut Run, &mut Window, &mut App);
type Update = dyn Fn(Change, &mut Window, &mut App);
type OnAsk = dyn Fn(&str, &Ask, &mut Window, &mut App);

/// What a row needs from outside the fight.
pub enum Ask {
    Conflict,
    SyncError,
    Rule(lookup::EntryFile),
}

type InRow = Box<dyn Fn(&mut Run, usize, &mut Window, &mut App)>;

pub enum Press {
    Run(InRow),
    Ask(Ask),
}

pub fn in_row(act: impl Fn(&mut Run, usize) + 'static) -> Press {
    Press::Run(Box::new(move |run, index, _, _| act(run, index)))
}

/// The way from a control back to the fight.
#[derive(Clone)]
pub struct Host {
    run: Rc<Update>,
    ask: Rc<OnAsk>,
    ctx: StateContext,
}

impl Host {
    pub fn new(
        ctx: StateContext,
        run: impl Fn(Change, &mut Window, &mut App) + 'static,
        ask: impl Fn(&str, &Ask, &mut Window, &mut App) + 'static,
    ) -> Self {
        let (run, ask) = (Rc::new(run), Rc::new(ask));
        Self { run, ask, ctx }
    }

    /// A press on a row acts on that participant, wherever it stands by then.
    fn on_row(&self, p: &Participant, press: Press) -> OnClick {
        let (host, key) = (self.clone(), p.key.clone());
        match press {
            Press::Run(act) => Box::new(move |_, window, cx| {
                let act = |run: &mut Run, window: &mut Window, cx: &mut App| {
                    if let Some(index) = run.row_of(&key) {
                        act(run, index, window, cx);
                    }
                };
                (host.run)(&act, window, cx)
            }),
            Press::Ask(ask) => Box::new(move |_, window, cx| (host.ask)(&key, &ask, window, cx)),
        }
    }

    fn on_plain(&self, act: impl Fn(&mut Run) + 'static) -> OnPlain {
        let host = self.clone();
        Box::new(move |window, cx| (host.run)(&|run, _, _| act(run), window, cx))
    }

    fn on_value<E: ?Sized>(
        &self,
        act: impl Fn(&mut Run, &E) + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        let host = self.clone();
        move |value, window, cx| (host.run)(&|run, _, _| act(run, value), window, cx)
    }
}

pub fn named(words: impl Into<gpui::SharedString>) -> ElementId {
    ElementId::Name(words.into())
}

pub fn run_field(field: impl IntoElement) -> gpui::Div {
    div().key_context("RunField").min_w_0().child(field)
}

pub fn is_running(run: &Run) -> bool {
    run.state().phase == Phase::Running
}
