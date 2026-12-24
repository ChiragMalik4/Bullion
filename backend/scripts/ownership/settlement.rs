//! Used only by scripts/check-ownership.mjs, which copies it into the `settlement`
//! module. Not part of Bullion.

use domain::{Portfolio, Trade};

use super::SettlementAccess;
use crate::ports::RepositoryError;

pub async fn settle(
    access: SettlementAccess<'_>,
    trade: &Trade,
    portfolio: &Portfolio,
) -> Result<(), RepositoryError> {
    let store = access.into_store();
    // PROBE SETTLEMENT
    store.trades().insert(trade).await?;
    store.portfolios().save(portfolio, 1).await
}
