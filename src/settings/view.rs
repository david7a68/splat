//! The account's reads and acts, free of any toolkit, for the GPUI Settings page
//! (`src/gui/pages/settings/`).
use super::{Account, Failure, Request, SESSION_ENDED, SavedSignIn, Settings, Work};
use crate::state_context::StateContext;
use zeroize::Zeroizing;

impl Settings {
    /// The account's state now.
    pub fn account_now(&self) -> Account {
        self.account()
    }

    /// The session in use is saved on this computer.
    pub fn remembered(&self) -> bool {
        self.saved == SavedSignIn::Current
    }

    /// The sign-in ended, and its words say so (the account's state, in the account column).
    pub fn session_ended(&self) -> Option<&'static str> {
        self.signed_out().then_some(SESSION_ENDED)
    }

    /// A failed Connect's cause, beside Connect.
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

    /// The keyring's warning, while it stands.
    pub fn warning(&self) -> Option<&str> {
        self.warning.as_ref().map(|warning| warning.words.as_str())
    }

    /// The DM asked to sign in again (the sign-in form stays open while connected).
    pub fn signing_in_again(&self) -> bool {
        self.sign_in_again
    }

    /// The sign-in form shows: asked for again, or no working account.
    pub fn sign_in_open(&self) -> bool {
        self.sign_in_again
            || matches!(
                self.account(),
                Account::NotConnected | Account::Failed | Account::Busy
            )
    }

    /// A Disconnect removes a saved or working sign-in. Closing the form
    /// and cancelling authentication never touch the vault.
    pub fn can_forget(&self) -> bool {
        !self.connecting() && (self.session.is_some() || self.saved != SavedSignIn::None)
    }

    pub fn cancel_sign_in(&mut self) {
        match self.work.request() {
            Some(request @ (Request::Restore | Request::Connect { .. })) => {
                self.generation += 1;
                // Restore may have found a saved sign-in before its reply was cancelled.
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

    /// The pasted cookie, as typed.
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

    /// The cookie field asked for the keyboard (once).
    pub fn take_focus_cookie(&mut self) -> bool {
        std::mem::take(&mut self.focus_cookie)
    }

    /// `Remember my D&D Beyond sign-in on this computer`.
    pub fn remember(&self) -> bool {
        self.remember
    }

    pub fn set_remember(&mut self, remember: bool) {
        self.remember = remember;
    }

    /// Why Connect waits: the cookie field is empty.
    pub fn connect_reason(&self) -> Option<&'static str> {
        self.cookie_input
            .trim()
            .is_empty()
            .then_some("Paste your sign-in cookie first.")
    }

    /// The account form keeps the primary action once a cookie is ready.
    pub fn connect_ready(&self) -> bool {
        self.sign_in_open() && !self.connecting() && self.connect_reason().is_none()
    }

    /// A cancelled restore can leave an earlier sign-in on this computer.
    pub fn saved_change(&self) -> Option<bool> {
        (self.saved != SavedSignIn::None && !self.reuses_saved(self.remember))
            .then_some(self.remember)
    }

    /// `Connect` with the pasted cookie.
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

    /// The confirmed Disconnect.
    pub fn forget(&mut self, ctx: &StateContext) {
        self.disconnect(ctx);
    }
}
