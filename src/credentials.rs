//! Secrets in the desktop keyring: the D&D Beyond sign-in, and one key for each service that
//! processes a recording. Nothing here reaches a file, a log or an error text.
use crate::auth::{self, Credentials};
use crate::processing::KeyService;
use crate::state_context::Waker;
use sha2::{Digest, Sha256};
use std::{
    sync::mpsc::{self, Receiver, Sender},
    thread,
};
use zeroize::Zeroizing;

const SIGN_IN: &str = "dndbeyond-session";
const DIRECTORY: &str = "splat-services-v1\n";

pub(crate) type Secret = Zeroizing<String>;

/// An API key for processing a recording, one for each task.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Hash)]
pub enum KeySlot {
    Speech,
    Llm,
}

/// A test build has a keyring of its own, and no route to the desktop's.
#[derive(Clone, Default)]
pub(crate) struct Keyring {
    #[cfg(any(test, feature = "test-support"))]
    entries: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, Secret>>>,
    #[cfg(any(test, feature = "test-support"))]
    locked: Option<String>,
}

#[cfg(not(any(test, feature = "test-support")))]
impl Keyring {
    fn read(&self, account: &str) -> Result<Option<Secret>, String> {
        let entry = keyring::Entry::new("splat", account);
        match entry.and_then(|entry| entry.get_password()) {
            Ok(entry) => Ok(Some(Zeroizing::new(entry))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err("Could not read the desktop keyring. Unlock it and try again.".into()),
        }
    }

    fn write(&self, account: &str, value: &str) -> Result<(), String> {
        keyring::Entry::new("splat", account)
            .and_then(|entry| entry.set_password(value))
            .map_err(|_| "The key could not be saved in the desktop keyring.".into())
    }

    fn delete(&self, account: &str) -> Result<(), String> {
        let entry = keyring::Entry::new("splat", account);
        match entry.and_then(|entry| entry.delete_credential()) {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err("The key could not be removed from the desktop keyring.".into()),
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Keyring {
    #[cfg(test)]
    pub(crate) fn lock(&mut self, service: Option<&KeyService>) {
        self.locked = service.map(account);
    }

    fn unlocked(&self, account: &str) -> Result<(), String> {
        let locked = self.locked.as_deref() == Some(account);
        if locked {
            Err("Locked.".into())
        } else {
            Ok(())
        }
    }

    fn read(&self, account: &str) -> Result<Option<Secret>, String> {
        Ok(self.entries.lock().unwrap().get(account).cloned())
    }

    fn write(&self, account: &str, value: &str) -> Result<(), String> {
        self.unlocked(account)?;
        let value = Zeroizing::new(value.to_owned());
        self.entries.lock().unwrap().insert(account.into(), value);
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<(), String> {
        self.unlocked(account)?;
        self.entries.lock().unwrap().remove(account);
        Ok(())
    }
}

fn account(service: &KeyService) -> String {
    let owner = serde_json::to_vec(service).expect("a service contains only strings");
    format!("recording-key-{:x}", Sha256::digest(owner))
}

/// What each key's entry starts with: the service it may go to.
fn owner(service: &KeyService) -> String {
    let owner = serde_json::to_string(service).expect("a service contains only strings");
    format!("splat-key-v1\n{owner}\n")
}

/// The keys of services. A list of them, also in the keyring, names each one: the name goes in
/// before the key and out after it, so an interruption cannot leave a key that nothing lists.
impl Keyring {
    fn list_account(slot: KeySlot) -> &'static str {
        match slot {
            KeySlot::Speech => "speech-api-key",
            KeySlot::Llm => "llm-api-key",
        }
    }

    fn names(&self, slot: KeySlot) -> Result<Vec<KeyService>, String> {
        let Some(value) = self.read(Self::list_account(slot))? else {
            return Ok(Vec::new());
        };
        value
            .strip_prefix(DIRECTORY)
            .and_then(|names| serde_json::from_str(names).ok())
            .ok_or_else(|| "Splat could not read the saved service list.".to_owned())
    }

    fn write_names(&self, slot: KeySlot, names: &[KeyService]) -> Result<(), String> {
        let names = serde_json::to_string(names).expect("services contain only strings");
        self.write(Self::list_account(slot), &format!("{DIRECTORY}{names}"))
    }

    pub(crate) fn list(&self, slot: KeySlot) -> Result<Vec<KeyService>, String> {
        let mut names = self.names(slot)?;
        // An entry that does not read stays listed, so that the DM can remove it.
        names.retain(|service| !matches!(self.load(service), Ok(None)));
        Ok(names)
    }

    pub(crate) fn load(&self, service: &KeyService) -> Result<Option<Secret>, String> {
        let Some(entry) = self.read(&account(service))? else {
            return Ok(None);
        };
        entry
            .strip_prefix(&owner(service))
            .filter(|secret| !secret.trim().is_empty())
            .map(|secret| Some(Zeroizing::new(secret.to_owned())))
            .ok_or_else(|| "The saved key changed. Remove it and paste it again.".to_owned())
    }

    pub(crate) fn save(&self, service: &KeyService, secret: &str) -> Result<(), String> {
        let mut names = self.names(service.slot)?;
        if !names.contains(service) {
            names.push(service.clone());
            self.write_names(service.slot, &names)?;
        }
        let entry = Zeroizing::new(format!("{}{secret}", owner(service)));
        self.write(&account(service), &entry)
    }

    pub(crate) fn forget(&self, service: &KeyService) -> Result<(), String> {
        let mut names = self.names(service.slot)?;
        self.delete(&account(service))?;
        names.retain(|name| name != service);
        self.write_names(service.slot, &names)
    }
}

pub enum Action {
    Restore,
    Connect {
        cookie: Secret,
        remember: bool,
    },
    /// Only after Settings accepted the matching sign-in reply, so that a cancelled Connect
    /// never changes the keyring.
    Store {
        cookie: Secret,
        remember: bool,
    },
    Refresh(Secret),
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

fn perform(vault: &Keyring, action: Action) -> Result<Outcome, String> {
    let forget = || {
        vault.delete(SIGN_IN).map_err(|_| {
            "Splat signed out on this computer. Unlock your password manager and try again to remove the saved sign-in.".to_owned()
        })
    };
    let (mut session, mut warning) = (None, None);
    match action {
        Action::Restore => {
            let saved = vault.read(SIGN_IN).map_err(|_| {
                "Could not read the desktop keyring. You can connect without saving your sign-in."
            })?;
            session = saved.map(auth::connect).transpose()?;
        }
        Action::Connect { cookie, .. } | Action::Refresh(cookie) => {
            session = Some(auth::connect(cookie)?);
        }
        Action::Store {
            cookie,
            remember: true,
        } => {
            warning = vault.write(SIGN_IN, &cookie).err().map(|_| {
                "Connected, but your sign-in could not be saved in the desktop keyring.".to_owned()
            });
        }
        Action::Store { .. } => warning = forget().err(),
        Action::Forget => forget()?,
    }
    Ok(Outcome { session, warning })
}

impl Worker {
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_channels() -> (Self, Receiver<(u64, Action)>, Sender<Reply>) {
        let (tx, commands) = mpsc::channel();
        let (results, rx) = mpsc::channel();
        (Self { tx, rx }, commands, results)
    }

    /// One worker does the keyring's writes in their order, also those still queued when the
    /// window closes.
    pub fn new(ctx: Waker) -> Self {
        let (tx, commands) = mpsc::channel();
        let (results, rx) = mpsc::channel();
        thread::spawn(move || {
            let vault = Keyring::default();
            while let Ok((id, action)) = commands.recv() {
                let result = perform(&vault, action);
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
    use crate::processing::{Config, OPENAI_URL, Provider};

    #[test]
    fn each_address_provider_and_task_has_its_own_key() {
        use KeySlot::{Llm, Speech};
        let mut vault = Keyring::default();
        let mut config = Config {
            provider: Provider::OpenAiCompatible,
            llm_url: OPENAI_URL.into(),
            ..Config::default()
        };
        let speech = config.key_service(Speech).unwrap();
        let text = config.key_service(Llm).unwrap();
        config.speech_url.push('/');
        assert!(config.key_service(Speech).unwrap() == speech);
        config.speech_url.push_str("other");
        let other = config.key_service(Speech).unwrap();
        config.provider = Provider::Anthropic;
        let provider = config.key_service(Llm).unwrap();
        let all = [
            (&speech, "first"),
            (&other, "second"),
            (&text, "third"),
            (&provider, "fourth"),
        ];
        for (service, words) in all {
            vault.save(service, words).unwrap();
        }
        for (service, words) in all {
            assert_eq!(vault.load(service).unwrap().unwrap().as_str(), words);
        }
        let count = |vault: &Keyring, slot| vault.list(slot).unwrap().len();
        assert_eq!((count(&vault, Speech), count(&vault, Llm)), (2, 2));
        vault.lock(Some(&speech));
        assert!(vault.save(&speech, "fifth").is_err() && vault.forget(&speech).is_err());
        assert_eq!(vault.load(&speech).unwrap().unwrap().as_str(), "first");
        vault.lock(None);
        vault.forget(&speech).unwrap();
        assert!(vault.load(&speech).unwrap().is_none());
        assert_eq!((count(&vault, Speech), count(&vault, Llm)), (1, 2));
        let entry = format!("{}first", owner(&speech));
        vault.write(&account(&other), &entry).unwrap();
        assert!(vault.load(&other).is_err(), "another service's key");
    }

    #[test]
    fn a_sign_in_is_kept_forgotten_and_a_locked_keyring_is_reported() {
        let mut vault = Keyring::default();
        let store = |vault: &Keyring, remember| {
            let cookie = Zeroizing::new("test-cookie".to_owned());
            let action = Action::Store { cookie, remember };
            perform(vault, action).unwrap().warning
        };
        assert!(perform(&vault, Action::Restore).unwrap().session.is_none());
        assert_eq!(store(&vault, true), None);
        assert!(vault.read(SIGN_IN).unwrap().is_some());
        vault.locked = Some(SIGN_IN.into());
        assert!(store(&vault, true).unwrap().contains("could not be saved"));
        assert!(store(&vault, false).is_some());
        assert!(perform(&vault, Action::Forget).is_err());
        vault.locked = None;
        assert!(perform(&vault, Action::Forget).unwrap().warning.is_none());
        assert!(vault.read(SIGN_IN).unwrap().is_none());
    }
}
