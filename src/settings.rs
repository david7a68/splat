pub(crate) mod archives;
use crate::state_context::StateContext;
use crate::{
    auth::{Login, Session},
    credentials::{Action, Worker},
    design::{self, Status, colors, icons},
};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use zeroize::Zeroize;

pub struct Settings {
    cookie_input: String,
    focus_cookie: bool,
    request: Request,
    /// The action behind the current failure owns its recovery.
    failed_request: Request,
    sign_in_again: bool,
    session: Option<Login>,
    worker: Option<Worker>,
    generation: u64,
    account_epoch: u64,
    initialized: bool,
    remember: bool,
    /// The field still holds the cookie from a remembered session that expired.
    retry_saved: bool,
    error: Option<String>,
    warning: Option<(Request, String)>,
    /// An earlier sign-in may remain after a cancelled or failed restore, a
    /// failed removal, or an interrupted change of account. Keep Disconnect available.
    saved_session: bool,
    /// Round 28 FH6: the session in use is saved on this computer (a restored one, or a Connect
    /// with the box ticked whose save worked). It is set by the reply to a Restore or Connect
    /// and ends with Disconnect, a failed sign-in or a failed save; a refresh keeps it.
    remembered: bool,
    /// Refreshes that failed in a row, and when the next one may start.
    refresh_failures: u32,
    retry_at: Option<Instant>,
    refresh_error: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Request {
    #[default]
    Idle,
    Restore,
    Connect {
        remember: bool,
    },
    Store {
        remember: bool,
    },
    Forget,
    Refresh,
}

/// Every state of the account, each with words.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Account {
    Busy,
    Restoring,
    Saving,
    Disconnecting,
    RemovalWarning,
    RemovalFailed,
    Connected,
    NotConnected,
    Failed,
    KeyringWarning,
    /// Still connected, because the token has not expired, but renewing it failed.
    RefreshFailing,
}

const SESSION_ENDED: &str = "Your sign-in ended. Select Connect to sign in again.";

/// 5, 10, 20, 40, then 60 seconds. Renewal starts a minute before the token ends at most,
/// so a short drop gets several tries.
fn refresh_backoff(failures: u32) -> Duration {
    Duration::from_secs((5_u64 << failures.saturating_sub(1).min(4)).min(60))
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            cookie_input: String::new(),
            focus_cookie: false,
            request: Request::Idle,
            failed_request: Request::Idle,
            sign_in_again: false,
            session: None,
            worker: None,
            generation: 0,
            account_epoch: 0,
            initialized: false,
            remember: false,
            retry_saved: false,
            error: None,
            warning: None,
            saved_session: false,
            remembered: false,
            refresh_failures: 0,
            retry_at: None,
            refresh_error: None,
        }
    }
}

impl Drop for Settings {
    fn drop(&mut self) {
        self.cookie_input.zeroize();
    }
}

impl Settings {
    pub(crate) fn focus_sign_in(&mut self) {
        self.focus_cookie = true;
        self.sign_in_again = true;
    }

    #[cfg(test)]
    pub fn simulate(&mut self, account: Account) {
        self.account_epoch += 1;
        let session = || {
            Some(Login::new(
                self.account_epoch,
                splat_content_ui::auth::Credentials::for_test(
                    Duration::from_secs(3600),
                    Duration::from_secs(7200),
                ),
            ))
        };
        self.request = Request::Idle;
        self.session = None;
        self.failed_request = Request::Idle;
        self.saved_session = false;
        self.error = None;
        self.warning = None;
        self.refresh_error = None;
        self.remembered = false;
        match account {
            Account::Busy => {
                self.request = Request::Connect {
                    remember: self.remember,
                }
            }
            Account::Restoring => self.request = Request::Restore,
            Account::Saving => {
                self.request = Request::Store {
                    remember: self.remember,
                }
            }
            Account::Disconnecting => self.request = Request::Forget,
            Account::RemovalFailed => {
                self.saved_session = true;
                self.failed_request = Request::Forget;
                self.error = Some("Unlock your password manager and try again.".into());
            }
            Account::RemovalWarning => {
                self.session = session();
                self.saved_session = true;
                self.warning = Some((
                    Request::Store { remember: false },
                    "Could not remove the saved sign-in.".into(),
                ));
            }
            Account::Connected => {
                self.session = session();
                self.remembered = true;
            }
            Account::NotConnected => self.session = None,
            Account::Failed => {
                self.session = None;
                self.failed_request = Request::Connect {
                    remember: self.remember,
                };
                self.error = Some("Could not reach D&D Beyond. Check your connection.".into());
            }
            Account::KeyringWarning => {
                self.session = session();
                self.warning = Some((
                    Request::Store { remember: true },
                    "Connected, but your sign-in could not be saved in the desktop keyring.".into(),
                ));
            }
            Account::RefreshFailing => {
                self.session = session();
                self.refresh_error =
                    Some("Could not reach D&D Beyond. Check your connection.".into());
            }
        }
    }

