use super::{Freshness, Origin, Provenance};
use crate::{DomainError, InstrumentId, Price, Quantity};

/// The best price on one side of the book, with the shares available at it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuotedPrice {
    pub price: Price,
    pub quantity: Quantity,
}

/// The prices of a quote. The change since the previous close is derived when needed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuotePrices {
    /// Last traded price.
    pub ltp: Price,
    pub open: Price,
    pub high: Price,
    pub low: Price,
    pub prev_close: Price,
    pub volume: Quantity,
    pub last_trade_quantity: Quantity,
    /// Missing when nobody is buying, for example at the lower price band.
    pub best_bid: Option<QuotedPrice>,
    /// Missing when nobody is selling, for example at the upper price band.
    pub best_ask: Option<QuotedPrice>,
}

impl QuotePrices {
    fn validate(&self) -> Result<(), DomainError> {
        let day = self.low..=self.high;
        if !day.contains(&self.open) || !day.contains(&self.ltp) {
            return Err(DomainError::PriceOutsideRange);
        }
        for side in [self.best_bid, self.best_ask].into_iter().flatten() {
            if side.quantity.is_zero() {
                return Err(DomainError::EmptyPriceLevel);
            }
        }
        match (self.best_bid, self.best_ask) {
            (Some(bid), Some(ask)) if bid.price > ask.price => Err(DomainError::CrossedBook),
            _ => Ok(()),
        }
    }
}

/// A quote as a provider sends it, before the hub has numbered it and judged its
/// freshness.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuoteUpdate {
    instrument_id: InstrumentId,
    prices: QuotePrices,
    origin: Origin,
}

impl QuoteUpdate {
    pub fn new(
        instrument_id: InstrumentId,
        prices: QuotePrices,
        origin: Origin,
    ) -> Result<Self, DomainError> {
        prices.validate()?;
        origin.ensure_live()?;
        Ok(Self {
            instrument_id,
            prices,
            origin,
        })
    }

    /// Used by the market-data hub. `seq` rises with every quote of the instrument.
    pub fn into_quote(self, seq: u64, freshness: Freshness) -> Result<Quote, DomainError> {
        Ok(Quote {
            instrument_id: self.instrument_id,
            prices: self.prices,
            seq,
            provenance: Provenance::live(self.origin, freshness)?,
        })
    }

    pub const fn instrument_id(&self) -> InstrumentId {
        self.instrument_id
    }

    pub const fn prices(&self) -> &QuotePrices {
        &self.prices
    }

    pub const fn origin(&self) -> &Origin {
        &self.origin
    }
}

/// A numbered quote with a known freshness; the only kind an order may use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quote {
    instrument_id: InstrumentId,
    prices: QuotePrices,
    seq: u64,
    provenance: Provenance,
}

impl Quote {
    pub const fn instrument_id(&self) -> InstrumentId {
        self.instrument_id
    }

    pub const fn prices(&self) -> &QuotePrices {
        &self.prices
    }

    pub const fn seq(&self) -> u64 {
        self.seq
    }

    pub const fn provenance(&self) -> &Provenance {
        &self.provenance
    }
}

#[cfg(test)]
mod tests {
    use super::super::SourceType;
    use super::super::test_support::{origin, price, quantity, quote_prices};
    use super::*;

    fn update(prices: QuotePrices) -> Result<QuoteUpdate, DomainError> {
        let id = InstrumentId::from_uuid(uuid::Uuid::nil());
        QuoteUpdate::new(id, prices, origin(SourceType::SimulatedLive))
    }

    fn level(paise: i64, shares: i64) -> Option<QuotedPrice> {
        Some(QuotedPrice {
            price: price(paise),
            quantity: quantity(shares),
        })
    }

    #[test]
    fn prices_must_lie_within_the_day_range() {
        assert!(update(quote_prices()).is_ok());
        let wrong = [
            QuotePrices {
                ltp: price(10_201),
                ..quote_prices()
            },
            QuotePrices {
                open: price(9_899),
                ..quote_prices()
            },
        ];
        for prices in wrong {
            assert_eq!(update(prices), Err(DomainError::PriceOutsideRange));
        }
    }

    #[test]
    fn a_book_may_be_one_sided_but_not_crossed_or_empty() {
        let book = |best_bid, best_ask| {
            update(QuotePrices {
                best_bid,
                best_ask,
                ..quote_prices()
            })
        };
        assert!(book(level(10_095, 5), None).is_ok());
        assert!(book(None, level(10_105, 5)).is_ok());
        assert!(book(level(10_100, 5), level(10_100, 5)).is_ok());
        assert_eq!(
            book(level(10_105, 5), level(10_100, 5)),
            Err(DomainError::CrossedBook)
        );
        assert_eq!(
            book(level(10_095, 0), None),
            Err(DomainError::EmptyPriceLevel)
        );
        assert_eq!(
            book(None, level(10_105, 0)),
            Err(DomainError::EmptyPriceLevel)
        );
    }

    #[test]
    fn a_quote_needs_a_live_source_and_a_freshness() {
        let id = InstrumentId::from_uuid(uuid::Uuid::nil());
        let historical = origin(SourceType::SyntheticHistorical);
        assert_eq!(
            QuoteUpdate::new(id, quote_prices(), historical),
            Err(DomainError::NotLiveData {
                source_type: SourceType::SyntheticHistorical
            })
        );
        let update = update(quote_prices()).unwrap();
        assert!(
            update
                .clone()
                .into_quote(1, Freshness::NotApplicable)
                .is_err()
        );
        let quote = update.into_quote(7, Freshness::Stale).unwrap();
        assert_eq!(quote.seq(), 7);
        assert_eq!(quote.provenance().freshness(), Freshness::Stale);
        assert!(quote.provenance().is_simulated());
    }
}
