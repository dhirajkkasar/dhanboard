//! dhan: the Dhanboard command line.

// A command line answers on the terminal.
#![allow(clippy::print_stdout, clippy::print_stderr)]

use std::path::Path;
use std::process::ExitCode;

use clap::Parser;
use dhan::cli::{Cli, Command};
use dhan::{Client, Terminal, printable};
use dhan_store::{migrate_from_python, renew_demo};

/// Where the server listens unless `DHANBOARD_API` says otherwise.
const DEFAULT_API: &str = "http://localhost:8000";

fn main() -> ExitCode {
    let cli = Cli::parse();
    match &cli.command {
        Command::Migrate { python_db, new_db } => {
            return copy_in(
                python_db,
                new_db,
                "migrate",
                "The Python database was only read; it is unchanged.",
            );
        }
        Command::Demo { new_db } => return demo(new_db),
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

/// The made-up household the Python app's demo seed wrote, as its database.
const DEMO: &[u8] = include_bytes!("../../../tools/parity/reference/store/demo.sqlite");

/// `dhan demo`: the demo household, copied as `migrate` copies a Python database. The built-in
/// file is written into a new folder of this user's alone, which is removed afterwards. The
/// copy then gets a net worth history that ends today.
fn demo(target: &Path) -> ExitCode {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let folder = std::env::temp_dir().join(format!("dhan-demo-{}-{stamp}", std::process::id()));
    #[cfg_attr(not(unix), expect(unused_mut, reason = "only Unix sets the mode"))]
    let mut maker = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut maker, 0o700);
    if let Err(e) = maker.create(&folder) {
        eprintln!("dhan demo: {e}");
        return ExitCode::FAILURE;
    }
    let source = folder.join("demo.sqlite");
    let code = match std::fs::write(&source, DEMO) {
        Ok(()) => {
            let copied = copy_in(
                &source,
                target,
                "demo",
                "Point DHANBOARD_DB at it to try the app on the made-up household.",
            );
            if copied == ExitCode::SUCCESS
                && let Err(e) = renew_demo(target, dhan::today())
            {
                eprintln!("dhan demo: the history could not be brought up to date: {e}");
                ExitCode::FAILURE
            } else {
                copied
            }
        }
        Err(e) => {
            eprintln!("dhan demo: {e}");
            ExitCode::FAILURE
        }
    };
    let _ = std::fs::remove_dir_all(&folder);
    code
}

/// A Python database copied into a new Dhanboard one: one table per line, what was read and
/// what it became.
fn copy_in(source: &Path, target: &Path, command: &str, closing: &str) -> ExitCode {
    match migrate_from_python(source, target) {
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
