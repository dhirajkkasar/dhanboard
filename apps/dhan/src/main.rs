//! dhan: the Dhanboard command line.

// A command line answers on the terminal.
#![allow(clippy::print_stdout, clippy::print_stderr)]

use std::path::Path;
use std::process::ExitCode;

use clap::Parser;
use dhan::cli::{Cli, Command};
use dhan::{Client, Terminal, printable};
use dhan_store::{MigrateReport, StoreError, migrate_from_python};

/// Where the server listens unless `DHANBOARD_API` says otherwise.
const DEFAULT_API: &str = "http://localhost:8000";

fn main() -> ExitCode {
    let cli = Cli::parse();
    match &cli.command {
        Command::Migrate { python_db, new_db } => {
            return report(
                migrate_from_python(python_db, new_db),
                new_db,
                "migrate",
                "The Python database was only read; it is unchanged.",
            );
        }
        Command::Demo { new_db } => {
            return report(
                dhan_store::write_demo(new_db, dhan::today()),
                new_db,
                "demo",
                "Point DHANBOARD_DB at it to try the app on the made-up household.",
            );
        }
        _ => {}
    }
    let base = std::env::var("DHANBOARD_API").unwrap_or_else(|_| DEFAULT_API.to_owned());
    let api = Client::new(&base, std::env::var("API_TOKEN").ok());
    match dhan::run(cli.command, &api, &mut Terminal) {
        Ok(()) => ExitCode::SUCCESS,
        Err(stop) => {
            eprintln!("{}", printable(&stop.to_string()));
            ExitCode::FAILURE
        }
    }
}

/// A Python database copied into a new Dhanboard one: one table per line, what was read and
/// what it became.
fn report(
    copied: Result<MigrateReport, StoreError>,
    target: &Path,
    command: &str,
    closing: &str,
) -> ExitCode {
    match copied {
        Ok(report) => {
            println!("Copied into {}:", target.display());
            for (from, read, to, written) in &report.tables {
                let rows = if *read == 1 { "row" } else { "rows" };
                if from == to {
                    println!("  {from}: {read} {rows}");
                } else if read == written {
                    println!("  {from}: {read} {rows}, now in {to}");
                } else {
                    println!("  {from}: {read} {rows}, now part of {to}");
                }
            }
            for note in &report.notes {
                println!("Note: {note}");
            }
            println!("{closing}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("dhan {command}: {e}");
            ExitCode::FAILURE
        }
    }
}
