//! dhan: the Dhanboard command line.
//!
//! Every command but `migrate` asks the running server, as the Python app's command line
//! did: the server reads the files, checks the entry rules and keeps the data, and the web
//! app hears of each change. `migrate` works on database files alone.

pub mod cli;
mod client;
mod commands;
mod lookup;
mod show;
mod term;

pub use client::{Client, FilePart, Stop};
pub use commands::{run, today};
pub use term::{Term, Terminal, printable};
