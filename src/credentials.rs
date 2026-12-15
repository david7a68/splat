use crate::auth::{self, Credentials};
use crate::processing::{Config, KeyService};

#[path = "credentials/recording.rs"]
mod recording;
use crate::state_context::Waker;
pub(crate) use recording::{Keyring, Listing, Stamp, UNBOUND, UnboundKey};
use std::{
    sync::mpsc::{self, Receiver, Sender},
    thread,
};
use zeroize::Zeroizing;

trait Vault: Send {
    fn load(&self) -> Result<Option<Zeroizing<String>>, String>;
    fn save(&self, cookie: &str) -> Result<(), String>;
    fn forget(&self) -> Result<(), String>;
}

#[cfg(not(any(test, feature = "test-support")))]
struct DesktopVault;

#[cfg(not(any(test, feature = "test-support")))]
fn entry() -> Result<keyring::Entry, String> {
    keyring::Entry::new("splat", "dndbeyond-session")
        .map_err(|_| "The desktop keyring is unavailable.".into())
}

#[cfg(not(any(test, feature = "test-support")))]
impl Vault for DesktopVault {
    fn load(&self) -> Result<Option<Zeroizing<String>>, String> {
        match entry()?.get_password() {
            Ok(cookie) => Ok(Some(Zeroizing::new(cookie))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err(
                "Could not read the desktop keyring. You can connect without saving your sign-in."
                    .into(),
            ),
        }
    }

    fn save(&self, cookie: &str) -> Result<(), String> {
        entry()?.set_password(cookie).map_err(|_| {
            "Connected, but your sign-in could not be saved in the desktop keyring.".into()
        })
    }

    fn forget(&self) -> Result<(), String> {
        match entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err("Splat signed out on this computer. Unlock your password manager and try again to remove the saved sign-in.".into()),
        }
    }
}

// Test builds have no route to the desktop keyring: nothing to load, nothing saved.
#[cfg(any(test, feature = "test-support"))]
struct DesktopVault;

#[cfg(any(test, feature = "test-support"))]
impl Vault for DesktopVault {
    fn load(&self) -> Result<Option<Zeroizing<String>>, String> {
        Ok(None)
    }

    fn save(&self, _: &str) -> Result<(), String> {
        Err("Connected, but your sign-in could not be saved in the desktop keyring.".into())
    }

    fn forget(&self) -> Result<(), String> {
        Ok(())
    }
}

/// An API key for later processing of a recording, one for each service.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Hash)]
pub enum KeySlot {
    Speech,
    Llm,
}

/// One keyring value, so even an interrupted replacement cannot give the
/// previous secret a new owner. Keep the secret out of Debug and serde.
#[derive(Clone)]
pub(crate) struct ProcessingKey {
    service: KeyService,
    secret: Zeroizing<String>,
}

impl ProcessingKey {
    pub fn new(service: KeyService, secret: &str) -> Self {
        Self {
            service,
            secret: Zeroizing::new(secret.to_owned()),
        }
    }

    pub fn service(&self) -> &KeyService {
        &self.service
    }

    pub fn for_service(&self, slot: KeySlot, config: &Config) -> Option<Zeroizing<String>> {
        self.service
            .matches(slot, config)
            .then(|| self.secret.clone())
    }

    fn encode(&self) -> Zeroizing<String> {
        let owner = serde_json::to_string(&self.service).expect("a service contains only strings");
        Zeroizing::new(format!("splat-key-v1\n{owner}\n{}", self.secret.as_str()))
    }

    fn decode(slot: KeySlot, entry: &str) -> Result<Self, String> {
        // A plain key may predate an interrupted change of service. There is
        // no safe way to infer its owner from session-processing.json.
        if let Some((owner, secret)) = entry
            .strip_prefix("splat-key-v1\n")
            .and_then(|s| s.split_once('\n'))
            && let Ok(service) = serde_json::from_str::<KeyService>(owner)
            && let Some(service) = service.normalized()
            && service.slot == slot
            && !secret.trim().is_empty()
        {
            return Ok(Self::new(service, secret));
        }
        Err(UNBOUND.into())
    }
}

/// Keyring calls can wait on a locked wallet, so none runs on the UI thread.
pub fn in_background(work: impl FnOnce() + Send + 'static) {
    thread::spawn(work);
}

pub enum Action {
    Restore,
    Connect {
        cookie: Zeroizing<String>,
        remember: bool,
    },
    /// Only after Settings accepted the matching sign-in reply. A cancelled
    /// Connect can finish authenticating, but can never change the vault.
    Store {
        cookie: Zeroizing<String>,
        remember: bool,
    },
    Refresh(Zeroizing<String>),
    Forget,
}

pub struct Outcome {
    pub session: Option<Credentials>,
    pub warning: Option<String>,
}

pub struct Reply {
    pub id: u64,
    pub result: Result<Outcome, String>,
}

pub struct Worker {
    tx: Sender<(u64, Action)>,
    pub rx: Receiver<Reply>,
}

