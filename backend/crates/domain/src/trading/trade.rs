use super::{ChargeBreakdown, Fill};
use crate::{
    DomainError, InstrumentId, Money, OrderId, PortfolioId, ProviderCode, Quote, SecurityId, Side,
    TradeId,
};

/// What a sale released from the holding and what it earned
/// (`API_SPECIFICATION` §5.8). The figures are recorded as given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaleResult {
    pub cost_removed: Money,
    pub buy_charges_allocated: Money,
    pub realized_pnl_gross: Money,
    pub realized_pnl_net: Money,
}

/// The parts of a [`Trade`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TradeData {
    pub id: TradeId,
    pub order_id: OrderId,
    pub portfolio_id: PortfolioId,
    /// The listing on which the order was executed.
    pub instrument_id: InstrumentId,
    /// The holding it changed.
    pub security_id: SecurityId,
    pub side: Side,
    pub fill: Fill,
    pub charges: ChargeBreakdown,
    /// Present for sales only.
    pub sale: Option<SaleResult>,
    /// The exact quote the order was checked against and priced from.
    pub reference_quote: Quote,
    pub execution_provider: ProviderCode,
}

/// One executed order. Never changed after it is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trade {
    data: TradeData,
    gross_value: Money,
    net_value: Money,
}

impl Trade {
    /// Fails if the sale result does not fit the side, if the quote belongs to another
    /// instrument, or if an amount is too large.
    pub fn new(data: TradeData) -> Result<Self, DomainError> {
        if data.sale.is_some() != (data.side == Side::Sell) {
            return Err(DomainError::SaleResultMismatch);
        }
        if data.reference_quote.instrument_id() != data.instrument_id {
            return Err(DomainError::QuoteOfAnotherInstrument);
        }
        let gross_value = data.fill.price().checked_value(data.fill.quantity())?;
        let net_value = match data.side {
            Side::Buy => gross_value.checked_add(data.charges.total())?,
            Side::Sell => gross_value.checked_sub(data.charges.total())?,
        };
        Ok(Self {
            data,
            gross_value,
            net_value,
        })
    }

    pub const fn data(&self) -> &TradeData {
        &self.data
    }

    /// Price × quantity, before charges.
    pub const fn gross_value(&self) -> Money {
        self.gross_value
    }

    /// The size of the cash movement. A purchase pays gross plus charges; a sale
    /// receives gross minus charges, which is negative if the charges are larger.
    pub const fn net_value(&self) -> Money {
        self.net_value
    }
}

#[cfg(test)]
mod tests {
    use time::OffsetDateTime;
    use uuid::Uuid;

    use super::super::charges::tests::breakdown;
    use super::*;
    use crate::market::test_support::{price, quantity, quote};

    fn data(side: Side) -> TradeData {
        let id = Uuid::from_u128(1);
        let sale = SaleResult {
            cost_removed: Money::ZERO,
            buy_charges_allocated: Money::ZERO,
            realized_pnl_gross: Money::ZERO,
            realized_pnl_net: Money::ZERO,
        };
        TradeData {
            id: TradeId::from_uuid(id),
            order_id: OrderId::from_uuid(id),
            portfolio_id: PortfolioId::from_uuid(id),
            instrument_id: InstrumentId::from_uuid(id),
            security_id: SecurityId::from_uuid(id),
            side,
            fill: Fill::new(price(11_200), quantity(60), OffsetDateTime::UNIX_EPOCH).unwrap(),
            charges: breakdown([900, 0, 0, 0, 0, 0, 0]).unwrap(),
            sale: (side == Side::Sell).then_some(sale),
            reference_quote: quote(1),
            execution_provider: ProviderCode::new("paper").unwrap(),
        }
    }

    // The sale in API_SPECIFICATION §5.10: 60 × ₹112.00 with ₹9.00 of charges.
    #[test]
    fn cash_values_follow_the_side() {
        let buy = Trade::new(data(Side::Buy)).unwrap();
        assert_eq!(buy.gross_value(), Money::from_paise(672_000));
        assert_eq!(buy.net_value(), Money::from_paise(672_900));
        let sell = Trade::new(data(Side::Sell)).unwrap();
        assert_eq!(sell.gross_value(), Money::from_paise(672_000));
        assert_eq!(sell.net_value(), Money::from_paise(671_100));
    }

    #[test]
    fn exactly_the_sales_have_a_sale_result() {
        for side in [Side::Buy, Side::Sell] {
            let other = match side {
                Side::Buy => Side::Sell,
                Side::Sell => Side::Buy,
            };
            let mismatched = TradeData {
                sale: data(other).sale,
                ..data(side)
            };
            assert_eq!(
                Trade::new(mismatched),
                Err(DomainError::SaleResultMismatch),
                "{side:?}"
            );
        }
    }

    #[test]
    fn the_quote_is_that_of_the_traded_listing() {
        let wrong = TradeData {
            reference_quote: quote(2),
            ..data(Side::Buy)
        };
        assert_eq!(
            Trade::new(wrong),
            Err(DomainError::QuoteOfAnotherInstrument)
        );
    }

    #[test]
    fn values_are_checked() {
        let huge = TradeData {
            fill: Fill::new(price(i64::MAX), quantity(1), OffsetDateTime::UNIX_EPOCH).unwrap(),
            ..data(Side::Buy)
        };
        assert_eq!(Trade::new(huge), Err(DomainError::Overflow));
    }
}
