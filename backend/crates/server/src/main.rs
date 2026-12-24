//! The server binary: reads the settings, assembles the providers and starts.
//!
//! `composition` is the only module that may name concrete adapters.

mod composition;
mod config;
mod startup;

use std::process::ExitCode;

// Approved dependencies (ARCHITECTURE §16), linked now so the graph is compiled and checked.
// Replace each line with real imports when the crate gains code.
use api as _;
use simulator as _;

fn main() -> ExitCode {
    match startup::prepare(|name| std::env::var_os(name)) {
        Ok(summary) => {
            println!("{summary}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
