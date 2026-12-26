use application::MarketDataMode;
use time::OffsetDateTime;

use super::{Database, DatabaseError};

const SIMULATED: &str = "SIMULATED";
const REAL: &str = "REAL";

impl Database {
    /// The mode this database was created for, or `None` if it was never used.
    pub async fn recorded_mode(&self) -> Result<Option<MarketDataMode>, DatabaseError> {
        let mode = sqlx::query_scalar!("SELECT mode FROM market_data_mode")
            .fetch_optional(&self.pool)
            .await?;
        match mode.as_deref() {
            None => Ok(None),
            Some(SIMULATED) => Ok(Some(MarketDataMode::Simulated)),
            Some(REAL) => Ok(Some(MarketDataMode::Real)),
            Some(_) => Err(DatabaseError::Unexpected),
        }
    }

    /// Records the mode of a new database. Returns the recorded one, which is another if a
    /// second server was faster.
    pub async fn record_mode(
        &self,
        mode: MarketDataMode,
        now: OffsetDateTime,
    ) -> Result<MarketDataMode, DatabaseError> {
        let name = match mode {
            MarketDataMode::Simulated => SIMULATED,
            MarketDataMode::Real => REAL,
        };
        sqlx::query!(
            "INSERT INTO market_data_mode (mode, set_at) VALUES ($1, $2)
             ON CONFLICT (only_row) DO NOTHING",
            name,
            now
        )
        .execute(&self.pool)
        .await?;
        self.recorded_mode().await?.ok_or(DatabaseError::Unexpected)
    }
}
