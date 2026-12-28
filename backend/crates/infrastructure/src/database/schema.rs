//! The migrations are part of the program, so the server and the migration command of one
//! build always agree about them.

use std::collections::BTreeMap;

use sqlx::migrate::{MigrateError, Migrator};
use sqlx::{Connection as _, PgConnection};
use thiserror::Error;

use super::reading::READ_LIMIT;
use super::{Database, DatabaseAccess, DatabaseError, MIGRATOR, connect_once};

static MIGRATIONS: Migrator = sqlx::migrate!("../../migrations");

/// Why a server must not use a schema. Versions are the numbers of the migration files.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SchemaProblem {
    #[error("no migration has been applied")]
    NeverMigrated,
    #[error("migration {0:04} has not been applied")]
    Outdated(i64),
    #[error("migration {0:04} was applied, but this version of Bullion does not know it")]
    Newer(i64),
    #[error("migration {0:04} was applied with a different content")]
    Changed(i64),
}

impl Database {
    /// Whether exactly the migrations of this build have been applied.
    pub async fn check_schema(&self) -> Result<(), DatabaseError> {
        let read = async |connection: &mut PgConnection| {
            sqlx::query!("SELECT version, checksum FROM _sqlx_migrations WHERE success")
                .fetch_all(connection)
                .await
        };
        let applied = self.reads.read(READ_LIMIT, read).await;
        let applied = match applied.map_err(DatabaseError::from) {
            // The table is missing, or it is empty and the first migration, which allows the
            // server to read it, has failed.
            Err(DatabaseError::Reported(code)) if code == "42P01" || code == "42501" => {
                return Err(DatabaseError::Schema(SchemaProblem::NeverMigrated));
            }
            applied => applied?,
        };
        let applied = applied.into_iter().map(|row| (row.version, row.checksum));
        let built = MIGRATIONS.iter().map(|m| (m.version, &*m.checksum));
        compare(&built.collect(), &applied.collect()).map_err(DatabaseError::Schema)
    }
}

fn compare(
    built: &BTreeMap<i64, &[u8]>,
    applied: &BTreeMap<i64, Vec<u8>>,
) -> Result<(), SchemaProblem> {
    if applied.is_empty() && !built.is_empty() {
        return Err(SchemaProblem::NeverMigrated);
    }
    for (version, checksum) in applied {
        match built.get(version) {
            None => return Err(SchemaProblem::Newer(*version)),
            Some(built) if built != checksum => return Err(SchemaProblem::Changed(*version)),
            Some(_) => {}
        }
    }
    match built.keys().find(|version| !applied.contains_key(version)) {
        Some(missing) => Err(SchemaProblem::Outdated(*missing)),
        None => Ok(()),
    }
}

/// Why the migrations could not be applied. Earlier ones of the same run stay applied; the
/// failed one leaves nothing behind.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MigrationError {
    #[error("the database cannot be used: {0}")]
    Database(DatabaseError),
    #[error("another migration is still running, or something else holds a lock")]
    Busy,
    #[error("migration {0:04} failed and was undone: {1}")]
    Failed(i64, DatabaseError),
    #[error("{0}")]
    Schema(SchemaProblem),
    #[error("the migrations are not usable")]
    Unusable,
}

impl From<DatabaseError> for MigrationError {
    fn from(error: DatabaseError) -> Self {
        match error {
            // lock_timeout
            DatabaseError::Reported(code) if code == "55P03" => Self::Busy,
            error => Self::Database(error),
        }
    }
}

impl From<MigrateError> for MigrationError {
    fn from(error: MigrateError) -> Self {
        match error {
            MigrateError::Execute(error) => DatabaseError::from(error).into(),
            MigrateError::ExecuteMigration(error, version) => {
                match DatabaseError::from(error).into() {
                    Self::Database(error) => Self::Failed(version, error),
                    other => other,
                }
            }
            MigrateError::VersionMissing(version) => Self::Schema(SchemaProblem::Newer(version)),
            MigrateError::VersionMismatch(version) => Self::Schema(SchemaProblem::Changed(version)),
            _ => Self::Unusable,
        }
    }
}

/// Applies every migration that is missing, as the role `bullion_migrator`. Returns the
/// number of the last one.
pub async fn migrate(access: DatabaseAccess<'_>) -> Result<i64, MigrationError> {
    // Also limits the wait for another run of this command. A statement may take its time.
    let options = access
        .options(MIGRATOR, "bullion-migrate")
        .options([("lock_timeout", "10s")]);
    let mut connection = connect_once(&options).await?;
    // After an error, the connection is dropped, which also ends the lock of SQLx.
    MIGRATIONS.run(&mut connection).await?;
    connection.close().await.map_err(DatabaseError::from)?;
    Ok(MIGRATIONS.iter().map(|m| m.version).max().unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_are_numbered_without_gaps_and_only_go_forward() {
        let versions: Vec<_> = MIGRATIONS.iter().map(|m| m.version).collect();
        assert!(!versions.is_empty());
        assert!(versions.iter().copied().eq(1..=versions.len() as i64));
        for migration in MIGRATIONS.iter() {
            assert!(!migration.migration_type.is_down_migration());
            assert!(
                !migration.no_tx,
                "{} needs a stated reason",
                migration.version
            );
        }
    }

    #[test]
    fn only_the_same_migrations_are_accepted() {
        let built = BTreeMap::from([(1, &b"a"[..]), (2, &b"b"[..])]);
        let check = |applied: &[(i64, &[u8])]| {
            let applied = applied.iter().map(|(v, sum)| (*v, sum.to_vec())).collect();
            compare(&built, &applied)
        };
        assert_eq!(check(&[(1, b"a"), (2, b"b")]), Ok(()));
        for (applied, problem) in [
            (&[][..], SchemaProblem::NeverMigrated),
            (&[(1, &b"a"[..])], SchemaProblem::Outdated(2)),
            (&[(2, b"b")], SchemaProblem::Outdated(1)),
            (&[(1, b"a"), (2, b"b"), (3, b"c")], SchemaProblem::Newer(3)),
            // Neither older nor newer: the applied one is unknown.
            (&[(1, b"a"), (3, b"c")], SchemaProblem::Newer(3)),
            (&[(1, b"a"), (2, b"x")], SchemaProblem::Changed(2)),
        ] {
            assert_eq!(check(applied), Err(problem));
        }
    }
}
