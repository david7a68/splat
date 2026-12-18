pub(crate) mod archives;
use crate::state_context::StateContext;
use crate::{
    auth::{Login, Session},
    credentials::{Action, Reply, Worker},
    design::{self, Status, colors, icons},
};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use zeroize::Zeroize;

#[derive(Default)]
pub struct Settings {
    cookie_input: String,
    focus_cookie: bool,
    work: Work,
    sign_in_again: bool,
    session: Option<Login>,
    worker: Option<Worker>,
    generation: u64,
    account_epoch: u64,
    initialized: bool,
    remember: bool,
    /// The field still holds the cookie from a remembered session that expired.
    retry_saved: bool,
    warning: Option<VaultWarning>,
    saved: SavedSignIn,
    renewal: Option<RenewalRetry>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Request {
    Restore,
    Connect {
        remember: bool,
        /// The submitted cookie still names the sign-in already in the vault.
        reuse_saved: bool,
    },
    Store {
        remember: bool,
    },
    Forget,
    Refresh,
}

#[derive(Default)]
enum Work {
    #[default]
    Idle,
    Pending {
        id: u64,
        request: Request,
    },
    Failed(Failure),
}

impl Work {
    fn request(&self) -> Option<Request> {
        match self {
            Self::Pending { request, .. } => Some(*request),
            _ => None,
        }
    }
}

enum Failure {
    Expired,
    Connect(String),
    Forget(String),
    Other(String),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum SavedSignIn {
    #[default]
    None,
    Current,
    /// An earlier sign-in may remain. The DM can still remove it.
    Earlier,
}

struct VaultWarning {
    remember: bool,
    words: String,
}

struct RenewalRetry {
    failures: u32,
    at: Instant,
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
        self.generation += 1;
        let id = self.generation;
        let pending = |request| Work::Pending { id, request };
        let session = || {
            Some(Login::new(
                self.account_epoch,
                splat_content_ui::auth::Credentials::for_test(
                    Duration::from_secs(3600),
                    Duration::from_secs(7200),
                ),
            ))
        };
        self.session = None;
        self.saved = SavedSignIn::None;
        self.warning = None;
        self.renewal = None;
        self.work = match account {
            Account::Busy => pending(Request::Connect {
                remember: self.remember,
                reuse_saved: false,
            }),
            Account::Restoring => pending(Request::Restore),
            Account::Saving => pending(Request::Store {
                remember: self.remember,
            }),
            Account::Disconnecting => pending(Request::Forget),
            Account::RemovalFailed => {
                self.saved = SavedSignIn::Earlier;
                Work::Failed(Failure::Forget(
                    "Unlock your password manager and try again.".into(),
                ))
            }
            Account::RemovalWarning => {
                self.session = session();
                self.saved = SavedSignIn::Earlier;
                self.warning = Some(VaultWarning {
                    remember: false,
                    words: "Could not remove the saved sign-in.".into(),
                });
                Work::Idle
            }
            Account::Connected => {
                self.session = session();
                self.saved = SavedSignIn::Current;
                Work::Idle
            }
            Account::NotConnected => Work::Idle,
            Account::Failed => Work::Failed(Failure::Connect(
                "Could not reach D&D Beyond. Check your connection.".into(),
            )),
            Account::KeyringWarning => {
                self.session = session();
                self.warning = Some(VaultWarning {
                    remember: true,
                    words: "Connected, but your sign-in could not be saved in the desktop keyring."
                        .into(),
                });
                Work::Idle
            }
            Account::RefreshFailing => {
                self.session = session();
                self.renewal = Some(RenewalRetry {
                    failures: 1,
                    at: Instant::now(),
                });
                Work::Idle
            }
        };
    }

    pub fn account(&self) -> Account {
        match self.work.request() {
            Some(Request::Restore) => return Account::Restoring,
            Some(Request::Connect { .. }) => return Account::Busy,
            Some(Request::Store { .. }) => return Account::Saving,
            Some(Request::Forget) => return Account::Disconnecting,
            None | Some(Request::Refresh) => {}
        }
        match (&self.session, &self.warning, &self.work) {
            (
                Some(_),
                Some(VaultWarning {
                    remember: false, ..
                }),
                _,
            ) => Account::RemovalWarning,
            (Some(_), _, _) if self.renewal.is_some() => Account::RefreshFailing,
            (Some(_), Some(_), _) => Account::KeyringWarning,
            (Some(_), None, _) => Account::Connected,
            (None, _, Work::Failed(Failure::Forget(_))) => Account::RemovalFailed,
            (None, _, Work::Failed(_)) => Account::Failed,
            (None, _, _) => Account::NotConnected,
        }
    }

