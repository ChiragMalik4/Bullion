//! Starts the real programs with settings that they refuse. None of this needs a database;
//! what does is in `postgres`.
#![allow(clippy::unwrap_used, reason = "test code")]

mod common;

use std::fs;
use std::path::Path;

use common::{OTHERS, PROVIDERS, migrate, refusal};

#[test]
fn an_unknown_provider_stops_the_start() {
    for setting in PROVIDERS {
        for unknown in ["vendorx", "fake", "fake-execution", "memory", "PAPER", ""] {
            let message = refusal(&[(setting, unknown)]);
            assert!(message.contains(&format!("- {setting}: ")), "{message}");
            assert!(message.contains("Accepted: "), "{message}");
            assert_eq!(message.matches("\n  - ").count(), 1, "{message}");
        }
    }
}

#[test]
fn an_invalid_server_setting_stops_the_start() {
    for setting in OTHERS {
        for wrong in ["nonsense", ""] {
            let message = refusal(&[(setting, wrong)]);
            assert!(message.contains(&format!("- {setting}: ")), "{message}");
        }
    }
}

#[test]
fn every_wrong_setting_is_reported_without_its_value() {
    let misplaced = "does-not-belong-here";
    let mut all: Vec<_> = PROVIDERS
        .iter()
        .chain(&OTHERS)
        .map(|s| (*s, misplaced))
        .collect();
    all.extend([
        ("DATABASE_PORT", misplaced),
        ("DATABASE_NAME", "does-not-belong-here/x"),
        ("DATABASE_PASSWORD", ""),
        ("PGOPTIONS", misplaced),
    ]);
    let message = refusal(&all);
    assert_eq!(message.matches("\n  - ").count(), 13, "{message}");
    assert!(!message.contains(misplaced), "{message}");
}

/// Each program asks for its own password only.
#[test]
fn a_program_without_its_password_does_nothing() {
    let message = refusal(&[("DATABASE_PASSWORD", "")]);
    assert!(
        message.contains("- DATABASE_PASSWORD: set, but empty."),
        "{message}"
    );
    let (code, stdout, stderr) = migrate(&[("DATABASE_PORT", "private")]);
    assert_eq!((code, stdout.as_str()), (Some(1), ""));
    let expected = "Bullion cannot migrate: some settings are not valid.\n  \
                    - DATABASE_PORT: unknown value. Accepted: a port from 1 to 65535\n  \
                    - MIGRATION_DATABASE_PASSWORD: not set. \
                    Accepted: the password of the database role\n";
    assert_eq!(stderr.replace("\r\n", "\n"), expected);
}

#[test]
fn nothing_starts_without_a_database() {
    // A port that was free a moment ago.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    drop(listener);
    let settings = [
        ("DATABASE_PORT", port.as_str()),
        ("DATABASE_PASSWORD", "private-1"),
        ("MIGRATION_DATABASE_PASSWORD", "private-2"),
    ];
    let place = format!("the database bullion on port {port} cannot be used: it cannot be reached");
    let message = refusal(&settings);
    assert!(message.contains(&place), "{message}");
    let (code, stdout, stderr) = migrate(&settings);
    assert_eq!((code, stdout.as_str()), (Some(1), ""));
    assert!(stderr.contains("it cannot be reached"), "{stderr}");
    assert!(!(message + &stderr).contains("private"));
}

/// The composition root stays the only place that knows the adapters. The migration command
/// is a program of its own.
#[test]
fn only_the_composition_root_names_adapters() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut naming: Vec<_> = fs::read_dir(source)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            assert!(path.is_file(), "search subfolders too: {}", path.display());
            let text = fs::read_to_string(path).unwrap();
            text.contains("infrastructure") || text.contains("Adapter::")
        })
        .map(|path| path.file_name().unwrap().to_owned())
        .collect();
    naming.sort();
    assert_eq!(naming, ["composition.rs", "migrate.rs"]);
}
