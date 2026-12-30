//! Starts the real programs with settings that they refuse. None of this needs a database;
//! what does is in `postgres`.
#![allow(clippy::unwrap_used, reason = "test code")]

mod common;

use std::fs;
use std::path::Path;

use common::{KEYS, OTHERS, PROVIDERS, migrate, refusal};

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
    assert_eq!(message.matches("\n  - ").count(), 14, "{message}");
    assert!(!message.contains(misplaced), "{message}");
}

const KEY: &str = common::SIGNING_KEY;
/// The public half of another key.
const PUBLIC: &str = "2BmnV7YZ7jbynQMIIqdkwtLJV4UQqv9wSnZQ661VbwM";

#[test]
fn an_unusable_key_stops_the_start_without_showing_it() {
    let published = "nWGxne_9WmC6hEr0kuwsxERJxWl7MmkZcDusAxyuf2A";
    let [signing, extra, codes] = KEYS;
    let too_long = format!("{PUBLIC}@2999-01-01T00:00:00Z");
    let private = format!("{KEY}@2026-12-01T00:00:00Z");
    for (settings, setting, why) in [
        (vec![(signing, "")], signing, "set, but empty"),
        (
            vec![(signing, "change-me")],
            signing,
            "not in the expected form",
        ),
        (
            vec![(signing, published)],
            signing,
            "published or not random",
        ),
        (
            vec![(codes, "change-me")],
            codes,
            "not in the expected form",
        ),
        (vec![(codes, published)], codes, "published or not random"),
        (vec![(signing, KEY), (codes, KEY)], codes, "the same key as"),
        (
            vec![(signing, KEY), (extra, PUBLIC)],
            extra,
            "not in the expected form",
        ),
        (
            vec![(signing, KEY), (extra, &too_long)],
            extra,
            "valid for too long",
        ),
        // The private half of a key by mistake: not every value is a public key.
        (
            vec![(signing, published), (extra, &private)],
            signing,
            "published",
        ),
    ] {
        let message = refusal(&settings);
        assert!(
            message.contains(&format!("- {setting}: {why}")),
            "{message}"
        );
        assert_eq!(message.matches("\n  - ").count(), 1, "{message}");
        for (_, value) in settings {
            assert!(value.is_empty() || !message.contains(value), "{message}");
        }
    }
    let both = refusal(&[(signing, "one"), (codes, "two")]);
    assert_eq!(both.matches("\n  - ").count(), 2, "{both}");
}

/// Nobody can sign in without the first, and no code can be checked without the other, so the
/// server does not start at all. Not even if it sends no emails, as here.
#[test]
fn a_missing_key_stops_the_start() {
    for key in [KEYS[0], KEYS[2]] {
        let message = refusal(&[(key, common::NOT_SET)]);
        let expected = format!(
            "- {key}: not set. Accepted: 32 random bytes in base64url, as `npm run auth:keys` \
             makes them\n"
        );
        assert!(message.contains(&expected), "{message}");
        assert_eq!(message.matches("\n  - ").count(), 1, "{message}");
    }
}

/// Keys that can be used, so that the start goes on and fails at the database.
#[test]
fn usable_keys_are_accepted() {
    let ended = format!("{PUBLIC}@2026-12-01T00:00:00Z");
    let message = refusal(&[
        (KEYS[0], KEY),
        (KEYS[1], &ended),
        (KEYS[2], common::CODE_KEY),
        ("DATABASE_PORT", "1"),
    ]);
    assert!(
        message.contains("the database bullion on port 1"),
        "{message}"
    );
}

/// The adapter that writes codes to files is not in the normal program at all.
#[cfg(not(feature = "dev-email"))]
#[test]
fn the_development_email_adapter_is_unknown() {
    for name in ["dev-file", "dev", "file", "development"] {
        let message = refusal(&[("EMAIL_SENDER", name)]);
        let expected = "- EMAIL_SENDER: unknown value. Accepted: none\n";
        assert!(message.contains(expected), "{message}");
    }
    let program = fs::read(env!("CARGO_BIN_EXE_server")).unwrap();
    assert!(!contains(&program, b"bullion-development-email"));
    // The search would find it: this text is in every build.
    assert!(contains(&program, b"HTTP_BIND_ADDR"));
}

/// Run by CI with `--features dev-email`.
#[cfg(feature = "dev-email")]
#[test]
fn the_development_email_adapter_needs_a_server_that_nobody_else_can_reach() {
    let dev = ("EMAIL_SENDER", "dev-file");
    for public in ["0.0.0.0:0", "[::]:0", "192.0.2.1:8080"] {
        let message = refusal(&[dev, ("HTTP_BIND_ADDR", public)]);
        let expected = "- HTTP_BIND_ADDR: other computers could reach the server.";
        assert!(message.contains(expected), "{message}");
    }
    for local in ["127.0.0.1:0", "[::1]:0"] {
        let settings = [dev, ("HTTP_BIND_ADDR", local), ("DATABASE_PORT", "1")];
        let message = refusal(&settings);
        assert!(
            message.contains("the database bullion on port 1"),
            "{message}"
        );
    }
    let program = fs::read(env!("CARGO_BIN_EXE_server")).unwrap();
    assert!(contains(&program, b"bullion-development-email"));
}

fn contains(program: &[u8], text: &[u8]) -> bool {
    program.windows(text.len()).any(|part| part == text)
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
