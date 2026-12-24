//! Valid values for unit tests in this crate.

use time::OffsetDateTime;

use super::{Freshness, Origin, ProviderCode, Quote, QuotePrices, QuoteUpdate, SourceType};
use crate::{InstrumentId, Price, Quantity};

pub fn price(paise: i64) -> Price {
    Price::from_paise(paise).unwrap()
}

pub fn quantity(shares: i64) -> Quantity {
    Quantity::new(shares).unwrap()
}

pub fn origin(source_type: SourceType) -> Origin {
    let provider = ProviderCode::new("test-provider").unwrap();
    Origin::new(source_type, provider, 0, OffsetDateTime::UNIX_EPOCH).unwrap()
}

pub fn quote_prices() -> QuotePrices {
    QuotePrices {
        ltp: price(10_100),
        open: price(10_000),
        high: price(10_200),
        low: price(9_900),
        prev_close: price(9_950),
        volume: quantity(5_000),
        last_trade_quantity: quantity(10),
        best_bid: None,
        best_ask: None,
    }
}

pub fn quote(id: u128) -> Quote {
    let id = InstrumentId::from_uuid(uuid::Uuid::from_u128(id));
    QuoteUpdate::new(id, quote_prices(), origin(SourceType::SimulatedLive))
        .unwrap()
        .into_quote(1, Freshness::Fresh)
        .unwrap()
}
