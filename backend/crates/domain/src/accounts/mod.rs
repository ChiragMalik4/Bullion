//! Records of a virtual account: portfolios, holdings and the cash ledger.

mod holding;
mod ledger;
mod portfolio;

pub use holding::{ClosingQuote, Holding, HoldingData};
pub use ledger::{LedgerEntry, LedgerEntryData, LedgerEntryKind};
pub use portfolio::{Balances, Portfolio, PortfolioData, PortfolioStatus};

use crate::{DomainError, Money};

fn ensure_not_negative(amount: Money) -> Result<(), DomainError> {
    if amount.is_negative() {
        return Err(DomainError::NegativeAmount {
            paise: amount.paise(),
        });
    }
    Ok(())
}
