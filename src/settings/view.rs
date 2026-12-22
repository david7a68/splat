use super::{Account, Failure, Request, SESSION_ENDED, SavedSignIn, Settings, Work};
use crate::state_context::StateContext;
use zeroize::Zeroizing;

impl Settings {
    pub fn remembered(&self) -> bool {
        self.saved == SavedSignIn::Current
    }

    pub fn session_ended(&self) -> Option<&'static str> {
        self.signed_out().then_some(SESSION_ENDED)
    }

    pub fn connect_failure(&self) -> Option<&str> {
        match &self.work {
            Work::Failed(Failure::Connect(error)) => Some(error),
            _ => None,
        }
    }

    pub fn removal_failure(&self) -> Option<&str> {
        match &self.work {
            Work::Failed(Failure::Forget(error)) => Some(error),
            _ => None,
        }
    }

    pub fn warning(&self) -> Option<&str> {
        self.warning.as_ref().map(|warning| warning.words.as_str())
    }

    pub fn sign_in_open(&self) -> bool {
        self.sign_in_again
            || matches!(
                self.account(),
                Account::NotConnected | Account::Failed | Account::Busy
            )
    }

    pub fn can_forget(&self) -> bool {
        !self.connecting() && (self.session.is_some() || self.saved != SavedSignIn::None)
    }

    pub fn cancel_sign_in(&mut self) {
        match self.work.request() {
            Some(request @ (Request::Restore | Request::Connect { .. })) => {
                self.generation += 1;
                if request == Request::Restore {
                    self.saved = SavedSignIn::Earlier;
                }
                self.work = Work::Idle;
            }
            None => self.work = Work::Idle,
            _ => {}
        }
        self.set_cookie("");
        self.sign_in_again = false;
        self.focus_cookie = false;
    }

    pub fn retry_removal(&mut self, ctx: &StateContext) {
        if self.account() == Account::RemovalFailed && self.can_forget() {
            self.disconnect(ctx);
        } else if self.account() == Account::RemovalWarning
            && let Some(session) = &self.session
        {
            self.send(
                crate::credentials::Action::Store {
                    cookie: session.cookie(),
                    remember: false,
                },
                ctx,
            );
        }
    }

    pub fn cookie(&self) -> &str {
        &self.cookie_input
    }

    pub fn set_cookie(&mut self, words: &str) {
        if words != self.cookie_input {
            self.retry_saved = false;
        }
        use zeroize::Zeroize as _;
        self.cookie_input.zeroize();
        self.cookie_input = words.to_owned();
    }

    pub fn take_focus_cookie(&mut self) -> bool {
        std::mem::take(&mut self.focus_cookie)
    }

    pub fn connect_reason(&self) -> Option<&'static str> {
        self.cookie_input
            .trim()
            .is_empty()
            .then_some("Paste your sign-in cookie first.")
    }

    pub fn connect_ready(&self) -> bool {
        self.sign_in_open() && !self.connecting() && self.connect_reason().is_none()
    }

    pub fn saved_change(&self) -> Option<bool> {
        (self.saved != SavedSignIn::None && !self.reuses_saved(self.remember))
            .then_some(self.remember)
    }

    pub fn connect(&mut self, ctx: &StateContext) {
        if self.connecting() || self.connect_reason().is_some() {
            return;
        }
        self.sign_in_again = false;
        let cookie = Zeroizing::new(self.cookie_input.trim().to_owned());
        self.send(
            crate::credentials::Action::Connect {
                cookie,
                remember: self.remember,
            },
            ctx,
        );
    }
}
