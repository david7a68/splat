//! What every GUI test checks of Undo, with no line of its own: an act that says it has an Undo is in
//! reach of the key, and Ctrl+Z straight after an act answers with that act.
use super::Shell;
use crate::design::ResultOrder;
use crate::gui::kit::undo_key::{self, Keyboard};

pub(super) struct Acts {
    /// The newest act with an Undo when the last press or key began.
    before: ResultOrder,
    /// The newest one that `new_act_is_in_reach` saw.
    seen: ResultOrder,
}

/// All acts until now are old. A test that changes the app from inside starts here again: it can do
/// more in one step than the DM.
impl Default for Acts {
    fn default() -> Self {
        let now = ResultOrder::latest_with_undo();
        Self {
            before: now,
            seen: now,
        }
    }
}

impl Acts {
    pub(super) fn gesture(&mut self) {
        self.before = ResultOrder::latest_with_undo();
    }
}

impl Shell {
    #[track_caller]
    pub(super) fn new_act_is_in_reach(&mut self, by_input: bool) {
        let made = ResultOrder::latest_with_undo();
        let seen = std::mem::replace(&mut self.acts.seen, made);
        // Another window of the test can make the newest act.
        let mine = seen != made && made > self.acts.before;
        if !mine || !by_input || ResultOrder::undo_comes_later() {
            return;
        }
        let found = self.update_root(|root, _, _| {
            // A part on its own in the window has a store of its own.
            root.pages.reader.preview.is_some() || undo_key::holds(root, made).is_some()
        });
        assert!(
            found,
            "An act says that it has an Undo, but no store in `undo_key::STORES` has it."
        );
    }

    /// The act that the last press or key made, when the key owes the DM an answer about it.
    pub(super) fn before_undo(&mut self) -> Option<(ResultOrder, Keyboard)> {
        let made = ResultOrder::latest_with_undo();
        let new = made > self.acts.before && !ResultOrder::undo_comes_later();
        let place = self.read_root_window(Keyboard::of);
        // These keep the key: their own words are what the DM steps through.
        let own = [Keyboard::Asked, Keyboard::FindBar, Keyboard::Editor];
        let of_the_fight = self.update_root(|root, _, _| {
            root.undo.answered = None;
            let run = root.app.encounters.run();
            run.is_some_and(|run| run.step_applied(made).is_some())
        });
        // The roster steps through the fight only.
        let owed = !own.contains(&place) && (place != Keyboard::Fight || of_the_fight);
        (new && owed).then_some((made, place))
    }

    #[track_caller]
    pub(super) fn undo_took(&mut self, (made, place): (ResultOrder, Keyboard)) {
        let (answered, held) =
            self.update_root(|root, _, _| (root.undo.answered, undo_key::holds(root, made)));
        assert!(
            answered == Some(made) || held != Some(true),
            "Ctrl+Z straight after an act must take or name that act. The keyboard is in \
             {place:?}, and the key answered with {answered:?}, not {made:?}."
        );
    }
}
