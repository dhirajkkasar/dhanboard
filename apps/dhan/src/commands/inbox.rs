//! `dhan inbox`: the statements mailbox, as the server reads it.

use std::collections::{BTreeMap, HashMap};

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::cli::Inbox;
use crate::client::{Client, Stop};
use crate::lookup;
use crate::show::pad;
use crate::term::Term;

#[derive(Debug, Deserialize)]
struct File {
    id: Option<i64>,
    filename: String,
    kind: Option<String>,
    member_id: Option<i64>,
    status: String,
    #[serde(default)]
    reasons: Vec<String>,
    #[serde(default)]
    added: i64,
    #[serde(default)]
    matched: i64,
}

#[derive(Debug, Deserialize)]
struct Checked {
    files: Vec<File>,
    ignored: usize,
    #[serde(default)]
    ignored_by: Vec<IgnoredBy>,
}

/// How many emails were ignored for one reason.
#[derive(Debug, Deserialize)]
struct IgnoredBy {
    reason: String,
    count: usize,
}

#[derive(Debug, Deserialize)]
struct Page {
    settings: Option<Saved>,
    settings_message: Option<String>,
    #[serde(default)]
    files: Vec<File>,
}

/// What is saved; never a secret, only whether it is set.
#[derive(Debug, Deserialize)]
struct Saved {
    address: Option<String>,
    app_password_set: bool,
    cams_password_set: bool,
    #[serde(default)]
    members_with_birth_date: Vec<i64>,
    #[serde(default)]
    member_addresses: BTreeMap<String, Vec<String>>,
}

pub(super) fn run(action: Inbox, api: &Client, term: &mut dyn Term) -> Result<(), Stop> {
    match action {
        Inbox::Setup => setup(api, term),
        Inbox::Test => test(api, term),
        Inbox::Identify => check(api, term, true),
        Inbox::Check { dry_run } => check(api, term, dry_run),
        Inbox::Waiting => {
            let names = names(api)?;
            let page: Page = api.get("/inbox", &[("status", "waiting")])?;
            for f in &page.files {
                print_file(term, f, &names, false);
            }
            term.say(&format!("{} file(s) waiting", page.files.len()));
            Ok(())
        }
        Inbox::Approve { file_id, pan } => {
            let member = pan
                .map(|p| lookup::member(api, term, &p, None))
                .transpose()?;
            settle(
                api,
                term,
                file_id,
                &json!({"action": "approve", "member_id": member}),
            )
        }
        Inbox::Dismiss { file_id } => settle(api, term, file_id, &json!({"action": "dismiss"})),
    }
}

fn names(api: &Client) -> Result<HashMap<i64, String>, Stop> {
    Ok(lookup::members(api)?
        .into_iter()
        .map(|m| (m.id, m.name))
        .collect())
}

fn settle(api: &Client, term: &mut dyn Term, id: i64, body: &Value) -> Result<(), Stop> {
    let f: File = api.post(&format!("/inbox/files/{id}"), &[], Some(body))?;
    term.say(&format!("{}: {}", f.filename, f.status));
    Ok(())
}

fn print_file(term: &mut dyn Term, f: &File, names: &HashMap<i64, String>, dry_run: bool) {
    let status = if dry_run && f.status == "saved" {
        "would save"
    } else {
        f.status.as_str()
    };
    let number = f.id.map_or_else(String::new, |i| format!("#{i} "));
    let who = f
        .member_id
        .and_then(|m| names.get(&m))
        .map_or("?", String::as_str);
    term.say(&format!(
        "{}  {}  {}  {number}{}  (new: {}, already there: {})",
        pad(status, 10),
        pad(f.kind.as_deref().unwrap_or("?"), 15),
        pad(who, 12),
        f.filename,
        f.added,
        f.matched
    ));
    for reason in &f.reasons {
        term.say(&format!("            - {reason}"));
    }
}

fn check(api: &Client, term: &mut dyn Term, dry_run: bool) -> Result<(), Stop> {
    let names = names(api)?;
    let result: Checked = api.post(
        "/inbox/check",
        &[("dry_run", if dry_run { "true" } else { "false" })],
        None,
    )?;
    for f in &result.files {
        print_file(term, f, &names, dry_run);
    }
    term.say(&format!(
        "{} other email(s) ignored.{}",
        result.ignored,
        if dry_run {
            " Dry run: nothing was saved."
        } else {
            ""
        }
    ));
    for by in &result.ignored_by {
        term.say(&format!("            {} {}", by.count, by.reason));
    }
    if !dry_run && result.files.iter().any(|f| f.status == "waiting") {
        term.say("Waiting files: dhan inbox approve <number>, or dhan inbox dismiss <number>");
    }
    Ok(())
}

