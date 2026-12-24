use std::collections::HashSet;

use async_trait::async_trait;
use domain::{DepthUpdate, InstrumentId, QuoteUpdate};
use futures_core::stream::BoxStream;

use super::ProviderError;
use crate::LiveCapabilities;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Channel {
    Quote,
    Depth,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubscriptionRequest {
    pub instruments: HashSet<InstrumentId>,
    pub channels: HashSet<Channel>,
}

/// The condition of the provider's own feed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProviderStatus {
    Up,
    /// Running, but late or incomplete.
    Degraded,
    Down,
}

/// One message of a live feed. Not yet numbered or judged for freshness: the
/// market-data hub does both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarketEvent {
    Quote(QuoteUpdate),
    Depth(DepthUpdate),
    Status(ProviderStatus),
}

/// The latest state of one instrument, as far as the provider has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarketSnapshot {
    pub quote: Option<QuoteUpdate>,
    pub depth: Option<DepthUpdate>,
}

/// Supplies live quotes and order books.
#[async_trait]
pub trait LiveMarketDataProvider: Send + Sync {
    fn capabilities(&self) -> LiveCapabilities;

    /// Starts a feed. Dropping the stream ends the subscription. A stream that ends by
    /// itself means that the feed is lost.
    async fn subscribe(
        &self,
        request: SubscriptionRequest,
    ) -> Result<BoxStream<'static, MarketEvent>, ProviderError>;

    /// `Unsupported` if the provider has no snapshots.
    async fn snapshot(&self, instrument_id: InstrumentId) -> Result<MarketSnapshot, ProviderError>;
}
