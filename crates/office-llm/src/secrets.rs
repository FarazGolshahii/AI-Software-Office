//! Provider keys live in the OS keychain (macOS Keychain, Windows Credential Manager) via
//! `keyring`; the database stores only a `key_ref` (security spec §4).

use std::collections::HashMap;
use std::sync::Mutex;

/// Keychain service name for every entry.
pub const SERVICE: &str = "virtual-ai-office";

/// Where provider keys are kept.
pub trait SecretStore: Send + Sync {
    fn get(&self, key_ref: &str) -> Result<Option<String>, String>;
    fn set(&self, key_ref: &str, secret: &str) -> Result<(), String>;
    fn delete(&self, key_ref: &str) -> Result<(), String>;
}

/// The OS keychain.
#[derive(Debug, Clone)]
pub struct KeyringStore {
    service: String,
}

impl KeyringStore {
    pub fn new() -> Self {
        Self {
            service: SERVICE.to_owned(),
        }
    }

    /// A separate service name (tests, a second office home).
    pub fn with_service(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }
}

impl Default for KeyringStore {
    fn default() -> Self {
        Self::new()
    }
}

impl SecretStore for KeyringStore {
    fn get(&self, key_ref: &str) -> Result<Option<String>, String> {
        let entry = keyring::Entry::new(&self.service, key_ref).map_err(|e| e.to_string())?;
        match entry.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn set(&self, key_ref: &str, secret: &str) -> Result<(), String> {
        let entry = keyring::Entry::new(&self.service, key_ref).map_err(|e| e.to_string())?;
        entry.set_password(secret).map_err(|e| e.to_string())
    }

    fn delete(&self, key_ref: &str) -> Result<(), String> {
        let entry = keyring::Entry::new(&self.service, key_ref).map_err(|e| e.to_string())?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

/// In-memory store for tests and mock runs; never touches the keychain.
#[derive(Debug, Default)]
pub struct MemoryStore {
    entries: Mutex<HashMap<String, String>>,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl SecretStore for MemoryStore {
    fn get(&self, key_ref: &str) -> Result<Option<String>, String> {
        Ok(self
            .entries
            .lock()
            .map_err(|e| e.to_string())?
            .get(key_ref)
            .cloned())
    }

    fn set(&self, key_ref: &str, secret: &str) -> Result<(), String> {
        self.entries
            .lock()
            .map_err(|e| e.to_string())?
            .insert(key_ref.to_owned(), secret.to_owned());
        Ok(())
    }

    fn delete(&self, key_ref: &str) -> Result<(), String> {
        self.entries
            .lock()
            .map_err(|e| e.to_string())?
            .remove(key_ref);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_round_trip() {
        let s = MemoryStore::new();
        assert_eq!(s.get("openrouter_default").unwrap(), None);
        s.set("openrouter_default", "sk-or-1").unwrap();
        assert_eq!(
            s.get("openrouter_default").unwrap().as_deref(),
            Some("sk-or-1")
        );
        s.delete("openrouter_default").unwrap();
        assert_eq!(s.get("openrouter_default").unwrap(), None);
    }
}