fn test(api: &Client, term: &mut dyn Term) -> Result<(), Stop> {
    let r: Value = api.post("/inbox/test", &[], None)?;
    if r["ok"].as_bool() == Some(true) {
        term.say(&format!(
            "Connected. Messages not read yet: {}",
            r["unprocessed"].as_i64().unwrap_or(0)
        ));
    } else {
        term.say(&format!(
            "Not connected: {}",
            r["reason"].as_str().unwrap_or("no reason given")
        ));
    }
    Ok(())
}

/// Whether to offer the statements mailbox: none is set up yet, this machine can keep its
/// passwords, and they would go only to this computer or over https. Never forced: files can
/// always be imported by hand, and once a mailbox is set up, statements it covers come by email.
pub(super) fn worth_offering(api: &Client) -> bool {
    if !api.private_line() {
        return false;
    }
    match api.get::<Page>("/inbox", &[]) {
        Ok(Page {
            settings: Some(saved),
            ..
        }) => saved.address.as_deref().is_none_or(str::is_empty) || !saved.app_password_set,
        _ => false,
    }
}

/// Asks for the mailbox details; passwords are typed hidden and kept in the system's secret store by the
/// server, so they are sent only to this computer or over https.
pub(super) fn setup(api: &Client, term: &mut dyn Term) -> Result<(), Stop> {
    if !api.private_line() {
        return Err(Stop::say(
            "Passwords are only sent to this computer or over https. Check DHANBOARD_API.",
        ));
    }
    let page: Page = api.get("/inbox", &[])?;
    let saved = page.settings.ok_or_else(|| {
        Stop::say(
            page.settings_message
                .unwrap_or_else(|| "The mailbox settings cannot be read here.".into()),
        )
    })?;
    term.say("Press Enter to keep a saved value or skip.");
    term.say("");
    let keep = |set: bool| if set { " [saved]" } else { "" };
    // Answers may be piped in, as Python's input() read them; the end of input skips the rest.
    let ask = |term: &mut dyn Term, prompt: &str| -> Result<String, Stop> {
        Ok(term.ask(prompt).unwrap_or_default().trim().to_owned())
    };
    let mut body = Map::new();
    let address = ask(
        term,
        &format!(
            "Gmail address that receives the statements{}: ",
            keep(saved.address.is_some())
        ),
    )?;
    if !address.is_empty() {
        body.insert("address".into(), json!(address));
    }
    for (key, prompt, set) in [
        (
            "app_password",
            "App password for it, 16 letters",
            saved.app_password_set,
        ),
        (
            "cams_password",
            "Password you choose on the CAMS form",
            saved.cams_password_set,
        ),
    ] {
        let typed = term
            .secret(&format!("{prompt}{}: ", keep(set)))
            .unwrap_or_default();
        if !typed.trim().is_empty() {
            body.insert(key.into(), json!(typed.trim()));
        }
    }
    let mut births = Map::new();
    let mut addresses = Map::new();
    for m in lookup::members(api)? {
        let typed = ask(
            term,
            &format!(
                "Birth date of {}, DD-MM-YYYY{}: ",
                m.name,
                keep(saved.members_with_birth_date.contains(&m.id))
            ),
        )?;
        if !typed.is_empty() {
            births.insert(m.id.to_string(), json!(birth_date(&typed)?));
        }
        let known = saved
            .member_addresses
            .get(&m.id.to_string())
            .map_or_else(String::new, |a| a.join(", "));
        let shown = if known.is_empty() {
            String::new()
        } else {
            format!(" [{known}]")
        };
        let typed = ask(
            term,
            &format!(
                "Email addresses {} forwards statements from, separated by commas{shown}: ",
                m.name
            ),
        )?;
        let list: Vec<&str> = typed
            .split(',')
            .map(str::trim)
            .filter(|a| !a.is_empty())
            .collect();
        if !list.is_empty() {
            addresses.insert(m.id.to_string(), json!(list));
        }
    }
    if !births.is_empty() {
        body.insert("birth_dates".into(), Value::Object(births));
    }
    if !addresses.is_empty() {
        body.insert("member_addresses".into(), Value::Object(addresses));
    }
    if !body.is_empty() {
        api.put::<Value>("/inbox/settings", &Value::Object(body))?;
        term.say("Saved.");
    }
    test(api, term)
}

/// `DD-MM-YYYY` as typed, as the API's `YYYY-MM-DD`.
fn birth_date(typed: &str) -> Result<String, Stop> {
    dhan_pytext::strptime(typed, "%d-%m-%Y")
        .map(|t| format!("{:04}-{:02}-{:02}", t.year, t.month, t.day))
        .map_err(|_| Stop::say("Birth dates must look like 31-12-1980."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn birth_dates_are_typed_day_first() {
        assert_eq!(birth_date("05-03-1981").unwrap(), "1981-03-05");
        assert!(birth_date("1981-03-05").is_err());
        assert!(birth_date("31-02-1981").is_err());
    }
}