    pub fn account(&self) -> Account {
        match self.request {
            Request::Restore => return Account::Restoring,
            Request::Connect { .. } => return Account::Busy,
            Request::Store { .. } => return Account::Saving,
            Request::Forget => return Account::Disconnecting,
            Request::Idle | Request::Refresh => {}
        }
        if self.session.is_some()
            && matches!(self.warning, Some((Request::Store { remember: false }, _)))
        {
            Account::RemovalWarning
        } else if self.session.is_some() && self.refresh_error.is_some() {
            Account::RefreshFailing
        } else if self.session.is_some() && self.warning.is_some() {
            Account::KeyringWarning
        } else if self.session.is_some() {
            Account::Connected
        } else if self.failed_request == Request::Forget && self.error.is_some() {
            Account::RemovalFailed
        } else if self.error.is_some() {
            Account::Failed
        } else {
            Account::NotConnected
        }
    }

    pub fn signed_out(&self) -> bool {
        self.error.as_deref() == Some(SESSION_ENDED)
    }

    pub fn connecting(&self) -> bool {
        !matches!(self.request, Request::Idle | Request::Refresh)
    }

    fn busy(&self) -> bool {
        self.request != Request::Idle
    }

    pub(crate) fn account_epoch(&self) -> u64 {
        self.account_epoch
    }

    pub(crate) fn login(&self) -> Option<&Login> {
        self.session.as_ref()
    }

    pub fn campaign_session(&self) -> (u64, Option<Session>) {
        (self.account_epoch, self.login().and_then(Login::session))
    }

    /// Ending a live session does not remove its saved sign-in.
    fn clear_live_session(&mut self) {
        self.saved_session |= std::mem::take(&mut self.remembered);
        self.session = None;
    }

    fn send(&mut self, action: Action, ctx: &StateContext) {
        self.request = match &action {
            Action::Restore => Request::Restore,
            Action::Connect { remember, .. } => Request::Connect {
                remember: *remember,
            },
            Action::Store { remember, .. } => Request::Store {
                remember: *remember,
            },
            Action::Forget => Request::Forget,
            Action::Refresh(_) => Request::Refresh,
        };
        if !matches!(self.request, Request::Refresh | Request::Store { .. }) {
            // A new account must never open a campaign stream with the previous token.
            self.clear_live_session();
            self.warning = None;
            self.account_epoch += 1;
        }
        self.generation += 1;
        self.error = None;
        self.failed_request = Request::Idle;
        let worker = self.worker.get_or_insert_with(|| Worker::new(ctx.waker()));
        if let Err(error) = worker.send(self.generation, action) {
            self.error = Some(error);
            self.request = Request::Idle;
        }
    }

    fn expired(&mut self) {
        if let Some(session) = &self.session
            && self.cookie_input.is_empty()
        {
            self.retry_saved = self.remembered;
            self.remember = self.remembered;
            self.cookie_input = session.cookie().to_string();
        }
        self.clear_live_session();
        self.refresh_failures = 0;
        self.retry_at = None;
        self.refresh_error = None;
        self.failed_request = Request::Idle;
        self.error = Some(SESSION_ENDED.into());
    }