fn perform(vault: &dyn Vault, action: Action) -> Result<Outcome, String> {
    match action {
        Action::Restore => match vault.load()? {
            Some(cookie) => Ok(Outcome {
                session: Some(auth::connect(cookie)?),
                warning: None,
            }),
            None => Ok(Outcome {
                session: None,
                warning: None,
            }),
        },
        Action::Connect { cookie, .. } | Action::Refresh(cookie) => Ok(Outcome {
            session: Some(auth::connect(cookie)?),
            warning: None,
        }),
        Action::Store { cookie, remember } => Ok(Outcome {
            session: None,
            warning: if remember {
                vault.save(&cookie).err()
            } else {
                vault.forget().err()
            },
        }),
        Action::Forget => {
            vault.forget()?;
            Ok(Outcome {
                session: None,
                warning: None,
            })
        }
    }
}

impl Worker {
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_channels() -> (Self, Receiver<(u64, Action)>, Sender<Reply>) {
        let (tx, commands) = mpsc::channel();
        let (results, rx) = mpsc::channel();
        (Self { tx, rx }, commands, results)
    }

    pub fn new(ctx: Waker) -> Self {
        let (tx, commands) = mpsc::channel();
        let (results, rx) = mpsc::channel();
        // One worker serializes keyring writes and deletes. A late connect can
        // never save credentials after a queued disconnect has removed them.
        thread::spawn(move || {
            while let Ok((id, action)) = commands.recv() {
                let result = perform(&DesktopVault, action);
                // Drain queued operations even if the window closed, so a queued
                // Forget still runs after an in-flight Connect.
                let _ = results.send(Reply { id, result });
                ctx.request_repaint();
            }
        });
        Self { tx, rx }
    }

    pub fn send(&self, id: u64, action: Action) -> Result<(), String> {
        self.tx
            .send((id, action))
            .map_err(|_| "The sign-in worker stopped. Restart Splat to reconnect.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn a_keyring_entry_binds_the_slot_provider_and_address_to_one_secret() {
        use crate::processing::Provider;
        let config = Config {
            provider: Provider::OpenAiCompatible,
            llm_url: crate::processing::OPENAI_URL.into(),
            ..Config::default()
        };
        for (slot, other) in [
            (KeySlot::Speech, KeySlot::Llm),
            (KeySlot::Llm, KeySlot::Speech),
        ] {
            let entry = ProcessingKey::new(config.key_service(slot).unwrap(), "fixture").encode();
            let key = ProcessingKey::decode(slot, &entry).unwrap();
            assert_eq!(key.for_service(slot, &config).unwrap().as_str(), "fixture");
            assert!(ProcessingKey::decode(other, &entry).is_err());
            assert!(ProcessingKey::decode(slot, "old unbound secret").is_err());
            assert!(ProcessingKey::decode(slot, "splat-key-v1\n{}\nfixture").is_err());
            let mut changed = config.clone();
            match slot {
                KeySlot::Speech => changed.speech_url.push_str("/other"),
                KeySlot::Llm => changed.provider = Provider::Anthropic,
            }
            assert!(
                key.for_service(slot, &changed).is_none(),
                "a different service"
            );
            assert!(key.for_service(other, &config).is_none());
        }
    }

    struct FakeVault(Mutex<Option<String>>);
    impl Vault for FakeVault {
        fn load(&self) -> Result<Option<Zeroizing<String>>, String> {
            Ok(self.0.lock().unwrap().clone().map(Zeroizing::new))
        }
        fn save(&self, cookie: &str) -> Result<(), String> {
            *self.0.lock().unwrap() = Some(cookie.into());
            Ok(())
        }
        fn forget(&self) -> Result<(), String> {
            *self.0.lock().unwrap() = None;
            Ok(())
        }
    }

    #[test]
    fn missing_session_restores_without_network_and_disconnect_removes_saved_cookie() {
        let vault = FakeVault(Mutex::new(None));
        assert!(perform(&vault, Action::Restore).unwrap().session.is_none());
        vault.save("test-cookie").unwrap();
        assert!(perform(&vault, Action::Forget).unwrap().warning.is_none());
        assert!(vault.load().unwrap().is_none());
    }

    #[test]
    fn delete_failure_is_reported() {
        struct LockedVault;
        impl Vault for LockedVault {
            fn load(&self) -> Result<Option<Zeroizing<String>>, String> {
                Err("locked".into())
            }
            fn save(&self, _: &str) -> Result<(), String> {
                Err("locked".into())
            }
            fn forget(&self) -> Result<(), String> {
                Err("locked".into())
            }
        }
        assert!(perform(&LockedVault, Action::Restore).is_err());
        assert_eq!(
            perform(&LockedVault, Action::Forget).err().as_deref(),
            Some("locked")
        );
        for remember in [false, true] {
            let outcome = perform(
                &LockedVault,
                Action::Store {
                    cookie: Zeroizing::new("test-cookie".to_owned()),
                    remember,
                },
            )
            .unwrap();
            assert_eq!(outcome.warning.as_deref(), Some("locked"));
        }
    }
}
