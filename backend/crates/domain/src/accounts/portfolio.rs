use time::OffsetDateTime;

use super::ensure_not_negative;
use crate::{AccountId, DomainError, Money, PortfolioId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortfolioStatus {
    Active,
    /// Closed by a reset. Readable, never writable.
    Archived {
        at: OffsetDateTime,
    },
}

/// Amounts that change with every trade.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Balances {
    pub cash: Money,
    pub realized_pnl_gross: Money,
    pub realized_pnl_net: Money,
    /// Every charge paid so far, including those on shares still held.
    pub charges_total: Money,
}

/// The parts of a [`Portfolio`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortfolioData {
    pub id: PortfolioId,
    pub account_id: AccountId,
    pub status: PortfolioStatus,
    pub initial_capital: Money,
    pub balances: Balances,
    /// Rises with every change.
    pub version: u64,
    pub created_at: OffsetDateTime,
}

/// One run of paper trading, with its own cash, holdings and history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Portfolio(PortfolioData);

impl Portfolio {
    /// Fails if the initial capital is not above zero, or if cash or charges are
    /// negative.
    pub fn new(data: PortfolioData) -> Result<Self, DomainError> {
        if data.initial_capital <= Money::ZERO {
            return Err(DomainError::NoInitialCapital);
        }
        ensure_not_negative(data.balances.cash)?;
        ensure_not_negative(data.balances.charges_total)?;
        Ok(Self(data))
    }

    pub const fn data(&self) -> &PortfolioData {
        &self.0
    }

    pub const fn is_active(&self) -> bool {
        matches!(self.0.status, PortfolioStatus::Active)
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    fn data() -> PortfolioData {
        PortfolioData {
            id: PortfolioId::from_uuid(Uuid::nil()),
            account_id: AccountId::from_uuid(Uuid::nil()),
            status: PortfolioStatus::Active,
            initial_capital: Money::from_paise(100_000_000),
            balances: Balances {
                cash: Money::ZERO,
                realized_pnl_gross: Money::from_paise(-5),
                realized_pnl_net: Money::from_paise(-6),
                charges_total: Money::ZERO,
            },
            version: 1,
            created_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    #[test]
    fn cash_and_charges_are_not_negative_but_profit_may_be() {
        assert!(Portfolio::new(data()).is_ok());
        let mut overdrawn = data();
        overdrawn.balances.cash = Money::from_paise(-1);
        let mut refunded = data();
        refunded.balances.charges_total = Money::from_paise(-1);
        for wrong in [overdrawn, refunded] {
            assert_eq!(
                Portfolio::new(wrong),
                Err(DomainError::NegativeAmount { paise: -1 })
            );
        }
    }

    #[test]
    fn starts_with_some_capital() {
        for paise in [0, -1] {
            let wrong = PortfolioData {
                initial_capital: Money::from_paise(paise),
                ..data()
            };
            assert_eq!(Portfolio::new(wrong), Err(DomainError::NoInitialCapital));
        }
    }

    #[test]
    fn an_archived_portfolio_is_not_active() {
        let at = OffsetDateTime::UNIX_EPOCH;
        let archived = PortfolioData {
            status: PortfolioStatus::Archived { at },
            ..data()
        };
        assert!(Portfolio::new(data()).unwrap().is_active());
        assert!(!Portfolio::new(archived).unwrap().is_active());
    }
}
