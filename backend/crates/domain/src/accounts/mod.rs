//! Records of a virtual account: portfolios, holdings and the cash ledger.

mod holding;
mod ledger;
mod portfolio;

pub use holding::{ClosingQuote, Holding, HoldingData};
pub use ledger::{LedgerEntry, LedgerEntryData, LedgerEntryKind};
pub use portfolio::{Balances, Portfolio, PortfolioData, PortfolioStatus};

use crate::{DomainError, Money};

/// What every portfolio starts with: ₹10,00,000 of virtual money (FR-ACCT-01).
pub const INITIAL_CAPITAL: Money = Money::from_paise(100_000_000);

fn ensure_not_negative(amount: Money) -> Result<(), DomainError> {
    if amount.is_negative() {
        return Err(DomainError::NegativeAmount {
            paise: amount.paise(),
        });
    }
    Ok(())
}
