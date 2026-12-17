//! What a choice of the run's message footer does (`press_message`), for any view: the footer
//! itself is `view::Run::run_messages` (typed lines, which the GPUI view reads with
//! `Messages::into_plain`), and both views press through `run_press`, which calls this.
use super::{
    Command, Run,
    view::{RunPress, close_saved_words},
};

impl Run {
    /// What a footer choice does, but the step's Undo, which goes by its ticket (`run_press`
    /// undoes it before it calls this). A command it gives the caller runs as the view's other
    /// commands do.
    pub(super) fn press_message(&mut self, press: RunPress) -> Option<Command> {
        match press {
            RunPress::UndoStep => None,
            RunPress::SaveAsNew => {
                let _ = self.save_as_new_run();
                None
            }
            RunPress::Replace => {
                let _ = self.keep_this_run();
                None
            }
            RunPress::RetrySave => {
                if self.folder_warning().is_some() {
                    self.fight.save_step(super::SaveMove::Edit);
                    let _ = self.save();
                }
                None
            }
            RunPress::DismissWarning => {
                self.fight.save_step(super::SaveMove::DismissWarning);
                None
            }
            RunPress::DismissSave => {
                self.fight.save_step(super::SaveMove::Dismiss);
                None
            }
            RunPress::DismissError => {
                self.error = None;
                None
            }
            RunPress::DismissRefusal => {
                self.unend_refused = None;
                self.fight.set_undo_refusal(None);
                None
            }
            RunPress::ToPackages => {
                self.page.request_packages();
                None
            }
            RunPress::DismissUnread => {
                self.fight.dismiss_unread();
                None
            }
            RunPress::UseSaved => {
                if let Err(error) = self.use_saved_hp() {
                    self.error = Some(error);
                }
                None
            }
            RunPress::UseSheets => self.back_to_sheets().map(|(_, back)| back),
        }
    }

    /// What Begin combat waits for, if anything: an unread roster, HP, or initiative, by name.
    pub fn setup_blocked(&self) -> Option<String> {
        match self.roster_blocked() {
            Some(reason) => Some(reason.to_owned()),
            None => self
                .setup_inputs
                .iter()
                .find_map(|(&index, value)| {
                    let row = self.fight.rows().get(index)?;
                    (row.present && Self::invalid_total(value)).then(|| {
                        format!("Enter a whole initiative total for {}.", row.shown_name())
                    })
                })
                .or_else(|| self.fight.state().not_ready()),
        }
    }

    /// The close step's note about what stays saved, in each phase.
    pub fn close_note(&self, pending_forms: bool) -> String {
        match self.fight.state().phase {
            super::Phase::Setup if self.untouched_setup(pending_forms) => {
                "Nothing was done, so no run is kept.".to_owned()
            }
            super::Phase::Setup => "The fight stays saved, in setup.".to_owned(),
            super::Phase::Running => {
                close_saved_words(self.fight.syncs().values().any(|sync| sync.enabled))
            }
            super::Phase::Ended { .. } => "The fight stays saved.".to_owned(),
        }
    }
}
