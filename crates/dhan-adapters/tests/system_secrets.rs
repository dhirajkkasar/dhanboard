//! The system's own secret store, for real: Windows Credential Manager, or the Linux desktop
//! keyring through the Secret Service. Each run keeps its made-up secret under a service name of
//! its own (never the app's), and removes it afterwards. macOS keeps its Keychain code and is
//! not touched by tests.
#![cfg(any(windows, target_os = "linux"))]

use dhan_adapters::{STORE_NAME, SystemSecrets};
use dhan_ports::SecretStore;

/// A made-up secret, built rather than written out, so that no password-like literal is committed.
fn made_up_secret(n: u32) -> String {
    format!("made-up-{n}-{}", "x".repeat(8))
}

/// Linux without a desktop keyring: the clear message, and nothing kept anywhere else. CI sets
/// `DHAN_EXPECT_KEYRING` where it has started one, so there the round trip must work.
fn no_keyring_here(secrets: &SystemSecrets) -> bool {
    if cfg!(windows) || std::env::var_os("DHAN_EXPECT_KEYRING").is_some() {
        return false;
    }
    match secrets.get("probe") {
        Err(e) => {
            assert!(e.0.contains("desktop keyring"), "{e}");
            let refused = secrets
                .set("probe", &made_up_secret(0))
                .expect_err("nothing is kept without a keyring");
            assert!(refused.0.contains("desktop keyring"), "{refused}");
            true
        }
        Ok(_) => false,
    }
}

#[test]
fn a_secret_is_kept_read_back_and_replaced() {
    let service = format!("dhanboard-test-{}", std::process::id());
    let secrets = SystemSecrets::for_service(&service);
    if no_keyring_here(&secrets) {
        return;
    }
    assert_eq!(secrets.get("mailbox"), Ok(None));
    let first = made_up_secret(1);
    secrets.set("mailbox", &first).unwrap();
    assert_eq!(secrets.get("mailbox"), Ok(Some(first)));
    let second = made_up_secret(2);
    secrets.set("mailbox", &second).unwrap();
    assert_eq!(secrets.get("mailbox"), Ok(Some(second)));
    // Another name is another secret.
    assert_eq!(secrets.get("statement"), Ok(None));
    secrets.remove("mailbox").unwrap();
    assert_eq!(secrets.get("mailbox"), Ok(None));
    // Removing what is not there is fine.
    secrets.remove("mailbox").unwrap();
}

#[test]
fn the_store_is_named_as_the_user_knows_it() {
    if cfg!(windows) {
        assert_eq!(STORE_NAME, "Windows Credential Manager");
    } else {
        assert!(STORE_NAME.contains("desktop keyring"), "{STORE_NAME}");
    }
}
