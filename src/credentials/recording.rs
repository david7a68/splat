//! One desktop entry for each purpose, provider and normalized base URL. The two purpose
//! entries are directories, also in the keyring. Register a name before writing its key and
//! remove the key first. An interruption can leave an empty name, never an undiscoverable key.
use super::{KeyService, KeySlot, ProcessingKey, Zeroizing};
use sha2::{Digest, Sha256};

const DIRECTORY: &str = "splat-services-v1\n";
pub(crate) const UNBOUND: &str =
    "Splat cannot tell which service owns an older key. Remove it and paste the key again.";
const CHANGED: &str = "The saved key changed. Reopen Splat to check it before trying again.";

/// Identify the exact entry checked before a confirmation, without retaining the key.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stamp([u8; 32]);

impl ProcessingKey {
    fn stamp(&self) -> Stamp {
        Stamp(Sha256::digest(self.encode().as_bytes()).into())
    }
}

/// Only reading an unbound entry grants permission to remove that exact entry.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct UnboundKey {
    slot: KeySlot,
    stamp: Stamp,
}

pub(crate) enum Listing<T> {
    Services(Vec<T>),
    Unbound(UnboundKey),
}

impl<T> Listing<T> {
    fn services(self) -> Result<Vec<T>, String> {
        match self {
            Self::Services(services) => Ok(services),
            Self::Unbound(_) => Err(UNBOUND.into()),
        }
    }
}

impl KeySlot {
    fn directory(self) -> &'static str {
        match self {
            Self::Speech => "speech-api-key",
            Self::Llm => "llm-api-key",
        }
    }
}

fn account(service: &KeyService) -> String {
    let owner = serde_json::to_vec(service).expect("a service contains only strings");
    format!("recording-key-{:x}", Sha256::digest(owner))
}

#[derive(Clone, Default)]
pub(crate) struct Keyring {
    // Each fixture owns its own keyring. Test builds have no route to the desktop keyring.
    #[cfg(any(test, feature = "test-support"))]
    entries: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, Zeroizing<String>>>>,
    #[cfg(test)]
    rejected: Option<String>,
}

#[cfg(not(any(test, feature = "test-support")))]
impl Keyring {
    fn entry(account: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new("splat", account)
            .map_err(|_| "The desktop keyring is unavailable.".into())
    }

