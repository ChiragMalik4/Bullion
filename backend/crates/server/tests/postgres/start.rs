//! What the start of the server and the migration command need from the database.

use sqlx::PgPool;

use super::{Db, common};

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn it_starts_with_a_database_and_admits_that_nothing_works(pool: PgPool) {
    let db = Db::new(pool);
    let stdout = db.start(&[]).kill();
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
    // All but the address, the signing key and the three of the database.
    assert_eq!(stdout.matches(" default").count(), 11, "{stdout}");
    assert!(!stdout.contains(": available"), "{stdout}");
    db.unused().await;
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn it_shows_which_settings_were_set(pool: PgPool) {
    let db = Db::new(pool);
    let stdout = db.start(&[("EXECUTION_PROVIDER", "paper")]).kill();
    assert_eq!(stdout.matches(" default").count(), 10, "{stdout}");
    assert!(stdout.contains("127.0.0.1:0 "), "{stdout}");
    db.unused().await;
}

/// Every pair of feeds that can be written today, in both modes. Only simulated data in
/// simulated mode exists; nothing is replaced to make another combination work.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn only_the_simulated_pair_starts_and_real_mode_never_does(pool: PgPool) {
    let db = Db::new(pool);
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
        assert_eq!(db.refusal(&settings), expected);
    }
    let simulated = [
        ("MARKET_DATA_MODE", "simulated"),
        (HISTORICAL, "synthetic"),
        (LIVE, "simulated"),
    ];
    db.start(&simulated).kill();

    // A refused configuration had not recorded its mode, or this one could not start.
    // The defaults of the feeds do not make real mode start either.
    assert!(
        db.refusal(&[("MARKET_DATA_MODE", "real")])
            .contains(both_simulated)
    );
    db.unused().await;
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn the_mode_is_recorded_at_the_first_start_and_kept(pool: PgPool) {
    let db = Db::new(pool);
    let recorded = "SELECT mode || ' ' || set_at FROM market_data_mode";
    db.refusal(&[("MARKET_DATA_MODE", "real")]);
    assert_eq!(db.column(recorded).await, [""; 0]);
    // Two servers at once are as good as one.
    let (a, b) = (db.launch(), db.launch());
    a.listening().kill();
    b.listening().kill();
    let first = db.column(recorded).await;
    assert!(
        first.len() == 1 && first[0].starts_with("SIMULATED 20"),
        "{first:?}"
    );
    db.start(&[]).kill();
    assert_eq!(db.column(recorded).await, first);
    db.unused().await;
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn a_database_of_the_other_mode_is_refused(pool: PgPool) {
    let db = Db::new(pool);
    db.run("INSERT INTO market_data_mode (mode, set_at) VALUES ('REAL', now())")
        .await;
    let expected = "Bullion cannot start: the providers do not fit MARKET_DATA_MODE=simulated.\n  \
                    - the database was created for real data\n";
    assert_eq!(db.refusal(&[]), expected);
    db.unused().await;
}

/// The server never applies a migration; the command does, and then the server starts.
#[sqlx::test(migrations = false)]
#[ignore = "needs PostgreSQL"]
async fn an_empty_database_needs_the_migration_command(pool: PgPool) {
    let db = Db::new(pool);
    let message = db.refusal(&[]);
    assert!(
        message.contains(": no migration has been applied."),
        "{message}"
    );
    assert!(message.contains("npm run db:migrate"), "{message}");
    let tables = "SELECT tablename::text FROM pg_tables WHERE schemaname = 'public'";
    assert_eq!(db.column(tables).await, [""; 0]);
    for _ in 0..2 {
        let (code, stdout, stderr) = common::migrate(&db.settings(&[]));
        assert_eq!((code, stderr.as_str()), (Some(0), ""));
        let expected = format!("The database {} is current.", db.name);
        assert!(stdout.starts_with(&expected), "{stdout}");
    }
    db.start(&[]).kill();
    db.unused().await;
}

/// The state after an update of Bullion: a database of its first version.
#[sqlx::test(migrations = false)]
#[ignore = "needs PostgreSQL"]
async fn an_older_database_needs_the_new_migrations(pool: PgPool) {
    let db = Db::new(pool);
    let mut first = sqlx::migrate!("../../migrations");
    first.migrations.to_mut().truncate(1);
    first.run(&db.pool).await.unwrap();
    db.run("INSERT INTO market_data_mode (mode, set_at) VALUES ('SIMULATED', now())")
        .await;
    let message = db.refusal(&[]);
    assert!(message.contains("migration 0002"), "{message}");
    assert!(message.contains("npm run db:migrate"), "{message}");
    let (code, _, stderr) = common::migrate(&db.settings(&[]));
    assert_eq!((code, stderr.as_str()), (Some(0), ""));
    db.start(&[]).kill();
    let mode = "SELECT mode FROM market_data_mode";
    assert_eq!(db.column(mode).await, ["SIMULATED"]);
    db.unused().await;
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn an_unusable_database_stops_the_start(pool: PgPool) {
    let db = Db::new(pool);
    let wrong = db.refusal(&[("DATABASE_PASSWORD", "private")]);
    assert!(
        wrong.contains(": it refused the role or its password."),
        "{wrong}"
    );
    let unknown = db.refusal(&[("DATABASE_NAME", "no_such_database")]);
    assert!(
        unknown.contains(": there is no database with this name."),
        "{unknown}"
    );
    for (change, reason) in [
        (
            "INSERT INTO _sqlx_migrations VALUES (9999, 'later', now(), true, 'x', 0)",
            ": migration 9999 was applied, but this version of Bullion does not know it.",
        ),
        (
            "UPDATE _sqlx_migrations SET checksum = 'x' WHERE version = 1",
            ": migration 0001 was applied with a different content.",
        ),
    ] {
        db.run(change).await;
        let message = db.refusal(&[]);
        assert!(message.contains(reason), "{message}");
        db.run("DELETE FROM _sqlx_migrations WHERE version = 9999")
            .await;
        for text in [&wrong, &unknown, &message] {
            assert!(
                !text.contains(&db.password) && !text.contains("private"),
                "{text}"
            );
        }
    }
    let (code, stdout, stderr) =
        common::migrate(&db.settings(&[("MIGRATION_DATABASE_PASSWORD", "private")]));
    assert_eq!((code, stdout.as_str()), (Some(1), ""));
    assert!(
        stderr.contains("it refused the role or its password"),
        "{stderr}"
    );
    assert!(!stderr.contains("private"), "{stderr}");
    db.unused().await;
}

/// Neither in the text nor in the JSON form of the output, at the most talkative level.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "needs PostgreSQL"]
async fn the_password_is_never_shown(pool: PgPool) {
    let db = Db::new(pool);
    for format in ["text", "json"] {
        let server = db.start(&[("LOG_LEVEL", "trace"), ("LOG_FORMAT", format)]);
        server.send("GET /ready", "");
        let stdout = server.kill();
        assert!(stdout.contains("(hidden)"), "{stdout}");
        assert!(!stdout.contains(&db.password), "{format}");
        assert!(!stdout.contains(common::SIGNING_KEY), "{format}");
    }
    db.unused().await;
}

/// SQLx would follow these variables. 192.0.2.1 is reserved for documentation, so nothing
/// answers there.
#[sqlx::test(migrations = false)]
#[ignore = "needs PostgreSQL"]
async fn only_the_local_address_and_the_own_role_are_used(pool: PgPool) {
    let db = Db::new(pool);
    let misleading = [
        ("PGHOST", "192.0.2.1"),
        ("PGHOSTADDR", "192.0.2.1"),
        ("PGPORT", "1"),
        ("PGDATABASE", "elsewhere"),
        ("PGUSER", "someone"),
        ("PGPASSWORD", "private"),
        ("PGPASSFILE", "nowhere"),
        ("PGSSLMODE", "require"),
        (
            "DATABASE_URL",
            "postgres://someone:private@192.0.2.1/elsewhere",
        ),
    ];
    let (code, _, stderr) = common::migrate(&db.settings(&misleading));
    assert_eq!((code, stderr.as_str()), (Some(0), ""));
    db.start(&misleading).kill();
    db.unused().await;
}
