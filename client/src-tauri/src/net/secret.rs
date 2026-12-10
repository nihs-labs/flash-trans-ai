//! Proxy password in the OS secret store (SPEC-027 AC-027-57), kept in the OS keyring:
//! service `io.github.nihs-labs.flashtransai.proxy`, user `proxy.password`. It never goes to
//! the settings file or the log.

use std::sync::{Arc, Mutex};

pub const KEYRING_SERVICE: &str = "io.github.nihs-labs.flashtransai.proxy";
pub const KEYRING_USER: &str = "proxy.password";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("secret store unavailable")]
pub struct PasswordStoreError;

pub trait PasswordStore: Send + Sync {
    fn get(&self) -> Result<Option<String>, PasswordStoreError>;
    /// `None` deletes the entry.
    fn set(&self, password: Option<&str>) -> Result<(), PasswordStoreError>;
}

/// In memory, for tests.
#[derive(Default, Clone)]
pub struct MemoryPasswordStore(Arc<Mutex<Option<String>>>);

impl MemoryPasswordStore {
    pub fn raw(&self) -> Option<String> {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
}

impl PasswordStore for MemoryPasswordStore {
    fn get(&self) -> Result<Option<String>, PasswordStoreError> {
        Ok(self.raw())
    }

    fn set(&self, password: Option<&str>) -> Result<(), PasswordStoreError> {
        *self.0.lock().unwrap_or_else(|p| p.into_inner()) = password.map(str::to_string);
        Ok(())
    }
}

pub struct KeyringPasswordStore;

impl KeyringPasswordStore {
    fn entry() -> Result<keyring::Entry, PasswordStoreError> {
        keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER).map_err(|_| PasswordStoreError)
    }
}

impl PasswordStore for KeyringPasswordStore {
    fn get(&self) -> Result<Option<String>, PasswordStoreError> {
        match Self::entry()?.get_password() {
            Ok(p) => Ok(Some(p)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err(PasswordStoreError),
        }
    }

    fn set(&self, password: Option<&str>) -> Result<(), PasswordStoreError> {
        let entry = Self::entry()?;
        match password {
            Some(p) => entry.set_password(p).map_err(|_| PasswordStoreError),
            None => match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(_) => Err(PasswordStoreError),
            },
        }
    }
}
