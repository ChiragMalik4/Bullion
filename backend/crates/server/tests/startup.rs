//! Starts the real program with different settings, as an operator would.
#![allow(clippy::unwrap_used, reason = "test code")]

use std::fs;
use std::path::Path;
use std::process::Command;

const PROVIDERS: [&str; 5] = [
    "INSTRUMENT_PROVIDER",
    "HISTORICAL_DATA_PROVIDER",
    "LIVE_MARKET_DATA_PROVIDER",
    "EXECUTION_PROVIDER",
    "ACCOUNT_PROVIDER",
];
const OTHERS: [&str; 4] = [
    "MARKET_DATA_MODE",
    "HTTP_BIND_ADDR",
    "LOG_LEVEL",
    "LOG_FORMAT",
];

/// Runs the server with exactly these settings and returns its exit code and output.
fn start(settings: &[(&str, &str)]) -> (Option<i32>, String, String) {
    let mut server = Command::new(env!("CARGO_BIN_EXE_server"));
    for name in PROVIDERS.iter().chain(&OTHERS) {
        server.env_remove(name);
    }
    let output = server.envs(settings.iter().copied()).output().unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (
        output.status.code(),
        text(output.stdout),
        text(output.stderr),
    )
}

/// Expects a refusal, reported only as an error, and returns the message.
fn refusal(settings: &[(&str, &str)]) -> String {
    let (code, stdout, stderr) = start(settings);
    assert_eq!(code, Some(1), "{settings:?}: {stdout}{stderr}");
    assert_eq!(stdout, "", "{settings:?}");
    assert!(stderr.starts_with("Bullion cannot start: "), "{stderr}");
    stderr.replace("\r\n", "\n")
}

#[test]
fn it_starts_without_any_setting_and_admits_that_nothing_works() {
    let (code, stdout, stderr) = start(&[]);
    assert_eq!((code, stderr.as_str()), (Some(0), ""));
    for (feature, reason) in [
        ("INSTRUMENTS", "NOT_IMPLEMENTED"),
        ("HISTORICAL_DATA", "NOT_IMPLEMENTED"),
        ("LIVE_QUOTES", "NOT_IMPLEMENTED"),
        ("MARKET_DEPTH", "NOT_IMPLEMENTED"),
        ("TRADING", "DEPENDENCY_UNAVAILABLE"),
    ] {
        let mut lines = stdout.lines().map(str::split_whitespace);
        let line = lines.find_map(|mut words| {
            (words.next() == Some(feature)).then(|| words.collect::<Vec<_>>())
        });
        assert_eq!(line.unwrap()[..2], ["unavailable:", reason], "{feature}");
    }
    assert_eq!(stdout.matches(" default").count(), 9, "{stdout}");
    assert!(!stdout.contains(": available"), "{stdout}");
}

#[test]
fn it_shows_which_settings_were_set() {
    let (code, stdout, _) = start(&[
        ("EXECUTION_PROVIDER", "paper"),
        ("HTTP_BIND_ADDR", "0.0.0.0:9000"),
    ]);
    assert_eq!(code, Some(0));
    assert_eq!(stdout.matches(" default").count(), 7, "{stdout}");
    assert!(stdout.contains("0.0.0.0:9000"), "{stdout}");
}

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

/// Every pair of feeds that can be written today, in both modes. Only simulated data in
/// simulated mode exists; nothing is replaced to make another combination work.
#[test]
fn only_the_simulated_pair_starts_and_real_mode_never_does() {
    const HISTORICAL: &str = "HISTORICAL_DATA_PROVIDER";
    const LIVE: &str = "LIVE_MARKET_DATA_PROVIDER";
    let both_simulated = "HISTORICAL_DATA_PROVIDER=synthetic supplies simulated data\n  \
                          - LIVE_MARKET_DATA_PROVIDER=simulated supplies simulated data";
    let history_simulated = "HISTORICAL_DATA_PROVIDER=synthetic supplies simulated data";
    let live_simulated = "LIVE_MARKET_DATA_PROVIDER=simulated supplies simulated data";
    let nothing = "HISTORICAL_DATA_PROVIDER=none and LIVE_MARKET_DATA_PROVIDER=none: \
                   there would be no market data at all";
    let history_off = "HISTORICAL_DATA_PROVIDER=none is accepted only in real mode";
    let live_off = "LIVE_MARKET_DATA_PROVIDER=none is accepted only in real mode";
    for (mode, historical, live, reasons) in [
        ("simulated", "synthetic", "none", live_off),
        ("simulated", "none", "simulated", history_off),
        ("simulated", "none", "none", nothing),
        ("real", "synthetic", "simulated", both_simulated),
        ("real", "synthetic", "none", history_simulated),
        ("real", "none", "simulated", live_simulated),
        ("real", "none", "none", nothing),
    ] {
        let settings = [
            ("MARKET_DATA_MODE", mode),
            (HISTORICAL, historical),
            (LIVE, live),
        ];
        let expected = format!(
            "Bullion cannot start: the providers do not fit MARKET_DATA_MODE={mode}.\n  - {reasons}\n"
        );
        assert_eq!(refusal(&settings), expected);
    }
    let simulated = [
        ("MARKET_DATA_MODE", "simulated"),
        (HISTORICAL, "synthetic"),
        (LIVE, "simulated"),
    ];
    assert_eq!(start(&simulated).0, Some(0));

    // The defaults of the feeds do not make real mode start either.
    assert!(refusal(&[("MARKET_DATA_MODE", "real")]).contains(both_simulated));
}

#[test]
fn every_wrong_setting_is_reported_without_its_value() {
    let misplaced = "does-not-belong-here";
    let all: Vec<_> = PROVIDERS
        .iter()
        .chain(&OTHERS)
        .map(|s| (*s, misplaced))
        .collect();
    let message = refusal(&all);
    assert_eq!(message.matches("\n  - ").count(), 9, "{message}");
    assert!(!message.contains(misplaced), "{message}");
}

/// The composition root stays the only place that knows the adapters.
#[test]
fn only_the_composition_root_names_adapters() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let naming: Vec<_> = fs::read_dir(source)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            assert!(path.is_file(), "search subfolders too: {}", path.display());
            let text = fs::read_to_string(path).unwrap();
            text.contains("infrastructure") || text.contains("Adapter::")
        })
        .map(|path| path.file_name().unwrap().to_owned())
        .collect();
    assert_eq!(naming, ["composition.rs"]);
}