    fn read(&self, account: &str) -> Result<Option<Zeroizing<String>>, String> {
        match Self::entry(account)?.get_password() {
            Ok(entry) => Ok(Some(Zeroizing::new(entry))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err("Could not read the desktop keyring. Unlock it and try again.".into()),
        }
    }

    fn write(&self, account: &str, value: &str) -> Result<(), String> {
        Self::entry(account)?
            .set_password(value)
            .map_err(|_| "The key could not be saved in the desktop keyring.".into())
    }

    fn delete(&self, account: &str) -> Result<(), String> {
        match Self::entry(account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err("The key could not be removed from the desktop keyring.".into()),
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Keyring {
    #[cfg(test)]
    pub(crate) fn reject(&mut self, service: Option<&KeyService>) {
        self.rejected = service.map(account);
    }

    fn read(&self, account: &str) -> Result<Option<Zeroizing<String>>, String> {
        Ok(self.entries.lock().unwrap().get(account).cloned())
    }

    fn write(&self, account: &str, value: &str) -> Result<(), String> {
        #[cfg(test)]
        if self.rejected.as_deref() == Some(account) {
            return Err("Locked.".into());
        }
        self.entries
            .lock()
            .unwrap()
            .insert(account.into(), Zeroizing::new(value.into()));
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<(), String> {
        #[cfg(test)]
        if self.rejected.as_deref() == Some(account) {
            return Err("Could not remove the key.".into());
        }
        self.entries.lock().unwrap().remove(account);
        Ok(())
    }
}

impl Keyring {
    fn write_directory(&self, slot: KeySlot, services: &[KeyService]) -> Result<(), String> {
        let names = serde_json::to_string(services).expect("services contain only strings");
        self.write(slot.directory(), &format!("{DIRECTORY}{names}"))
    }

    fn directory(&self, slot: KeySlot) -> Result<Listing<KeyService>, String> {
        let Some(value) = self.read(slot.directory())? else {
            return Ok(Listing::Services(Vec::new()));
        };
        if let Some(names) = value.strip_prefix(DIRECTORY) {
            return serde_json::from_str::<Vec<KeyService>>(names)
                .ok()
                .filter(|services| services.iter().all(|s| s.slot == slot))
                .map(Listing::Services)
                .ok_or_else(|| "Splat could not read the saved service list.".to_owned());
        }
        // Convert a single bound key once. On interruption the original entry remains the
        // source until the new copy exists. Never infer ownership from the settings file.
        let Ok(old) = ProcessingKey::decode(slot, &value) else {
            return Ok(Listing::Unbound(UnboundKey {
                slot,
                stamp: Stamp(Sha256::digest(value.as_bytes()).into()),
            }));
        };
        match self.load(&old.service)? {
            None => self.write(&account(&old.service), &old.encode())?,
            Some(key) if key.stamp() == old.stamp() => {}
            Some(_) => return Err(CHANGED.into()),
        }
        let names = vec![old.service];
        self.write_directory(slot, &names)?;
        Ok(Listing::Services(names))
    }

    pub(crate) fn list(&self, slot: KeySlot) -> Result<Listing<(KeyService, Stamp)>, String> {
        let names = match self.directory(slot)? {
            Listing::Services(names) => names,
            Listing::Unbound(key) => return Ok(Listing::Unbound(key)),
        };
        let mut saved = Vec::new();
        for owner in names {
            if let Some(key) = self.load(&owner)? {
                saved.push((owner, key.stamp()));
            }
        }
        Ok(Listing::Services(saved))
    }

    fn load(&self, owner: &KeyService) -> Result<Option<ProcessingKey>, String> {
        let Some(value) = self.read(&account(owner))? else {
            return Ok(None);
        };
        let key = ProcessingKey::decode(owner.slot, &value).map_err(|_| CHANGED.to_owned())?;
        if &key.service != owner {
            return Err(CHANGED.into());
        }
        Ok(Some(key))
    }

    pub(crate) fn load_checked(
        &self,
        owner: &KeyService,
        expected: Stamp,
    ) -> Result<ProcessingKey, String> {
        self.load(owner)?
            .filter(|key| key.stamp() == expected)
            .ok_or_else(|| CHANGED.to_owned())
    }

    pub(crate) fn save(
        &self,
        key: &ProcessingKey,
        expected: Option<Stamp>,
    ) -> Result<Stamp, String> {
        let owner = &key.service;
        let mut names = self.directory(owner.slot)?.services()?;
        if self.load(owner)?.map(|k| k.stamp()) != expected {
            return Err(CHANGED.into());
        }
        if !names.contains(owner) {
            names.push(owner.clone());
            self.write_directory(owner.slot, &names)?;
        }
        self.write(&account(owner), &key.encode())?;
        Ok(key.stamp())
    }

    pub(crate) fn forget(&self, owner: &KeyService, expected: Stamp) -> Result<(), String> {
        let mut names = self.directory(owner.slot)?.services()?;
        if let Some(key) = self.load(owner)? {
            if key.stamp() != expected {
                return Err(CHANGED.into());
            }
            self.delete(&account(owner))?;
        }
        names.retain(|name| name != owner);
        self.write_directory(owner.slot, &names)
    }

    pub(crate) fn forget_unbound(&self, expected: UnboundKey) -> Result<(), String> {
        let account = expected.slot.directory();
        if let Some(entry) = self.read(account)? {
            if Stamp(Sha256::digest(entry.as_bytes()).into()) != expected.stamp {
                return Err(CHANGED.into());
            }
            self.delete(account)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::processing::{Config, Provider};

    #[test]
    fn convert_once_and_keep_each_address_provider_and_purpose_separate() {
        use KeySlot::{Llm, Speech};
        let vault = Keyring::default();
        let services = |slot| vault.list(slot).unwrap().services().unwrap();
        vault.write(Speech.directory(), "unbound").unwrap();
        let Listing::Unbound(unbound) = vault.list(Speech).unwrap() else {
            panic!("a legacy key has no known service");
        };
        vault
            .write(Speech.directory(), "another unbound key")
            .unwrap();
        assert!(vault.forget_unbound(unbound).is_err());
        let Listing::Unbound(current) = vault.list(Speech).unwrap() else {
            panic!("the replacement must still be there");
        };
        vault.forget_unbound(current).unwrap();
        assert!(services(Speech).is_empty());
        let mut config = Config {
            provider: Provider::OpenAiCompatible,
            llm_url: crate::processing::OPENAI_URL.into(),
            ..Config::default()
        };
        let speech = config.key_service(Speech).unwrap();
        let text = config.key_service(Llm).unwrap();
        let old = ProcessingKey::new(speech.clone(), "first");
        vault.write(Speech.directory(), &old.encode()).unwrap();
        assert_eq!(services(Speech).len(), 1);
        assert!(
            vault
                .read(Speech.directory())
                .unwrap()
                .unwrap()
                .starts_with(DIRECTORY)
        );
        config.speech_url.push('/');
        assert!(config.key_service(Speech).unwrap() == speech);
        config.speech_url.push_str("other");
        let other = config.key_service(Speech).unwrap();
        config.provider = Provider::Anthropic;
        let provider = config.key_service(Llm).unwrap();
        for (service, words) in [(&other, "second"), (&text, "third"), (&provider, "fourth")] {
            vault
                .save(&ProcessingKey::new(service.clone(), words), None)
                .unwrap();
        }
        assert_eq!(services(Speech).len(), 2);
        assert_eq!(services(Llm).len(), 2);
        for (service, words) in [
            (&speech, "first"),
            (&other, "second"),
            (&text, "third"),
            (&provider, "fourth"),
        ] {
            assert_eq!(vault.load(service).unwrap().unwrap().secret.as_str(), words);
        }
        let replacement = ProcessingKey::new(speech.clone(), "fifth");
        assert!(vault.save(&replacement, None).is_err());
        let replaced = vault.save(&replacement, Some(old.stamp())).unwrap();
        assert!(vault.forget(&speech, old.stamp()).is_err());
        assert!(vault.save(&old, Some(old.stamp())).is_err());
        vault.forget(&speech, replaced).unwrap();
        assert!(vault.load(&speech).unwrap().is_none());
        assert_eq!(services(Speech).len(), 1);
        assert_eq!(services(Llm).len(), 2);
        assert!(vault.forget_unbound(unbound).is_err());
        vault.write(&account(&other), &old.encode()).unwrap();
        assert!(
            vault.load(&other).is_err(),
            "verify the actual owner on read"
        );
    }
}
