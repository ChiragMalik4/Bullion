//! Canonical market data (`ARCHITECTURE` §6.2). Adapters translate vendor payloads
//! into these types; nothing above the adapters sees anything else.

mod candle;
mod depth;
mod index_value;
mod provenance;
mod quote;
mod session;
mod time_range;

pub use candle::{Candle, CandleSeries, Candles, Interval};
pub use depth::{Depth, DepthBook, DepthLevel, DepthUpdate};
pub use index_value::IndexValue;
pub use provenance::{Freshness, Origin, Provenance, ProviderCode, SourceType};
pub use quote::{Quote, QuotePrices, QuoteUpdate, QuotedPrice};
pub use session::MarketSession;
pub use time_range::TimeRange;

#[cfg(test)]
pub(crate) mod test_support;
