//! `dhan backup`: a copy of the database, made by the server, to the folder `BACKUP_DIR` names
//! or to Google Drive. For Google Drive, the first time, the person signs in to Google in a
//! browser on this computer; the server keeps the sign-in in the system's secret store, and its schedule
//! makes copies by itself from then on.

use std::time::{Duration, Instant};

use serde_json::Value;

use crate::client::{Client, Stop};
use crate::term::Term;

/// The only place a sign-in address may lead: a server that is not ours cannot send the
/// browser to a look-alike.
const GOOGLE_SIGN_IN: &str = "https://accounts.google.com/";
/// How long the sign-in in the browser is waited for.
const WAIT: Duration = Duration::from_secs(300);
const EVERY: Duration = Duration::from_secs(2);

pub(super) fn run(
    api: &Client,
    term: &mut dyn Term,
    folder: Option<&str>,
    again: bool,
) -> Result<(), Stop> {
    if again {
        if !term.interactive() {
            return Err(Stop::say(
                "Signing in again needs you at the keyboard: run dhan backup --sign-in-again in a terminal.",
            ));
        }
        sign_in(api, term, true)?;
    }
    let query: Vec<(&str, &str)> = folder.iter().map(|f| ("folder", *f)).collect();
    let copy = match api.post::<Value>("/backup", &query, None) {
        Err(Stop::Api { code, .. }) if code == "SIGN_IN_NEEDED" && !again => {
            sign_in(api, term, false)?;
            api.post::<Value>("/backup", &query, None)?
        }
        other => other?,
    };
    let text = |key: &str| copy[key].as_str().unwrap_or("?").to_owned();
    if copy["place"] == "folder" {
        term.say(&format!("  → Saved {} in {}", text("name"), text("folder")));
        return Ok(());
    }
    term.say(&format!(
        "  → Uploaded {} to {}",
        text("name"),
        text("folder")
    ));
    term.say(&format!("  → Done. File ID: {}", text("file_id")));
    Ok(())
}

/// The sign-in: the server gives Google's address, the person signs in there, and Google
/// sends the browser back to the server, which keeps the sign-in.
fn sign_in(api: &Client, term: &mut dyn Term, again: bool) -> Result<(), Stop> {
    let query: &[(&str, &str)] = if again { &[("again", "true")] } else { &[] };
    let started: Value = api.post("/backup/sign-in", query, None)?;
    let url = started["url"]
        .as_str()
        .filter(|u| u.starts_with(GOOGLE_SIGN_IN))
        .ok_or_else(|| Stop::say("The server gave no Google sign-in address."))?
        .to_owned();
    term.say(
        "Google Drive needs you to sign in once. Open this address in a browser on this computer:",
    );
    term.say(&format!("  {url}"));
    if term.open(&url) {
        term.say("  (opened in your browser)");
    }
    if again {
        // A sign-in is already kept, so the status cannot tell when this one ends.
        term.ask("Press Enter once the browser says you are signed in: ");
        return signed_in_as(api, term);
    }
    term.say("Waiting for the sign-in...");
    let until = Instant::now() + WAIT;
    loop {
        let status: Value = api.get("/backup", &[])?;
        if status["signed_in"].as_bool() == Some(true) {
            return signed_in_as(api, term);
        }
        if Instant::now() >= until {
            return Err(Stop::say(
                "No sign-in came within 5 minutes. Run dhan backup again to try once more.",
            ));
        }
        std::thread::sleep(EVERY);
    }
}

/// Says which Google account the copies go to, so a sign-in to the wrong one is noticed.
fn signed_in_as(api: &Client, term: &mut dyn Term) -> Result<(), Stop> {
    let status: Value = api.get("/backup", &[])?;
    match status["account"].as_str() {
        Some(account) => term.say(&format!("  → Signed in as {account}.")),
        None => term.say("  → Signed in."),
    }
    Ok(())
}
