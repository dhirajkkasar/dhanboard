//! dhan: the Dhanboard command line.

// A command line answers on the terminal.
#![allow(clippy::print_stdout, clippy::print_stderr)]

use std::path::Path;
use std::process::ExitCode;

use dhan_store::migrate_from_python;

const USAGE: &str = "\
usage: dhan <command>

commands:
  migrate <python-db> <new-db>   copy the Python app's database into a new Dhanboard database
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["migrate", source, target] => migrate(Path::new(source), Path::new(target)),
        ["help" | "--help" | "-h"] => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        _ => {
            eprint!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// `dhan migrate`: one table per line, what was read and what it became.
fn migrate(source: &Path, target: &Path) -> ExitCode {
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
            println!("The Python database was only read; it is unchanged.");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("dhan migrate: {e}");
            ExitCode::FAILURE
        }
    }
}
