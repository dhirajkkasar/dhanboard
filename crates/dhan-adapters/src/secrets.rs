//! Where the mailbox password and the statement passwords live: the macOS login Keychain,
//! one item per secret, under the service name the Python app used, so that its secrets
//! are found. Never the database, a settings file or the logs.

use dhan_ports::{SecretError, SecretStore};

/// The Keychain service name the secrets are kept under.
pub const SERVICE: &str = "fintrack-inbox";

/// The macOS login Keychain. Elsewhere every use answers that it is missing.
#[derive(Clone, Copy, Debug, Default)]
pub struct KeychainSecrets;

#[cfg(target_os = "macos")]
mod mac {
    use security_framework::passwords::{get_generic_password, set_generic_password};

    use super::{SERVICE, SecretError};

    /// `errSecItemNotFound`: no secret by that name yet.
    const NOT_FOUND: i32 = -25300;

    fn refused() -> SecretError {
        SecretError("The Keychain refused access. Unlock it, choose Allow, and try again.".into())
    }

    pub(super) fn get(name: &str) -> Result<Option<String>, SecretError> {
        match get_generic_password(SERVICE, name) {
            Ok(bytes) => String::from_utf8(bytes).map(Some).map_err(|_| refused()),
            Err(e) if e.code() == NOT_FOUND => Ok(None),
            Err(_) => Err(refused()),
        }
    }

    pub(super) fn set(name: &str, value: &str) -> Result<(), SecretError> {
        set_generic_password(SERVICE, name, value.as_bytes()).map_err(|_| refused())
    }
}

#[cfg(not(target_os = "macos"))]
mod mac {
    use super::SecretError;

    fn missing() -> SecretError {
        SecretError(
            "The statements inbox needs the macOS Keychain, which this machine lacks.".into(),
        )
    }

    pub(super) fn get(_name: &str) -> Result<Option<String>, SecretError> {
        Err(missing())
    }

    pub(super) fn set(_name: &str, _value: &str) -> Result<(), SecretError> {
        Err(missing())
    }
}

impl SecretStore for KeychainSecrets {
    fn get(&self, name: &str) -> Result<Option<String>, SecretError> {
        mac::get(name)
    }

    fn set(&self, name: &str, value: &str) -> Result<(), SecretError> {
        mac::set(name, value)
    }
}