    pub fn signed_out(&self) -> bool {
        matches!(self.work, Work::Failed(Failure::Expired))
    }

    pub fn connecting(&self) -> bool {
        !matches!(self.work.request(), None | Some(Request::Refresh))
    }

    fn busy(&self) -> bool {
        matches!(self.work, Work::Pending { .. })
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
        if self.saved == SavedSignIn::Current {
            self.saved = SavedSignIn::Earlier;
        }
        self.session = None;
        self.renewal = None;
    }

    fn reuses_saved(&self, remember: bool) -> bool {
        self.retry_saved && remember
    }

    fn send(&mut self, action: Action, ctx: &StateContext) {
        let request = match &action {
            Action::Restore => Request::Restore,
            Action::Connect { remember, .. } => Request::Connect {
                remember: *remember,
                reuse_saved: self.reuses_saved(*remember),
            },
            Action::Store { remember, .. } => Request::Store {
                remember: *remember,
            },
            Action::Forget => Request::Forget,
            Action::Refresh(_) => Request::Refresh,
        };
        if !matches!(request, Request::Refresh | Request::Store { .. }) {
            // A new account must never open a campaign stream with the previous token.
            self.clear_live_session();
            self.warning = None;
            self.account_epoch += 1;
        }
        self.generation += 1;
        let id = self.generation;
        let worker = self.worker.get_or_insert_with(|| Worker::new(ctx.waker()));
        self.work = match worker.send(id, action) {
            Ok(()) => Work::Pending { id, request },
            Err(error) => Work::Failed(Failure::Other(error)),
        };
    }

    fn expired(&mut self) {
        if let Some(session) = &self.session
            && self.cookie_input.is_empty()
        {
            self.retry_saved = self.saved == SavedSignIn::Current;
            self.remember = self.retry_saved;
            self.cookie_input = session.cookie().to_string();
        }
        self.clear_live_session();
        self.work = Work::Failed(Failure::Expired);
    }

    fn complete(&mut self, reply: Reply, ctx: &StateContext) {
        let Work::Pending { id, request } = self.work else {
            return;
        };
        if reply.id != id {
            return;
        }
        self.work = Work::Idle;
        match (request, reply.result) {
            (Request::Store { remember }, Ok(outcome)) => {
                self.saved = match (remember, outcome.warning.is_some(), self.saved) {
                    (true, false, _) => SavedSignIn::Current,
                    (false, true, _) | (true, true, SavedSignIn::Earlier) => SavedSignIn::Earlier,
                    _ => SavedSignIn::None,
                };
                self.warning = outcome
                    .warning
                    .map(|words| VaultWarning { remember, words });
            }
            (request, Ok(outcome)) => {
                if outcome.session.is_some() {
                    self.retry_saved = false;
                    self.cookie_input.zeroize();
                    self.sign_in_again = false;
                }
                match (&mut self.session, outcome.session) {
                    (Some(login), Some(credentials)) => login.renew(credentials),
                    (_, credentials) => {
                        self.session = credentials.map(|c| Login::new(self.account_epoch, c))
                    }
                }
                self.renewal = None;
                match request {
                    Request::Restore
                    | Request::Connect {
                        reuse_saved: true, ..
                    } => {
                        self.saved = if self.session.is_some() {
                            SavedSignIn::Current
                        } else {
                            SavedSignIn::None
                        };
                    }
                    Request::Connect {
                        remember,
                        reuse_saved: false,
                    } => {
                        if let Some(session) = &self.session {
                            self.send(
                                Action::Store {
                                    cookie: session.cookie(),
                                    remember,
                                },
                                ctx,
                            );
                        }
                    }
                    Request::Forget => self.saved = SavedSignIn::None,
                    Request::Refresh | Request::Store { .. } => {}
                }
            }
            (Request::Refresh, Err(_)) => {
                // A short network drop leaves the current token usable until it expires.
                if self.session.as_ref().is_some_and(|s| !s.expired()) {
                    let failures = self.renewal.as_ref().map_or(1, |retry| retry.failures + 1);
                    self.renewal = Some(RenewalRetry {
                        failures,
                        at: Instant::now() + refresh_backoff(failures),
                    });
                } else {
                    self.expired();
                }
            }
            (request, Err(error)) => {
                self.clear_live_session();
                if matches!(request, Request::Restore | Request::Forget) {
                    self.saved = SavedSignIn::Earlier;
                }
                self.work = Work::Failed(match request {
                    Request::Connect { .. } => Failure::Connect(error),
                    Request::Forget => Failure::Forget(error),
                    _ => Failure::Other(error),
                });
            }
        }
    }

