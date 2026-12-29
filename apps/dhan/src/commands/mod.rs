//! What each command does: the calls to the server and the lines it prints.

mod add;
mod backup;
mod goals;
mod imports;
mod inbox;
mod itr;
mod market;
mod quick_start;

use std::path::Path;

use crate::cli::Command;
use crate::client::{Client, Stop};
use crate::lookup;
use crate::term::Term;

/// Runs a command that asks the server (everything but `migrate`).
pub fn run(command: Command, api: &Client, term: &mut dyn Term) -> Result<(), Stop> {
    match command {
        Command::Import(source) => imports::run(source, api, term),
        Command::Add(kind) => add::run(kind, api, term),
        Command::AddMember { pan, member_name } => {
            let pan = lookup::pan(&pan)?;
            let m = lookup::add_member(api, &pan, &member_name)?;
            term.say(&format!(
                "  → created member: {} (id={}, PAN={})",
                m.name, m.id, m.pan
            ));
            Ok(())
        }
        Command::List(crate::cli::List::Assets) => market::list_assets(api, term),
        Command::Update(u) => goals::update(u, api, term),
        Command::Remove(r) => goals::remove(r, api, term),
        Command::Delete(d) => goals::delete(d, api, term),
        Command::QuickStart => quick_start::run(api, term),
        Command::RefreshPrices => market::refresh_prices(api, term),
        Command::Snapshot => market::snapshot(api, term),
        Command::Backup {
            folder,
            sign_in_again,
        } => backup::run(api, term, folder.as_deref(), sign_in_again),
        Command::FetchCorpActions { asset_id } => market::corp_actions(api, term, asset_id),
        Command::Inbox(i) => inbox::run(i, api, term),
        Command::Itr(i) => itr::run(i, api, term),
        Command::Migrate { .. } | Command::Demo { .. } => Err(Stop::say(
            "This command works on database files, not the server.",
        )),
    }
}

/// An answer to a question that changes what is saved; refused where no one can answer.
fn ask(term: &mut dyn Term, prompt: &str) -> Result<String, Stop> {
    if !term.interactive() {
        return Err(Stop::say(
            "Nothing was saved: this needs your confirmation, and there is no terminal to ask in.",
        ));
    }
    term.ask(prompt)
        .map(|a| a.trim().to_owned())
        .ok_or_else(|| Stop::say("\nNothing was saved."))
}

/// The risks of typing something in that were shown and accepted in this command. Each
/// change goes first without consent; when the server holds it back, its reason is shown and
/// `YES` asked for, once per reason: the steps of one command that share a reason are not
/// asked about twice, and a new reason is always shown.
#[derive(Debug, Default)]
struct Consent {
    accepted: Vec<String>,
    /// Whether an earlier step of the command was saved.
    saved: bool,
}

impl Consent {
    fn send<T>(
        &mut self,
        term: &mut dyn Term,
        send: impl Fn(bool) -> Result<T, Stop>,
    ) -> Result<T, Stop> {
        let first = send(false);
        let reason = match &first {
            Err(stop) => stop.needs_confirmation().map(str::to_owned),
            Ok(_) => None,
        };
        let Some(reason) = reason else {
            self.saved |= first.is_ok();
            return first;
        };
        if !self.accepted.contains(&reason) {
            term.say(&format!("  ! {reason}"));
            if ask(term, "Type YES to save it anyway: ")? != "YES" {
                return Err(Stop::say(if self.saved {
                    "Stopped here: what this command saved before this step stays."
                } else {
                    "Nothing was saved."
                }));
            }
            self.accepted.push(reason);
        }
        let done = send(true);
        self.saved |= done.is_ok();
        done
    }
}

/// `confirm=true` when the risk was accepted.
fn confirmed(yes: bool) -> Vec<(&'static str, &'static str)> {
    if yes {
        vec![("confirm", "true")]
    } else {
        Vec::new()
    }
}

/// A file that exists, is not empty and, where `kinds` names some, has one of their endings.
fn read_file(path: &Path, kinds: &[&str]) -> Result<Vec<u8>, Stop> {
    let shown = path.display();
    if !path.is_file() {
        return Err(Stop::say(format!("File not found: {shown}")));
    }
    let bytes =
        std::fs::read(path).map_err(|e| Stop::say(format!("Cannot read file {shown}: {e}")))?;
    if bytes.is_empty() {
        return Err(Stop::say(format!("File is empty: {shown}")));
    }
    if !kinds.is_empty() {
        let ext = extension(path);
        if !kinds.contains(&ext.as_str()) {
            let shown_ext = if ext.is_empty() { "(none)" } else { &ext };
            return Err(Stop::say(format!(
                "Unexpected file extension '{shown_ext}' for {shown}. Expected one of: {}",
                kinds.join(", ")
            )));
        }
    }
    Ok(bytes)
}

/// `.csv`, `.pdf`: the file's ending, lower case; empty when it has none.
fn extension(path: &Path) -> String {
    path.extension().map_or_else(String::new, |e| {
        format!(".{}", e.to_string_lossy().to_lowercase())
    })
}

/// The file's own name, for the form.
fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| "file".into(), |n| n.to_string_lossy().into_owned())
}

/// Today in India, the app's day.
pub fn today() -> jiff::civil::Date {
    jiff::Timestamp::now()
        .to_zoned_datetime(dhan_domain::india())
        .date()
}
