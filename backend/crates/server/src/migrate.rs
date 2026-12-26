//! Applies the migrations to the database, as the role that owns the schema (ADR-0009). The
//! server never does this. Running it again changes nothing.

mod settings;

use std::process::ExitCode;

use infrastructure::DatabaseAccess;

use settings::Reader;

const MIGRATION_DATABASE_PASSWORD: &str = "MIGRATION_DATABASE_PASSWORD";

fn main() -> ExitCode {
    match run() {
        Ok(report) => {
            println!("{report}");
            ExitCode::SUCCESS
        }
        Err(reason) => {
            eprintln!("Bullion cannot migrate: {reason}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<String, String> {
    let mut reader = Reader::new(|name: &str| std::env::var_os(name));
    let Some(settings) = reader.database(MIGRATION_DATABASE_PASSWORD) else {
        let errors = reader.into_errors().into_iter();
        let list: String = errors.map(|error| format!("\n  - {error}")).collect();
        return Err(format!("some settings are not valid.{list}"));
    };
    let access = DatabaseAccess {
        port: settings.port.value,
        name: &settings.name.value,
        password: settings.password.reveal(),
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    let last = runtime
        .map_err(|error| format!("the operating system refused: {}.", error.kind()))?
        .block_on(infrastructure::migrate(access))
        .map_err(|error| format!("{} on port {}: {error}.", access.name, access.port))?;
    Ok(format!(
        "The database {} is current. Its last migration is {last:04}.",
        access.name
    ))
}