    pub fn poll(&mut self, ctx: &StateContext) {
        if !self.initialized {
            self.initialized = true;
            self.send(Action::Restore, ctx);
        }
        while let Some(worker) = &self.worker {
            match worker.rx.try_recv() {
                Ok(reply) => self.complete(reply, ctx),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.work = Work::Failed(Failure::Other(
                        "The sign-in worker stopped. Restart Splat.".into(),
                    ));
                    break;
                }
            }
        }
        if !self.busy()
            && let Some(session) = &self.session
        {
            if session.expired() {
                self.expired();
            } else if session.needs_refresh()
                && self
                    .renewal
                    .as_ref()
                    .is_none_or(|retry| Instant::now() >= retry.at)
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
        if let Work::Failed(Failure::Other(error)) = &self.work {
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
    use crate::credentials::Outcome;
    use splat_content_ui::auth::Credentials;

    struct SignIn {
        settings: Settings,
        ctx: StateContext,
        commands: mpsc::Receiver<(u64, Action)>,
        results: mpsc::Sender<Reply>,
    }

    impl SignIn {
        fn start() -> Self {
            let ctx = StateContext::new();
            let (worker, commands, results) = Worker::test_channels();
            let mut settings = Settings::default();
            settings.worker = Some(worker);
            settings.poll(&ctx);
            Self {
                settings,
                ctx,
                commands,
                results,
            }
        }

        fn restored(refresh_in: Duration, expires_in: Duration) -> Self {
            let mut sign_in = Self::start();
            let (id, action) = sign_in.next();
            assert!(matches!(action, Action::Restore));
            sign_in.succeed(
                id,
                Some(Credentials::for_test(refresh_in, expires_in)),
                None,
            );
            sign_in
        }

        fn next(&self) -> (u64, Action) {
            self.commands.try_recv().expect("a sign-in request")
        }

        fn reply(&mut self, id: u64, result: Result<Outcome, String>) {
            self.results.send(Reply { id, result }).unwrap();
            self.settings.poll(&self.ctx);
        }

        fn succeed(&mut self, id: u64, session: Option<Credentials>, warning: Option<&str>) {
            self.reply(
                id,
                Ok(Outcome {
                    session,
                    warning: warning.map(str::to_owned),
                }),
            );
        }

        fn accept_login(&mut self, id: u64) {
            self.succeed(
                id,
                Some(Credentials::for_test(
                    Duration::from_secs(60),
                    Duration::from_secs(600),
                )),
                None,
            );
        }

        fn connect(&mut self, cookie: &str) -> u64 {
            self.settings.set_cookie(cookie);
            self.settings.connect(&self.ctx);
            let (id, action) = self.next();
            assert!(matches!(action, Action::Connect { .. }));
            id
        }

        fn footer_is_empty(&self) -> bool {
            let mut messages = design::outcome::Messages::<design::outcome::NoPress>::new();
            self.settings.footer_messages(&mut messages);
            messages.into_plain().is_empty()
        }
    }

    #[test]
    fn a_failed_removal_keeps_disconnect_until_it_works() {
        let mut sign_in = SignIn::start();
        let (id, action) = sign_in.next();
        assert!(matches!(action, Action::Restore));
        sign_in.succeed(id, None, None);
        let could_not_remove = "The saved cookie could not be removed.";
        sign_in.settings.forget(&sign_in.ctx);
        let (id, action) = sign_in.next();
        assert!(matches!(action, Action::Forget));
        sign_in.reply(id, Err(could_not_remove.into()));
        assert_eq!(sign_in.settings.account(), Account::RemovalFailed);
        assert_eq!(
            sign_in.settings.connection_status().word,
            "Could not remove saved sign-in"
        );
        assert!(!sign_in.settings.sign_in_open());
        assert_eq!(sign_in.settings.removal_failure(), Some(could_not_remove));
        assert!(sign_in.settings.can_forget() && sign_in.footer_is_empty());

        let id = sign_in.connect("test-cookie");
        // The same words can appear in a worker error. Only real expiry says Signed out.
        sign_in.reply(id, Err(SESSION_ENDED.into()));
        assert_eq!(sign_in.settings.connect_failure(), Some(SESSION_ENDED));
        assert_eq!(sign_in.settings.connection_status().word, "Connect failed");
        assert_eq!(sign_in.settings.session_ended(), None);
        assert_eq!(
            sign_in.settings.cookie(),
            "test-cookie",
            "the cookie stays for a retry"
        );
        assert!(sign_in.settings.can_forget() && sign_in.footer_is_empty());

        sign_in.settings.forget(&sign_in.ctx);
        let (id, action) = sign_in.next();
        assert!(matches!(action, Action::Forget));
        sign_in.reply(id, Err(could_not_remove.into()));
        assert_eq!(sign_in.settings.removal_failure(), Some(could_not_remove));
        assert!(sign_in.settings.connect_failure().is_none());
        sign_in.settings.retry_removal(&sign_in.ctx);
        let (id, action) = sign_in.next();
        assert!(matches!(action, Action::Forget));
        sign_in.succeed(id, None, None);
        assert_eq!(sign_in.settings.account(), Account::NotConnected);
        assert!(!sign_in.settings.can_forget());
    }

    #[test]
    fn cancelled_sign_in_cannot_change_the_vault_and_temporary_sign_in_can_retry_removal() {
        let mut sign_in = SignIn::start();
        let (id, action) = sign_in.next();
        assert!(matches!(action, Action::Restore));
        assert_eq!(sign_in.settings.account(), Account::Restoring);
        sign_in.settings.cancel_sign_in();
        sign_in.accept_login(id);
        assert_eq!(sign_in.settings.account(), Account::NotConnected);
        assert!(
            sign_in.settings.can_forget(),
            "an earlier sign-in may remain"
        );
        assert!(
            sign_in.commands.try_recv().is_err(),
            "Cancel never changes the vault"
        );

        let id = sign_in.connect("fixture");
        sign_in.settings.cancel_sign_in();
        sign_in.accept_login(id);
        assert_eq!(sign_in.settings.account(), Account::NotConnected);
        assert!(sign_in.settings.cookie().is_empty());
        assert!(
            sign_in.commands.try_recv().is_err(),
            "a cancelled Connect never writes"
        );

        for (remember, account) in [
            (true, Account::KeyringWarning),
            (false, Account::RemovalWarning),
        ] {
            sign_in.settings.set_remember(remember);
            assert_eq!(sign_in.settings.saved_change(), Some(remember));
            let id = sign_in.connect("fixture");
            let epoch = sign_in.settings.account_epoch();
            sign_in.accept_login(id);
            let (id, action) = sign_in.next();
            assert!(matches!(action, Action::Store { remember: value, .. } if value == remember));
            sign_in.succeed(id, None, Some("locked"));
            assert_eq!(sign_in.settings.account(), account);
            assert_eq!(sign_in.settings.warning(), Some("locked"));
            let (current, session) = sign_in.settings.campaign_session();
            assert_eq!((current, session.unwrap().epoch()), (epoch, epoch));
            assert_eq!(sign_in.settings.saved_change(), Some(remember));
            assert!(!sign_in.settings.remembered());
            if !remember {
                sign_in.settings.retry_removal(&sign_in.ctx);
                let (id, action) = sign_in.next();
                assert!(matches!(
                    action,
                    Action::Store {
                        remember: false,
                        ..
                    }
                ));
                sign_in.succeed(id, None, None);
                assert_eq!(sign_in.settings.account(), Account::Connected);
                assert_eq!(sign_in.settings.account_epoch(), epoch);
                assert!(sign_in.settings.campaign_session().1.is_some());
                assert_eq!(sign_in.settings.saved_change(), None);
            }
        }
    }

    #[test]
    fn a_failed_refresh_keeps_the_session_and_retries_later() {
        let mut sign_in = SignIn::restored(Duration::ZERO, Duration::from_secs(600));
        let (id, action) = sign_in.next();
        assert!(matches!(action, Action::Refresh(_)));
        assert!(
            !sign_in.settings.connecting(),
            "a refresh is not a new connection"
        );
        let (account, session) = sign_in.settings.campaign_session();
        let session = session.expect("a refresh keeps the current token");
        sign_in.reply(id, Err("Could not reach D&D Beyond.".into()));
        assert_eq!(sign_in.settings.account(), Account::RefreshFailing);
        assert!(sign_in.settings.campaign_session().1.is_some());
        assert!(sign_in.footer_is_empty());
        assert!(
            sign_in.commands.try_recv().is_err(),
            "it waits before trying again"
        );

        sign_in.settings.renewal.as_mut().unwrap().at = Instant::now();
        sign_in.settings.poll(&sign_in.ctx);
        let (id, action) = sign_in.next();
        assert!(matches!(action, Action::Refresh(_)));
        sign_in.accept_login(id);
        assert_eq!(sign_in.settings.account(), Account::Connected);
        assert_eq!(sign_in.settings.account_epoch(), account);
        assert!(sign_in.settings.remembered());
        let client = reqwest::blocking::Client::new();
        assert!(
            session.authorize(client.get("https://example.com")).is_ok(),
            "a renewed login retains the old handle until account change"
        );

        let id = sign_in.connect("replacement");
        let (next, pending) = sign_in.settings.campaign_session();
        assert_ne!(next, account);
        assert!(
            pending.is_none(),
            "new account must never expose the previous token"
        );
        sign_in.accept_login(id);
        assert_eq!(sign_in.settings.account_epoch(), next);
        assert!(sign_in.settings.campaign_session().1.is_some());
        assert!(
            session
                .authorize(client.get("https://example.com"))
                .is_err(),
            "a token held across renewal is revoked on account change"
        );
    }

    #[test]
    fn an_expired_session_ends_with_words_and_the_cookie_ready_to_retry() {
        for (cookie, replacement) in [("test-cookie", None), ("replacement", Some(true))] {
            let mut sign_in = SignIn::restored(Duration::ZERO, Duration::ZERO);
            assert!(
                sign_in.commands.try_recv().is_err(),
                "an expired token cannot renew"
            );
            assert!(sign_in.settings.campaign_session().1.is_none());
            assert_eq!(sign_in.settings.session_ended(), Some(SESSION_ENDED));
            assert_eq!(sign_in.settings.cookie(), "test-cookie");
            assert!(sign_in.settings.remember(), "retry keeps Remember");
            sign_in.settings.set_cookie(cookie);
            assert_eq!(sign_in.settings.saved_change(), replacement);

            let id = sign_in.connect(cookie);
            sign_in.accept_login(id);
            if replacement.is_some() {
                let (id, action) = sign_in.next();
                assert!(matches!(action, Action::Store { remember: true, .. }));
                sign_in.succeed(id, None, None);
            } else {
                assert!(
                    sign_in.commands.try_recv().is_err(),
                    "unchanged retry leaves the vault alone"
                );
            }
            assert!(
                sign_in.settings.remembered(),
                "the saved sign-in still applies"
            );
        }
    }

    #[test]
    fn the_refresh_wait_grows_and_stays_within_a_minute() {
        let waits: Vec<u64> = (1..=6).map(|n| refresh_backoff(n).as_secs()).collect();
        assert_eq!(waits, [5, 10, 20, 40, 60, 60]);
    }

    #[test]
    fn disconnect_clears_input_and_ignores_late_auth_results() {
        let mut sign_in = SignIn::start();
        let (restore, action) = sign_in.next();
        assert!(matches!(action, Action::Restore));
        sign_in.settings.set_cookie("test-cookie");
        sign_in.settings.forget(&sign_in.ctx);
        let (forget, action) = sign_in.next();
        assert!(matches!(action, Action::Forget));
        assert!(sign_in.settings.cookie().is_empty());
        sign_in.reply(restore, Err("stale error".into()));
        assert_eq!(sign_in.settings.account(), Account::Disconnecting);
        assert!(sign_in.footer_is_empty());
        sign_in.succeed(forget, None, None);
        assert_eq!(sign_in.settings.account(), Account::NotConnected);
        assert!(sign_in.settings.campaign_session().1.is_none());
    }
}
