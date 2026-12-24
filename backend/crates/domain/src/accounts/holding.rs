use time::OffsetDateTime;

use super::ensure_not_negative;
use crate::{DomainError, Money, PortfolioId, Price, Provenance, Quantity, SecurityId};

/// The price that values a holding for good once its portfolio is archived.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosingQuote {
    pub price: Price,
    pub provenance: Provenance,
}

/// The parts of a [`Holding`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoldingData {
    pub portfolio_id: PortfolioId,
    pub security_id: SecurityId,
    pub quantity: Quantity,
    /// What the shares still held cost, without charges. The average cost is derived
    /// from it when needed and never stored.
    pub cost_basis: Money,
    /// The purchase charges of the shares still held.
    pub open_buy_charges: Money,
    pub realized_pnl_gross: Money,
    pub realized_pnl_net: Money,
    /// Set once, by a portfolio reset, for shares still held.
    pub closing_quote: Option<ClosingQuote>,
    pub first_bought_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

/// The shares of one security in one portfolio, whichever exchange they came from.
/// Kept with a quantity of zero after everything is sold, for its realised profit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holding(HoldingData);

impl Holding {
    /// Shares and cost must exist together, and an empty holding has no open charges
    /// and no closing quote.
    pub fn new(data: HoldingData) -> Result<Self, DomainError> {
        ensure_not_negative(data.cost_basis)?;
        ensure_not_negative(data.open_buy_charges)?;
        let consistent = if data.quantity.is_zero() {
            data.cost_basis == Money::ZERO
                && data.open_buy_charges == Money::ZERO
                && data.closing_quote.is_none()
        } else {
            data.cost_basis > Money::ZERO
        };
        if !consistent {
            return Err(DomainError::InconsistentHolding);
        }
        Ok(Self(data))
    }

    pub const fn data(&self) -> &HoldingData {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::market::test_support::{price, quantity, quote};

    fn holding(shares: i64, cost: i64, charges: i64) -> HoldingData {
        HoldingData {
            portfolio_id: PortfolioId::from_uuid(Uuid::nil()),
            security_id: SecurityId::from_uuid(Uuid::nil()),
            quantity: quantity(shares),
            cost_basis: Money::from_paise(cost),
            open_buy_charges: Money::from_paise(charges),
            realized_pnl_gross: Money::from_paise(-100),
            realized_pnl_net: Money::from_paise(-200),
            closing_quote: None,
            first_bought_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    #[test]
    fn shares_and_cost_exist_together() {
        assert!(Holding::new(holding(80, 828_000, 1_067)).is_ok());
        assert!(Holding::new(holding(80, 828_000, 0)).is_ok());
        assert!(Holding::new(holding(0, 0, 0)).is_ok());
        for wrong in [holding(80, 0, 0), holding(0, 1, 0), holding(0, 0, 1)] {
            assert_eq!(Holding::new(wrong), Err(DomainError::InconsistentHolding));
        }
    }

    #[test]
    fn cost_and_charges_are_not_negative() {
        for wrong in [holding(1, -1, 0), holding(1, 1, -1)] {
            assert_eq!(
                Holding::new(wrong),
                Err(DomainError::NegativeAmount { paise: -1 })
            );
        }
    }

    #[test]
    fn only_held_shares_have_a_closing_quote() {
        let closed = |data| HoldingData {
            closing_quote: Some(ClosingQuote {
                price: price(100),
                provenance: quote(1).provenance().clone(),
            }),
            ..data
        };
        assert!(Holding::new(closed(holding(1, 100, 0))).is_ok());
        assert_eq!(
            Holding::new(closed(holding(0, 0, 0))),
            Err(DomainError::InconsistentHolding)
        );
    }
}