    pub fn poll(&mut self, ctx: &StateContext) {
        if !self.initialized {
            self.initialized = true;
            self.send(Action::Restore, ctx);
        }
        while let Some(worker) = &self.worker {
            match worker.rx.try_recv() {
                Ok(reply) => {
                    if reply.id != self.generation {
                        continue;
                    }
                    let request = std::mem::take(&mut self.request);
                    match reply.result {
                        Ok(outcome) if matches!(request, Request::Store { .. }) => {
                            let saving = matches!(request, Request::Store { remember: true });
                            self.remembered = saving && outcome.warning.is_none();
                            self.saved_session =
                                outcome.warning.is_some() && (!saving || self.saved_session);
                            self.warning = outcome.warning.map(|words| (request, words));
                        }
                        Ok(outcome) => {
                            let unchanged =
                                self.retry_saved && request == Request::Connect { remember: true };
                            if outcome.session.is_some() {
                                self.retry_saved = false;
                                self.cookie_input.zeroize();
                                self.sign_in_again = false;
                            }
                            match (&mut self.session, outcome.session) {
                                (Some(login), Some(credentials)) => login.renew(credentials),
                                (_, credentials) => {
                                    self.session =
                                        credentials.map(|c| Login::new(self.account_epoch, c))
                                }
                            }
                            self.refresh_failures = 0;
                            self.retry_at = None;
                            self.refresh_error = None;
                            self.error = None;
                            // A renewal changes neither the saved session nor its warning.
                            if request != Request::Refresh {
                                self.remembered = (request == Request::Restore || unchanged)
                                    && self.session.is_some();
                                if !matches!(request, Request::Connect { .. }) || unchanged {
                                    self.saved_session = false;
                                }
                            }
                            if let Request::Connect { remember } = request
                                && !unchanged
                                && let Some(session) = &self.session
                            {
                                self.send(
                                    Action::Store {
                                        cookie: session.cookie(),
                                        remember,
                                    },
                                    ctx,
                                );
                            }
                        }
                        // A short network drop must not end sync at the table. The
                        // token still works, so try again while it lasts.
                        Err(error)
                            if request == Request::Refresh
                                && self.session.as_ref().is_some_and(|s| !s.expired()) =>
                        {
                            self.refresh_failures += 1;
                            self.retry_at =
                                Some(Instant::now() + refresh_backoff(self.refresh_failures));
                            self.refresh_error = Some(error);
                        }
                        Err(_) if request == Request::Refresh => self.expired(),
                        Err(error) => {
                            self.clear_live_session();
                            self.error = Some(error);
                            self.failed_request = request;
                            // A failed removal says to select Disconnect again.
                            self.saved_session |=
                                matches!(request, Request::Restore | Request::Forget);
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.request = Request::Idle;
                    self.failed_request = Request::Idle;
                    self.error = Some("The sign-in worker stopped. Restart Splat.".into());
                    break;
                }
            }
        }
        if !self.busy()
            && let Some(session) = &self.session
        {
            if session.expired() {
                self.expired();
            } else if session.needs_refresh() && self.retry_at.is_none_or(|at| Instant::now() >= at)
            {
                self.send(Action::Refresh(session.cookie()), ctx);
            }
        }
        if self.session.is_some() || self.busy() {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
    }

    fn disconnect(&mut self, ctx: &StateContext) {
        self.set_cookie("");
        self.remember = false;
        self.sign_in_again = false;
        self.send(Action::Forget, ctx);
    }

    pub fn connection_status(&self) -> Status<'static> {
        Self::status_of((self.account(), self.signed_out()))
    }

    /// Use the account's words in the rail. Shorten only the longer warnings.
    pub fn rail_status(&self) -> Status<'static> {
        let mut status = self.connection_status();
        match self.account() {
            Account::Failed if self.signed_out() => status.word = "Signed out",
            Account::RemovalWarning | Account::RemovalFailed => status.word = "Check sign-in",
            _ => {}
        }
        status
    }

    /// The account's status word for each state: the one function that names them, so the
    /// compact line's slot is as wide as the widest of them.
    fn status_of((account, signed_out): (Account, bool)) -> Status<'static> {
        let c = colors();
        let (icon, word, color) = match account {
            Account::NotConnected => (icons::OFFLINE, "Not connected", c.connection.offline),
            Account::Failed if signed_out => (
                icons::OFFLINE,
                "Signed out of D&D Beyond",
                c.connection.offline,
            ),
            // The words name the failure, as the error icon and colour do (round 24 FA6).
            Account::RemovalFailed => (
                icons::ERROR,
                "Could not remove saved sign-in",
                c.result.error,
            ),
            Account::Failed => (icons::ERROR, "Connect failed", c.result.error),
            Account::Busy => (icons::BUSY, "Connecting…", c.connection.busy),
            Account::Restoring => (icons::BUSY, "Signing in…", c.connection.busy),
            Account::Saving => (icons::BUSY, "Updating sign-in…", c.connection.busy),
            Account::Disconnecting => (icons::BUSY, "Disconnecting…", c.connection.busy),
            Account::RemovalWarning => {
                (icons::WARN, "Earlier sign-in may remain", c.result.warning)
            }
            Account::RefreshFailing => (icons::WARN, "Sign-in failing", c.result.warning),
            Account::KeyringWarning => {
                (icons::WARN, "Connected · not remembered", c.result.warning)
            }
            Account::Connected => (icons::ONLINE, "Connected", c.connection.connected),
        };
        Status { icon, word, color }
    }

