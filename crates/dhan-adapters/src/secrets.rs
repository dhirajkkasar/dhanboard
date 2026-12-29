//! Where the mailbox password, the statement passwords and the Google Drive sign-in live: the
//! system's own secret store, one item per secret, under the service name the Python app used,
//! so that its secrets are found. On macOS the login Keychain, on Windows Credential Manager,
//! on Linux the desktop keyring through the Secret Service (GNOME Keyring, `KWallet`, `KeePassXC`).
//! Never the database, a settings file or the logs; where there is no store, every use says
//! so, and nothing falls back to a file.

use dhan_ports::{SecretError, SecretStore};

/// The service name the secrets are kept under.
pub const SERVICE: &str = "fintrack-inbox";

/// The secret store of this system, as its users know it.
pub const STORE_NAME: &str = if cfg!(target_os = "macos") {
    "the macOS Keychain"
} else if cfg!(windows) {
    "Windows Credential Manager"
} else if cfg!(target_os = "linux") {
    "the desktop keyring (Secret Service)"
} else {
    "a system secret store"
};

/// The system's secret store.
#[derive(Clone, Debug)]
pub struct SystemSecrets {
    service: String,
}

impl Default for SystemSecrets {
    fn default() -> Self {
        SystemSecrets::for_service(SERVICE)
    }
}

impl SystemSecrets {
    /// The app's own secrets, under [`SERVICE`].
    #[must_use]
    pub fn new() -> Self {
        SystemSecrets::default()
    }

    /// Secrets under another service name: tests use one of their own.
    #[must_use]
    pub fn for_service(service: &str) -> Self {
        SystemSecrets {
            service: service.to_owned(),
        }
    }

    /// Removes a secret; one that is not there is fine.
    ///
    /// # Errors
    /// When the store cannot be used.
    pub fn remove(&self, name: &str) -> Result<(), SecretError> {
        system::remove(&self.service, name)
    }
}

impl SecretStore for SystemSecrets {
    fn get(&self, name: &str) -> Result<Option<String>, SecretError> {
        system::get(&self.service, name)
    }

    fn set(&self, name: &str, value: &str) -> Result<(), SecretError> {
        system::set(&self.service, name, value)
    }
}

#[cfg(target_os = "macos")]
mod system {
    use security_framework::passwords::{
        delete_generic_password, get_generic_password, set_generic_password,
    };

    use super::SecretError;

    /// `errSecItemNotFound`: no secret by that name yet.
    const NOT_FOUND: i32 = -25300;

    /// What went wrong, and what to do about it. The code names a kind of failure, never a
    /// secret, so it is logged.
    fn failed(code: i32) -> SecretError {
        tracing::warn!(code, "the Keychain could not be used");
        SecretError(why(code).into())
    }

    const fn why(code: i32) -> &'static str {
        match code {
            // errSecNoSuchKeychain, errSecInvalidKeychain, errSecNoDefaultKeychain
            -25294 | -25295 | -25307 => {
                "This macOS account has no login Keychain, so passwords cannot be kept or read. If macOS offers \
                 to reset the Keychain, choose Cancel. Start Dhanboard from your own account, not \
                 with sudo or as another user, and try again."
            }
            // errSecInteractionNotAllowed: locked, with nobody to ask.
            -25308 => {
                "The Keychain is locked, so nothing was saved or read. Sign in to this Mac, or \
                 unlock the login Keychain in Keychain Access, and try again."
            }
            // errSecUserCanceled, errSecAuthFailed
            -128 | -25293 => {
                "macOS was not allowed to give Dhanboard its passwords. Try again, enter your Mac \
                 login password when macOS asks, and choose Always Allow."
            }
            _ => {
                "The Keychain could not be used. Unlock the login Keychain in Keychain Access, \
                 and try again. If macOS asks, choose Always Allow."
            }
        }
    }

    /// The code of a secret that is not text, which this app never saves.
    const NOT_TEXT: i32 = 0;

    pub(super) fn get(service: &str, name: &str) -> Result<Option<String>, SecretError> {
        match get_generic_password(service, name) {
            Ok(bytes) => String::from_utf8(bytes)
                .map(Some)
                .map_err(|_| failed(NOT_TEXT)),
            Err(e) if e.code() == NOT_FOUND => Ok(None),
            Err(e) => Err(failed(e.code())),
        }
    }

    pub(super) fn set(service: &str, name: &str, value: &str) -> Result<(), SecretError> {
        set_generic_password(service, name, value.as_bytes()).map_err(|e| failed(e.code()))
    }

    pub(super) fn remove(service: &str, name: &str) -> Result<(), SecretError> {
        match delete_generic_password(service, name) {
            Err(e) if e.code() != NOT_FOUND => Err(failed(e.code())),
            _ => Ok(()),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::why;

        #[test]
        fn each_failure_says_what_to_do() {
            assert!(why(-25307).contains("choose Cancel"));
            assert!(why(-25308).contains("locked"));
            assert!(why(-128).contains("Always Allow"));
            assert!(why(-1).contains("Keychain Access"));
        }
    }
}

