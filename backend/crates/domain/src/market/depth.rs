use super::{Freshness, Origin, Provenance};
use crate::{DomainError, InstrumentId, Price, Quantity};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DepthLevel {
    pub price: Price,
    pub quantity: Quantity,
    /// How many orders make up the quantity.
    pub orders: u32,
}

/// The order book of one listing, best price first on each side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepthBook {
    bids: Vec<DepthLevel>,
    asks: Vec<DepthLevel>,
}

impl DepthBook {
    /// Either side may be empty. Prices on a side must not repeat.
    pub fn new(bids: Vec<DepthLevel>, asks: Vec<DepthLevel>) -> Result<Self, DomainError> {
        if bids.iter().chain(&asks).any(|l| l.quantity.is_zero()) {
            return Err(DomainError::EmptyPriceLevel);
        }
        let ordered = bids.is_sorted_by(|a, b| a.price > b.price)
            && asks.is_sorted_by(|a, b| a.price < b.price);
        if !ordered {
            return Err(DomainError::UnorderedDepth);
        }
        match (bids.first(), asks.first()) {
            (Some(bid), Some(ask)) if bid.price > ask.price => Err(DomainError::CrossedBook),
            _ => Ok(Self { bids, asks }),
        }
    }

    pub fn bids(&self) -> &[DepthLevel] {
        &self.bids
    }

    pub fn asks(&self) -> &[DepthLevel] {
        &self.asks
    }
}

/// An order book as a provider sends it, before the hub has numbered it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepthUpdate {
    instrument_id: InstrumentId,
    book: DepthBook,
    origin: Origin,
}

impl DepthUpdate {
    pub fn new(
        instrument_id: InstrumentId,
        book: DepthBook,
        origin: Origin,
    ) -> Result<Self, DomainError> {
        origin.ensure_live()?;
        Ok(Self {
            instrument_id,
            book,
            origin,
        })
    }

    /// Used by the market-data hub. `seq` rises with every book of the instrument.
    pub fn into_depth(self, seq: u64, freshness: Freshness) -> Result<Depth, DomainError> {
        Ok(Depth {
            instrument_id: self.instrument_id,
            book: self.book,
            seq,
            provenance: Provenance::live(self.origin, freshness)?,
        })
    }

    pub const fn instrument_id(&self) -> InstrumentId {
        self.instrument_id
    }

    pub const fn book(&self) -> &DepthBook {
        &self.book
    }

    pub const fn origin(&self) -> &Origin {
        &self.origin
    }
}

/// A numbered order book with a known freshness.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Depth {
    instrument_id: InstrumentId,
    book: DepthBook,
    seq: u64,
    provenance: Provenance,
}

impl Depth {
    pub const fn instrument_id(&self) -> InstrumentId {
        self.instrument_id
    }

    pub const fn book(&self) -> &DepthBook {
        &self.book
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
    use super::super::test_support::{origin, price, quantity};
    use super::*;

    fn levels(prices: &[i64]) -> Vec<DepthLevel> {
        let level = |&paise: &i64| DepthLevel {
            price: price(paise),
            quantity: quantity(1),
            orders: 1,
        };
        prices.iter().map(level).collect()
    }

    #[test]
    fn levels_are_best_first_and_unique() {
        let book = |bids: &[i64], asks: &[i64]| DepthBook::new(levels(bids), levels(asks));
        assert!(book(&[], &[]).is_ok());
        assert!(book(&[100, 99], &[101, 102]).is_ok());
        for (bids, asks) in [
            (&[99, 100][..], &[][..]),
            (&[100, 100], &[]),
            (&[], &[102, 101]),
            (&[], &[101, 101]),
        ] {
            assert_eq!(book(bids, asks), Err(DomainError::UnorderedDepth));
        }
        assert_eq!(book(&[102], &[101]), Err(DomainError::CrossedBook));
    }

    #[test]
    fn a_level_has_shares() {
        let mut bids = levels(&[100]);
        bids[0].quantity = Quantity::ZERO;
        assert_eq!(
            DepthBook::new(bids, vec![]),
            Err(DomainError::EmptyPriceLevel)
        );
    }

    #[test]
    fn depth_needs_a_live_source_and_a_freshness() {
        let id = InstrumentId::from_uuid(uuid::Uuid::nil());
        let new = |source| {
            let book = DepthBook::new(vec![], vec![]).unwrap();
            DepthUpdate::new(id, book, origin(source))
        };
        assert!(new(SourceType::PaperExecution).is_err());
        let update = new(SourceType::RealLive).unwrap();
        assert!(
            update
                .clone()
                .into_depth(1, Freshness::NotApplicable)
                .is_err()
        );
        let depth = update.into_depth(3, Freshness::Fresh).unwrap();
        assert_eq!(depth.seq(), 3);
        assert!(!depth.provenance().is_simulated());
    }
}
