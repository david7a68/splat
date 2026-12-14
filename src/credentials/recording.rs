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
    pub(super) fn stamp(&self) -> Stamp {
        Stamp(Sha256::digest(self.encode().as_bytes()).into())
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

    fn directory(&self, slot: KeySlot) -> Result<Vec<KeyService>, String> {
        let Some(value) = self.read(slot.directory())? else {
            return Ok(Vec::new());
        };
        if let Some(names) = value.strip_prefix(DIRECTORY) {
            return serde_json::from_str::<Vec<KeyService>>(names)
                .ok()
                .filter(|services| services.iter().all(|s| s.slot == slot))
                .ok_or_else(|| "Splat could not read the saved service list.".to_owned());
        }
        // Convert a single bound key once. On interruption the original entry remains the
        // source until the new copy exists. Never infer ownership from the settings file.
        let old = ProcessingKey::decode(slot, &value)?;
        match self.load(&old.service)? {
            None => self.write(&account(&old.service), &old.encode())?,
            Some(key) if key.stamp() == old.stamp() => {}
            Some(_) => return Err(CHANGED.into()),
        }
        let names = vec![old.service];
        self.write_directory(slot, &names)?;
        Ok(names)
    }

    pub(crate) fn list(&self, slot: KeySlot) -> Result<Vec<(KeyService, Stamp)>, String> {
        let mut saved = Vec::new();
        for owner in self.directory(slot)? {
            if let Some(key) = self.load(&owner)? {
                saved.push((owner, key.stamp()));
            }
        }
        Ok(saved)
    }

    pub(crate) fn load(&self, owner: &KeyService) -> Result<Option<ProcessingKey>, String> {
        let Some(value) = self.read(&account(owner))? else {
            return Ok(None);
        };
        let key = ProcessingKey::decode(owner.slot, &value).map_err(|_| CHANGED.to_owned())?;
        if &key.service != owner {
            return Err(CHANGED.into());
        }
        Ok(Some(key))
    }

    pub(crate) fn save(
        &self,
        key: &ProcessingKey,
        expected: Option<Stamp>,
    ) -> Result<Stamp, String> {
        let owner = &key.service;
        let mut names = self.directory(owner.slot)?;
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
        let mut names = self.directory(owner.slot)?;
        if let Some(key) = self.load(owner)? {
            if key.stamp() != expected {
                return Err(CHANGED.into());
            }
            self.delete(&account(owner))?;
        }
        names.retain(|name| name != owner);
        self.write_directory(owner.slot, &names)
    }

    pub(crate) fn forget_unbound(&self, slot: KeySlot) -> Result<(), String> {
        if let Some(entry) = self.read(slot.directory())? {
            if entry.starts_with(DIRECTORY) || ProcessingKey::decode(slot, &entry).is_ok() {
                return Err(CHANGED.into());
            }
            self.delete(slot.directory())?;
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
        let mut config = Config {
            provider: Provider::OpenAiCompatible,
            llm_url: crate::processing::OPENAI_URL.into(),
            ..Config::default()
        };
        let speech = config.key_service(Speech).unwrap();
        let text = config.key_service(Llm).unwrap();
        let old = ProcessingKey::new(speech.clone(), "first");
        vault.write(Speech.directory(), &old.encode()).unwrap();
        assert_eq!(vault.list(Speech).unwrap().len(), 1);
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
        assert_eq!(vault.list(Speech).unwrap().len(), 2);
        assert_eq!(vault.list(Llm).unwrap().len(), 2);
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
        assert_eq!(vault.list(Speech).unwrap().len(), 1);
        assert_eq!(vault.list(Llm).unwrap().len(), 2);
        assert!(vault.forget_unbound(Speech).is_err());
        vault.write(&account(&other), &old.encode()).unwrap();
        assert!(
            vault.load(&other).is_err(),
            "verify the actual owner on read"
        );
        let vault = Keyring::default();
        vault.write(Speech.directory(), "unbound").unwrap();
        assert!(vault.list(Speech).is_err());
        vault.forget_unbound(Speech).unwrap();
        assert!(vault.list(Speech).unwrap().is_empty());
    }
}