/// Windows and Linux reach their stores through the keyring crates; only the store and the
/// messages differ.
#[cfg(any(windows, target_os = "linux"))]
mod system {
    use std::collections::HashMap;

    use keyring_core::api::CredentialStoreApi;
    use keyring_core::{Entry, Error};

    use super::SecretError;

    #[cfg(windows)]
    fn entry(service: &str, name: &str) -> Result<Entry, SecretError> {
        // Kept on this computer only: a domain profile would otherwise carry it elsewhere.
        let modifiers = HashMap::from([("persistence", "Local")]);
        windows_native_keyring_store::Store::new()
            .and_then(|store| store.build(service, name, Some(&modifiers)))
            .map_err(|e| unusable(&e))
    }

    #[cfg(target_os = "linux")]
    fn entry(service: &str, name: &str) -> Result<Entry, SecretError> {
        zbus_secret_service_keyring_store::Store::new()
            .and_then(|store| store.build(service, name, None::<&HashMap<&str, &str>>))
            .map_err(|e| unusable(&e))
    }

    /// Why the store cannot be used, in words safe to show. The platform's own error is logged
    /// by its kind only: it is about the store, never a secret, but its text is not ours.
    fn unusable(e: &Error) -> SecretError {
        tracing::warn!(kind = kind(e), "the secret store could not be used");
        let locked = matches!(e, Error::NoStorageAccess(_));
        SecretError(
            if cfg!(windows) {
                "Windows Credential Manager could not be used. Sign in to Windows as yourself \
                 (not as another user or a service), then try again."
            } else if locked {
                "The desktop keyring is locked. Unlock it (sign in to the desktop, or open \
                 Passwords and Keys) and try again."
            } else {
                "Passwords are kept in the desktop keyring (the Secret Service, such as GNOME \
                 Keyring or KWallet), which this computer lacks or cannot reach. Start one, then \
                 try again; Dhanboard never keeps them in a file instead."
            }
            .into(),
        )
    }

    fn kind(e: &Error) -> &'static str {
        match e {
            Error::PlatformFailure(_) => "platform failure",
            Error::NoStorageAccess(_) => "no storage access",
            Error::NoEntry => "no entry",
            Error::BadEncoding(_) => "bad encoding",
            Error::BadDataFormat(..) => "bad data format",
            Error::BadStoreFormat(_) => "bad store format",
            Error::TooLong(..) => "too long",
            Error::Invalid(..) => "invalid",
            Error::Ambiguous(_) => "ambiguous",
            _ => "other",
        }
    }

    pub(super) fn get(service: &str, name: &str) -> Result<Option<String>, SecretError> {
        match entry(service, name)?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(Error::NoEntry) => Ok(None),
            Err(e) => Err(unusable(&e)),
        }
    }

    pub(super) fn set(service: &str, name: &str, value: &str) -> Result<(), SecretError> {
        entry(service, name)?
            .set_password(value)
            .map_err(|e| unusable(&e))
    }

    pub(super) fn remove(service: &str, name: &str) -> Result<(), SecretError> {
        match entry(service, name)?.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(e) => Err(unusable(&e)),
        }
    }
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
mod system {
    use super::{STORE_NAME, SecretError};

    fn missing() -> SecretError {
        SecretError(format!(
            "Passwords need {STORE_NAME}, which this system lacks."
        ))
    }

    pub(super) fn get(_service: &str, _name: &str) -> Result<Option<String>, SecretError> {
        Err(missing())
    }

    pub(super) fn set(_service: &str, _name: &str, _value: &str) -> Result<(), SecretError> {
        Err(missing())
    }

    pub(super) fn remove(_service: &str, _name: &str) -> Result<(), SecretError> {
        Err(missing())
    }
}