    /// The account’s other errors (a failed restore or worker),
    /// in the Settings footer, so their recovery stays in view whatever the cookie field holds.
    /// A failed Connect or Disconnect shows its cause beside its retry. An ended session is
    /// the account's state, said in the account column. Each lives until the next request.
    /// The message is typed data, so the pane's body can change the account while the footer
    /// waits for it (`Messages::pane`).
    pub fn footer_messages<A: 'static>(&self, messages: &mut design::outcome::Messages<'_, A>) {
        if let Some(error) = self.error.as_deref().filter(|error| {
            !matches!(
                self.failed_request,
                Request::Connect { .. } | Request::Forget
            ) && *error != SESSION_ENDED
        }) {
            messages.outcome(design::outcome::FaultMessage::new(
                &crate::campaigns::NotDone::words(error),
            ));
        }
    }
}

mod view;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credentials::{Outcome, Reply};

    fn refreshing_settings(
        expires_in: Duration,
    ) -> (
        Settings,
        StateContext,
        mpsc::Receiver<(u64, Action)>,
        mpsc::Sender<Reply>,
    ) {
        let ctx = StateContext::new();
        let (worker, commands, results) = Worker::test_channels();
        let mut settings = Settings::default();
        settings.initialized = true;
        settings.worker = Some(worker);
        settings.session = Some(Login::new(
            settings.account_epoch,
            splat_content_ui::auth::Credentials::for_test(Duration::ZERO, expires_in),
        ));
        (settings, ctx, commands, results)
    }

    #[test]
    fn a_failed_removal_keeps_disconnect_until_it_works() {
        let ctx = StateContext::new();
        let (worker, commands, results) = Worker::test_channels();
        let mut settings = Settings::default();
        settings.initialized = true;
        settings.worker = Some(worker);
        settings.disconnect(&ctx);
        let (id, _) = commands.recv().unwrap();
        results
            .send(Reply {
                id,
                result: Err("The saved cookie could not be removed.".into()),
            })
            .unwrap();
        settings.poll(&ctx);
        assert!(settings.saved_session, "the message says to select it");
        assert_eq!(settings.account(), Account::RemovalFailed);
        assert_eq!(
            settings.connection_status().word,
            "Could not remove saved sign-in"
        );
        assert!(!settings.sign_in_open());
        assert!(settings.cookie_input.is_empty());
        let mut messages = design::outcome::Messages::<design::outcome::NoPress>::new();
        settings.footer_messages(&mut messages);
        assert!(messages.into_plain().is_empty());
        assert_eq!(
            settings.removal_failure(),
            Some("The saved cookie could not be removed.")
        );
        assert!(settings.can_forget() && settings.connect_failure().is_none());
        // A failed Connect's cause is beside Connect, not in the footer.
        settings.cookie_input = "test-cookie".into();
        settings.connect(&ctx);
        let (id, _) = commands.recv().unwrap();
        results
            .send(Reply {
                id,
                result: Err("Could not reach D&D Beyond.".into()),
            })
            .unwrap();
        settings.poll(&ctx);
        assert_eq!(
            settings.connect_failure(),
            Some("Could not reach D&D Beyond.")
        );
        assert_eq!(
            settings.cookie(),
            "test-cookie",
            "the cookie stays for a retry"
        );
        let mut messages = design::outcome::Messages::<design::outcome::NoPress>::new();
        settings.footer_messages(&mut messages);
        assert!(messages.into_plain().is_empty());
        settings.disconnect(&ctx);
        let (id, _) = commands.recv().unwrap();
        results
            .send(Reply {
                id,
                result: Err("The saved cookie could not be removed.".into()),
            })
            .unwrap();
        settings.poll(&ctx);
        assert!(settings.saved_session && settings.connect_failure().is_none());
        settings.retry_removal(&ctx);
        let (id, action) = commands.recv().unwrap();
        assert!(matches!(action, Action::Forget));
        results
            .send(Reply {
                id,
                result: Ok(Outcome {
                    session: None,
                    warning: None,
                }),
            })
            .unwrap();
        settings.poll(&ctx);
        assert!(!settings.saved_session);
    }

    #[test]
    fn cancelled_sign_in_cannot_change_the_vault_and_temporary_sign_in_can_retry_removal() {
        let ctx = StateContext::new();
        let (worker, commands, results) = Worker::test_channels();
        let mut settings = Settings::default();
        settings.worker = Some(worker);
        settings.poll(&ctx);
        let success = |id| {
            results
                .send(Reply {
                    id,
                    result: Ok(Outcome {
                        session: Some(splat_content_ui::auth::Credentials::for_test(
                            Duration::from_secs(60),
                            Duration::from_secs(600),
                        )),
                        warning: None,
                    }),
                })
                .unwrap()
        };
        for expected in [Account::Restoring, Account::Busy] {
            if expected == Account::Busy {
                settings.set_cookie("fixture");
                settings.connect(&ctx);
            }
            assert_eq!(settings.account(), expected);
            let (id, _) = commands.try_recv().unwrap();
            settings.cancel_sign_in();
            success(id);
            settings.poll(&ctx);
            assert_eq!(settings.account(), Account::NotConnected);
            assert!(
                settings.can_forget(),
                "Disconnect can still clear the saved sign-in"
            );
            assert!(settings.cookie().is_empty());
            assert!(
                commands.try_recv().is_err(),
                "Cancel never writes or removes credentials"
            );
        }
        settings.set_remember(false);
        settings.set_cookie("fixture");
        settings.connect(&ctx);
        success(commands.try_recv().unwrap().0);
        settings.poll(&ctx);
        let epoch = settings.campaign_session().0;
        for warning in [Some("locked".to_owned()), None] {
            let (id, action) = commands.try_recv().unwrap();
            assert!(matches!(
                action,
                Action::Store {
                    remember: false,
                    ..
                }
            ));
            results
                .send(Reply {
                    id,
                    result: Ok(Outcome {
                        session: None,
                        warning,
                    }),
                })
                .unwrap();
            settings.poll(&ctx);
            assert!(settings.campaign_session().1.is_some());
            assert_eq!(settings.campaign_session().0, epoch);
            if settings.warning().is_some() {
                assert_eq!(settings.account(), Account::RemovalWarning);
                settings.retry_removal(&ctx);
            }
        }
        assert_eq!(settings.account(), Account::Connected);
        assert!(!settings.remembered());
    }

    #[test]
    fn a_failed_refresh_keeps_the_session_and_retries_later() {
        let (mut settings, ctx, commands, results) = refreshing_settings(Duration::from_secs(600));
        settings.poll(&ctx);
        let (id, action) = commands.try_recv().expect("a refresh is due");
        assert!(matches!(action, Action::Refresh(_)));
        assert!(!settings.connecting(), "a refresh is not a new connection");
        let (account, session) = settings.campaign_session();
        assert!(session.is_some(), "normal refresh keeps the current token");
        assert_ne!(settings.account(), Account::Busy);
        results
            .send(Reply {
                id,
                result: Err("Could not reach D&D Beyond.".into()),
            })
            .unwrap();
        settings.poll(&ctx);
        // RefreshFailing has a session: the session outlives one failure.
        assert_eq!(settings.account(), Account::RefreshFailing);
        assert!(settings.error.is_none());
        assert!(commands.try_recv().is_err(), "it waits before trying again");
        settings.retry_at = Some(Instant::now());
        settings.poll(&ctx);
        let (id, action) = commands.try_recv().expect("the retry");
        assert!(matches!(action, Action::Refresh(_)));
        results
            .send(Reply {
                id,
                result: Ok(Outcome {
                    session: Some(splat_content_ui::auth::Credentials::for_test(
                        Duration::from_secs(60),
                        Duration::from_secs(600),
                    )),
                    warning: None,
                }),
            })
            .unwrap();
        settings.poll(&ctx);
        assert_eq!(settings.account(), Account::Connected);
        assert_eq!(settings.refresh_failures, 0);
        assert_eq!(settings.campaign_session().0, account);

        // Connect again may switch users. No campaign reader may open a stream with the
        // previous user's token while the sign-in worker is still exchanging credentials.
        settings.set_cookie("replacement");
        settings.connect(&ctx);
        let (next, pending) = settings.campaign_session();
        assert_ne!(next, account);
        assert!(
            pending.is_none(),
            "new account must never expose the previous token"
        );
        let (id, Action::Connect { .. }) = commands.try_recv().expect("connect again") else {
            panic!("expected an explicit sign-in");
        };
        results
            .send(Reply {
                id,
                result: Ok(Outcome {
                    session: Some(splat_content_ui::auth::Credentials::for_test(
                        Duration::from_secs(90),
                        Duration::from_secs(900),
                    )),
                    warning: None,
                }),
            })
            .unwrap();
        settings.poll(&ctx);
        assert_eq!(settings.campaign_session().0, next);
        assert!(settings.campaign_session().1.is_some());
        let client = reqwest::blocking::Client::new();
        assert!(
            session
                .unwrap()
                .authorize(client.get("https://example.com"))
                .is_err(),
            "a token held across renewal is revoked on account change"
        );
    }

    #[test]
    fn an_expired_session_ends_with_words_and_the_cookie_ready_to_retry() {
        let (mut settings, ctx, commands, results) = refreshing_settings(Duration::ZERO);
        settings.remembered = true;
        settings.poll(&ctx);
        assert!(commands.try_recv().is_err());
        assert!(settings.session.is_none());
        assert_eq!(settings.error.as_deref(), Some(SESSION_ENDED));
        assert_eq!(settings.cookie_input, "test-cookie");
        assert!(settings.remember(), "retry keeps Remember");
        assert_eq!(
            settings.saved_change(),
            None,
            "same cookie needs no replacement"
        );
        settings.connect(&ctx);
        let (id, _) = commands.try_recv().unwrap();
        results
            .send(Reply {
                id,
                result: Ok(Outcome {
                    session: Some(splat_content_ui::auth::Credentials::for_test(
                        Duration::from_secs(60),
                        Duration::from_secs(600),
                    )),
                    warning: None,
                }),
            })
            .unwrap();
        settings.poll(&ctx);
        assert!(
            commands.try_recv().is_err(),
            "unchanged retry leaves the vault alone"
        );
        assert!(settings.remembered(), "the saved sign-in still applies");
    }

    #[test]
    fn the_refresh_wait_grows_and_stays_within_a_minute() {
        let waits: Vec<u64> = (1..=6).map(|n| refresh_backoff(n).as_secs()).collect();
        assert_eq!(waits, [5, 10, 20, 40, 60, 60]);
    }

    #[test]
    fn disconnect_clears_input_and_ignores_late_auth_results() {
        let ctx = StateContext::new();
        let (worker, commands, results) = Worker::test_channels();
        let mut settings = Settings::default();
        settings.initialized = true;
        settings.worker = Some(worker);
        settings.cookie_input = "test-cookie".into();
        settings.generation = 1;
        settings.request = Request::Restore;
        settings.disconnect(&ctx);
        let (id, action) = commands.recv().unwrap();
        assert!(matches!(action, Action::Forget));
        assert!(settings.cookie_input.is_empty());
        results
            .send(Reply {
                id: 1,
                result: Err("stale error".into()),
            })
            .unwrap();
        settings.poll(&ctx);
        assert!(settings.error.is_none());
        assert!(settings.busy());
        results
            .send(Reply {
                id,
                result: Ok(Outcome {
                    session: None,
                    warning: None,
                }),
            })
            .unwrap();
        settings.poll(&ctx);
        assert!(!settings.busy());
        assert!(settings.session.is_none());
    }
}
