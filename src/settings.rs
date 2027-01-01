#[path = "settings/archives.rs"]
pub mod archives;
use crate::state_context::StateContext;
use crate::{
    auth::{Login, Session},
    credentials::{Action, Reply, Worker},
    design::{Status, colors, icons},
};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

/// Only the DM's paste can go into an editable field or its Undo history.
#[derive(Default)]
struct Cookie {
    paste: Zeroizing<String>,
    previous: Option<PreviousCookie>,
}

struct PreviousCookie {
    value: Zeroizing<String>,
    saved: bool,
}

impl Cookie {
    /// Clearing a replacement or undoing the paste makes the previous sign-in available again.
    fn retry(&self) -> Option<&PreviousCookie> {
        self.previous.as_ref().filter(|_| self.paste.is_empty())
    }

    fn for_connect(&self) -> &str {
        self.retry().map_or(&self.paste, |old| &old.value)
    }

    fn is_saved(&self) -> bool {
        self.previous
            .as_ref()
            .is_some_and(|old| old.saved && self.for_connect() == old.value.as_str())
    }
}

#[derive(Default)]
pub struct Settings {
    cookie: Cookie,
    pub remember: bool,
    form: bool,
    focus_cookie: bool,
    session: Option<Login>,
    /// The keyring may hold a sign-in: this one, or an earlier one.
    saved: bool,
    /// The keyring refused. What it was asked: to keep this sign-in, or to remove the earlier one.
    refused: Option<bool>,
    /// Failed renewals, and when to try again.
    renewal: Option<(u32, Instant)>,
    pending: Option<(u64, Request)>,
    failed: Option<(Account, String)>,
    worker: Option<Worker>,
    generation: u64,
    account_epoch: u64,
    started: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Request {
    Restore,
    Connect { remember: bool },
    Store { remember: bool },
    Forget,
    Refresh,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Account {
    NotConnected,
    Restoring,
    Connecting,
    Disconnecting,
    Connected,
    Renewing,
    RefreshFailing,
    KeyringRefused,
    SignedOut,
    Failed,
    RemovalFailed,
}

fn refresh_backoff(failures: u32) -> Duration {
    Duration::from_secs((5_u64 << failures.saturating_sub(1).min(4)).min(60))
}

impl Settings {
    pub fn account(&self) -> Account {
        match self.pending {
            Some((_, Request::Restore)) => Account::Restoring,
            Some((_, Request::Connect { .. })) => Account::Connecting,
            Some((_, Request::Forget)) => Account::Disconnecting,
            Some((_, Request::Refresh)) if self.login().is_some_and(|login| login.expired()) => {
                Account::Renewing
            }
            _ if self.session.is_none() => {
                (self.failed.as_ref()).map_or(Account::NotConnected, |(account, _)| *account)
            }
            _ if self.renewal.is_some() => Account::RefreshFailing,
            _ if self.refused.is_some() => Account::KeyringRefused,
            _ => Account::Connected,
        }
    }

    /// The words of a sign-in that ended or failed, or of a keyring that refused.
    pub fn problem(&self) -> Option<&str> {
        match (self.account(), &self.failed, self.refused) {
            (Account::KeyringRefused, _, Some(true)) => Some(
                "This computer did not save your sign-in. Unlock your password manager and try again.",
            ),
            (Account::KeyringRefused, ..) => Some(
                "Splat could not remove an earlier sign-in. That account may return the next time Splat starts. Unlock your password manager and try again.",
            ),
            (
                Account::SignedOut | Account::Failed | Account::RemovalFailed,
                Some((_, words)),
                _,
            ) => Some(words),
            _ => None,
        }
    }

    pub fn status(&self) -> Status<'static> {
        let c = colors();
        let (icon, word, color) = match self.account() {
            Account::NotConnected | Account::Renewing => {
                (icons::OFFLINE, "Not connected", c.connection.offline)
            }
            Account::SignedOut => (icons::OFFLINE, "Signed out", c.connection.offline),
            Account::Failed => (icons::ERROR, "Connect failed", c.result.error),
            Account::RemovalFailed => (icons::ERROR, "Check sign-in", c.result.error),
            Account::Connecting => (icons::BUSY, "Connecting…", c.connection.busy),
            Account::Restoring => (icons::BUSY, "Signing in…", c.connection.busy),
            Account::Disconnecting => (icons::BUSY, "Disconnecting…", c.connection.busy),
            Account::RefreshFailing => (icons::WARN, "Sign-in failing", c.result.warning),
            Account::KeyringRefused => (icons::WARN, "Check sign-in", c.result.warning),
            Account::Connected => (icons::ONLINE, "Connected", c.connection.connected),
        };
        Status { icon, word, color }
    }

    pub fn account_epoch(&self) -> u64 {
        self.account_epoch
    }

    pub fn login(&self) -> Option<&Login> {
        self.session.as_ref()
    }

    pub fn campaign_session(&self) -> (u64, Option<Session>) {
        (self.account_epoch, self.login().and_then(Login::session))
    }

    /// The next start signs in with this sign-in again.
    pub fn remembered(&self) -> bool {
        self.session.is_some() && self.saved && self.refused.is_none()
    }

    fn working(&self) -> bool {
        matches!(
            self.account(),
            Account::Restoring | Account::Connecting | Account::Disconnecting
        )
    }

    pub fn can_forget(&self) -> bool {
        !self.working() && (self.session.is_some() || self.saved)
    }

    pub fn form_open(&self) -> bool {
        match self.account() {
            Account::SignedOut | Account::Failed | Account::Connecting => true,
            Account::Restoring | Account::Disconnecting | Account::RemovalFailed => false,
            _ => self.form || !self.cookie.for_connect().is_empty(),
        }
    }

    pub fn focus_sign_in(&mut self) {
        self.form = true;
        self.focus_cookie = true;
    }

    pub fn take_focus_cookie(&mut self) -> bool {
        std::mem::take(&mut self.focus_cookie)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn cookie(&self) -> &str {
        self.cookie.for_connect()
    }

    pub fn pasted_cookie(&self) -> Option<&str> {
        self.cookie.retry().is_none().then_some(&self.cookie.paste)
    }

    pub fn set_cookie(&mut self, words: &str) {
        self.cookie.paste = Zeroizing::new(words.to_owned());
    }

    pub fn connect_reason(&self) -> Option<&'static str> {
        let blank = self.cookie.for_connect().trim().is_empty();
        blank.then_some("Paste your sign-in cookie first.")
    }

    pub fn connect_ready(&self) -> bool {
        self.form_open() && !self.working() && self.connect_reason().is_none()
    }

    /// What Connect does to a saved sign-in: Some(true) replaces it, Some(false) removes it.
    pub fn saved_change(&self) -> Option<bool> {
        (self.saved && !(self.cookie.is_saved() && self.remember)).then_some(self.remember)
    }

    pub fn connect(&mut self, ctx: &StateContext) {
        if self.connect_ready() {
            let cookie = Zeroizing::new(self.cookie.for_connect().trim().to_owned());
            let remember = self.remember;
            self.send(Action::Connect { cookie, remember }, ctx);
        }
    }

    pub fn cancel_sign_in(&mut self) {
        if let Some((_, request @ (Request::Restore | Request::Connect { .. }))) = self.pending {
            self.saved |= request == Request::Restore;
            self.pending = None;
        }
        self.failed = None;
        self.cookie = Cookie::default();
        self.form = false;
        self.focus_cookie = false;
    }

    pub fn disconnect(&mut self, ctx: &StateContext) {
        self.cancel_sign_in();
        self.remember = false;
        self.send(Action::Forget, ctx);
    }

    /// Try again what the account's state says has failed.
    pub fn retry(&mut self, ctx: &StateContext) {
        match (self.account(), &self.session, self.refused) {
            (Account::RemovalFailed, ..) => self.disconnect(ctx),
            (Account::RefreshFailing, Some(session), _) if self.pending.is_none() => {
                self.send(Action::Refresh(session.cookie()), ctx);
            }
            (Account::KeyringRefused, Some(session), Some(remember)) if self.pending.is_none() => {
                let cookie = session.cookie();
                self.send(Action::Store { cookie, remember }, ctx);
            }
            _ => {}
        }
    }

    fn send(&mut self, action: Action, ctx: &StateContext) {
        let request = match action {
            Action::Restore => Request::Restore,
            Action::Connect { remember, .. } => Request::Connect { remember },
            Action::Store { remember, .. } => Request::Store { remember },
            Action::Forget => Request::Forget,
            Action::Refresh(_) => Request::Refresh,
        };
        if !matches!(request, Request::Refresh | Request::Store { .. }) {
            self.session = None;
            self.renewal = None;
            self.refused = None;
            self.account_epoch += 1;
        }
        self.failed = None;
        self.generation += 1;
        let id = self.generation;
        let worker = self.worker.get_or_insert_with(|| Worker::new(ctx.waker()));
        match worker.send(id, action) {
            Ok(()) => self.pending = Some((id, request)),
            Err(error) => self.failed = Some((Account::Failed, error)),
        }
    }

    /// Connect can try this cookie again without putting it in the paste field.
    fn expired(&mut self) {
        let saved = self.remembered();
        if let Some(session) = self.session.take()
            && self.cookie.for_connect().is_empty()
        {
            self.cookie.previous = Some(PreviousCookie {
                value: session.cookie(),
                saved,
            });
            self.remember = saved;
        }
        self.renewal = None;
        let words = "Your sign-in ended. Select Connect to sign in again.";
        self.failed = Some((Account::SignedOut, words.into()));
    }

    fn complete(&mut self, reply: Reply, ctx: &StateContext) {
        let Some((_, request)) = self.pending.take_if(|(id, _)| *id == reply.id) else {
            return;
        };
        let outcome = match (request, reply.result) {
            (_, Ok(outcome)) => outcome,
            (Request::Refresh, Err(_)) => {
                if self.session.as_ref().is_some_and(|login| !login.expired()) {
                    let failures = self.renewal.map_or(1, |(failures, _)| failures + 1);
                    self.renewal = Some((failures, Instant::now() + refresh_backoff(failures)));
                } else {
                    self.expired();
                }
                return;
            }
            (Request::Restore, Err(error)) => {
                self.saved = true;
                self.failed = Some((Account::Failed, error));
                return;
            }
            (Request::Forget, Err(error)) => {
                self.saved = true;
                self.failed = Some((Account::RemovalFailed, error));
                return;
            }
            (_, Err(error)) => {
                self.failed = Some((Account::Failed, error));
                return;
            }
        };
        match request {
            Request::Store { remember } => {
                let refused = outcome.warning.is_some();
                self.saved = remember && !refused || refused && (self.saved || !remember);
                self.refused = refused.then_some(remember);
            }
            Request::Forget => self.saved = false,
            Request::Refresh => {
                self.renewal = None;
                if let (Some(login), Some(credentials)) = (&mut self.session, outcome.session) {
                    login.renew(credentials);
                }
            }
            Request::Restore | Request::Connect { .. } => {
                let epoch = self.account_epoch;
                self.session = outcome.session.map(|new| Login::new(epoch, new));
                let cookie = self.session.as_ref().map(|login| login.cookie());
                if cookie.is_some() {
                    self.cookie = Cookie::default();
                    self.form = false;
                }
                match (request, cookie) {
                    (Request::Connect { remember }, Some(cookie)) => {
                        self.send(Action::Store { cookie, remember }, ctx);
                    }
                    (_, cookie) => self.saved = cookie.is_some(),
                }
            }
        }
    }

    pub fn poll(&mut self, ctx: &StateContext) {
        if !std::mem::replace(&mut self.started, true) {
            self.send(Action::Restore, ctx);
        }
        while let Some(worker) = &self.worker {
            match worker.rx.try_recv() {
                Ok(reply) => self.complete(reply, ctx),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending = None;
                    let words = "The sign-in worker stopped. Restart Splat.";
                    self.failed = Some((Account::Failed, words.into()));
                    break;
                }
            }
        }
        if self.pending.is_none()
            && let Some(session) = &self.session
        {
            let due = self.renewal.is_none_or(|(_, at)| Instant::now() >= at);
            if session.expired() {
                self.expired();
            } else if session.needs_refresh() && due {
                self.send(Action::Refresh(session.cookie()), ctx);
            }
        }
        if self.session.is_some() || self.pending.is_some() {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_expiry(&mut self) {
        self.simulate(Account::Connected);
        self.expired();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn expire_during_renewal(&mut self) {
        let old = splat_content_ui::auth::Credentials::for_test(Duration::ZERO, Duration::ZERO);
        self.session.as_mut().unwrap().renew(old);
        self.pending = Some((self.generation, Request::Refresh));
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate(&mut self, account: Account) {
        self.cancel_sign_in();
        self.account_epoch += 1;
        self.generation += 1;
        let hour = Duration::from_secs(3600);
        let credentials = splat_content_ui::auth::Credentials::for_test(hour, hour * 2);
        let session = Some(Login::new(self.account_epoch, credentials));
        let request = match account {
            Account::Restoring => Some(Request::Restore),
            Account::Connecting => Some(Request::Connect { remember: false }),
            Account::Disconnecting => Some(Request::Forget),
            _ => None,
        };
        self.pending = request.map(|request| (self.generation, request));
        self.session = session.filter(|_| {
            use Account::{Connected, KeyringRefused, RefreshFailing};
            matches!(account, Connected | KeyringRefused | RefreshFailing)
        });
        self.saved = matches!(account, Account::Connected | Account::RemovalFailed);
        self.refused = (account == Account::KeyringRefused).then_some(true);
        self.renewal = (account == Account::RefreshFailing).then(|| (1, Instant::now()));
        self.failed = match account {
            Account::Failed => Some("Could not reach D&D Beyond. Check your connection."),
            Account::RemovalFailed => Some("Unlock your password manager and try again."),
            Account::SignedOut => Some("Your sign-in ended."),
            _ => None,
        }
        .map(|words| (account, words.to_owned()));
    }
}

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
            let mut settings = Settings {
                worker: Some(worker),
                ..Settings::default()
            };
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
    }
    #[test]
    fn a_failed_removal_keeps_disconnect_until_it_works() {
        let mut sign_in = SignIn::start();
        let (id, action) = sign_in.next();
        assert!(matches!(action, Action::Restore));
        sign_in.succeed(id, None, None);
        let could_not_remove = "The saved cookie could not be removed.";
        sign_in.settings.disconnect(&sign_in.ctx);
        let (id, action) = sign_in.next();
        assert!(matches!(action, Action::Forget));
        sign_in.reply(id, Err(could_not_remove.into()));
        assert_eq!(sign_in.settings.account(), Account::RemovalFailed);
        assert_eq!(sign_in.settings.problem(), Some(could_not_remove));
        sign_in.settings.retry(&sign_in.ctx);
        let (id, action) = sign_in.next();
        assert!(matches!(action, Action::Forget));
        sign_in.succeed(id, None, None);
        assert_eq!(sign_in.settings.account(), Account::NotConnected);
        assert!(!sign_in.settings.can_forget());
    }
    #[test]
    fn a_cancelled_sign_in_changes_no_keyring_and_a_refused_keyring_can_be_asked_again() {
        let mut sign_in = SignIn::start();
        let (id, action) = sign_in.next();
        assert!(matches!(action, Action::Restore));
        assert_eq!(sign_in.settings.account(), Account::Restoring);
        sign_in.settings.cancel_sign_in();
        sign_in.accept_login(id);
        assert_eq!(sign_in.settings.account(), Account::NotConnected);
        let id = sign_in.connect("fixture");
        sign_in.settings.cancel_sign_in();
        sign_in.accept_login(id);
        assert_eq!(sign_in.settings.account(), Account::NotConnected);
        assert!(sign_in.settings.cookie().is_empty());
        for remember in [true, false] {
            sign_in.settings.remember = remember;
            assert_eq!(sign_in.settings.saved_change(), Some(remember));
            let id = sign_in.connect("fixture");
            let epoch = sign_in.settings.account_epoch();
            sign_in.accept_login(id);
            for (warning, account) in [
                (Some("locked"), Account::KeyringRefused),
                (None, Account::Connected),
            ] {
                let (id, action) = sign_in.next();
                assert!(matches!(action, Action::Store { remember: r, .. } if r == remember));
                sign_in.succeed(id, None, warning);
                assert_eq!(sign_in.settings.account(), account);
                let (current, session) = sign_in.settings.campaign_session();
                assert_eq!((current, session.unwrap().epoch()), (epoch, epoch));
                let kept = remember && warning.is_none();
                assert_eq!(sign_in.settings.remembered(), kept);
                let saved = remember || warning.is_some();
                assert_eq!(sign_in.settings.saved_change(), saved.then_some(remember));
                sign_in.settings.retry(&sign_in.ctx);
            }
        }
    }
    #[test]
    fn a_failed_refresh_keeps_the_session_and_retries_later() {
        let mut sign_in = SignIn::restored(Duration::ZERO, Duration::from_secs(600));
        let (id, action) = sign_in.next();
        assert!(matches!(action, Action::Refresh(_)));
        let (account, session) = sign_in.settings.campaign_session();
        let session = session.expect("a refresh keeps the current token");
        sign_in.reply(id, Err("Could not reach D&D Beyond.".into()));
        assert_eq!(sign_in.settings.account(), Account::RefreshFailing);
        assert!(sign_in.settings.campaign_session().1.is_some());
        sign_in.settings.renewal.as_mut().unwrap().1 = Instant::now();
        sign_in.settings.poll(&sign_in.ctx);
        let (id, action) = sign_in.next();
        assert!(matches!(action, Action::Refresh(_)));
        sign_in.accept_login(id);
        assert_eq!(sign_in.settings.account(), Account::Connected);
        assert_eq!(sign_in.settings.account_epoch(), account);
        assert!(sign_in.settings.remembered());
        let client = reqwest::blocking::Client::new();
        assert!(session.authorize(client.get("https://example.com")).is_ok());
        let id = sign_in.connect("replacement");
        let (next, pending) = sign_in.settings.campaign_session();
        assert_ne!(next, account);
        assert!(pending.is_none());
        sign_in.accept_login(id);
        assert_eq!(sign_in.settings.account_epoch(), next);
        assert!(sign_in.settings.campaign_session().1.is_some());
        assert!(
            session
                .authorize(client.get("https://example.com"))
                .is_err()
        );
    }
    #[test]
    fn an_expired_session_ends_with_words_and_the_cookie_ready_to_retry() {
        // The old sign-in can end while its renewal is on the way.
        let mut waiting = SignIn::restored(Duration::ZERO, Duration::from_secs(60));
        let (id, action) = waiting.next();
        assert!(matches!(action, Action::Refresh(_)));
        let epoch = waiting.settings.account_epoch();
        waiting.settings.expire_during_renewal();
        assert_eq!(waiting.settings.status().word, "Not connected");
        assert!(waiting.settings.campaign_session().1.is_none());
        waiting.accept_login(id);
        assert_eq!(waiting.settings.account_epoch(), epoch);
        assert_eq!(waiting.settings.account(), Account::Connected);
        assert!(waiting.settings.campaign_session().1.is_some());

        let mut direct = SignIn::restored(Duration::ZERO, Duration::ZERO);
        assert!(direct.settings.pasted_cookie().is_none());
        direct.settings.connect(&direct.ctx);
        let (id, action) = direct.next();
        assert!(
            matches!(action, Action::Connect { cookie, remember: true } if cookie.as_str() == "test-cookie")
        );
        direct.settings.cancel_sign_in();
        direct.accept_login(id);
        assert!(direct.settings.cookie().is_empty() && !direct.settings.connect_ready());
        assert_eq!(direct.settings.account(), Account::NotConnected);
        assert!(direct.commands.try_recv().is_err());

        let mut edited = SignIn::restored(Duration::ZERO, Duration::ZERO);
        edited.settings.set_cookie("replacement");
        assert_eq!(edited.settings.saved_change(), Some(true));
        edited.settings.set_cookie("");
        assert!(edited.settings.connect_ready() && edited.settings.saved_change().is_none());
        assert!(edited.settings.pasted_cookie().is_none());
        edited.settings.connect(&edited.ctx);
        let (id, action) = edited.next();
        assert!(
            matches!(action, Action::Connect { cookie, remember: true } if cookie.as_str() == "test-cookie")
        );
        edited.accept_login(id);
        assert!(edited.settings.cookie().is_empty());
        let (id, action) = edited.next();
        assert!(matches!(action, Action::Store { remember: true, .. }));
        edited.succeed(id, None, None);
        assert!(edited.settings.remembered());

        for (cookie, replacement) in [("test-cookie", None), ("replacement", Some(true))] {
            let mut sign_in = SignIn::restored(Duration::ZERO, Duration::ZERO);
            assert!(sign_in.settings.campaign_session().1.is_none());
            assert_eq!(sign_in.settings.account(), Account::SignedOut);
            assert!(sign_in.settings.problem().unwrap().contains("ended"));
            assert_eq!(sign_in.settings.cookie(), "test-cookie");
            assert!(sign_in.settings.remember);
            sign_in.settings.set_cookie(cookie);
            assert_eq!(sign_in.settings.saved_change(), replacement);
            let id = sign_in.connect(cookie);
            sign_in.accept_login(id);
            let (id, action) = sign_in.next();
            assert!(matches!(action, Action::Store { remember: true, .. }));
            sign_in.succeed(id, None, None);
            assert!(sign_in.settings.remembered());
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
        sign_in.settings.disconnect(&sign_in.ctx);
        let (forget, action) = sign_in.next();
        assert!(matches!(action, Action::Forget));
        assert!(sign_in.settings.cookie().is_empty());
        sign_in.reply(restore, Err("stale error".into()));
        assert_eq!(sign_in.settings.account(), Account::Disconnecting);

        sign_in.succeed(forget, None, None);
        assert_eq!(sign_in.settings.account(), Account::NotConnected);
        assert!(sign_in.settings.campaign_session().1.is_none());
    }
}
