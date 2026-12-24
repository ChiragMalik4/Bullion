//! What each provider can do **now** (`ARCHITECTURE` §6.5), never what is planned.
//!
//! Capabilities may change while the server runs, for example when a simulator
//! finishes starting, so callers ask again instead of keeping an old answer.

use domain::{Exchange, InstrumentType, Interval, OrderType, ProductType};
use time::Duration;

/// Why something does not work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnavailableReason {
    /// The adapter is only a stub.
    NotImplemented,
    /// The provider is set to `none`.
    Disabled,
    /// The provider works but lacks this.
    NotSupported,
    /// Not ready yet, for example a simulator catching up.
    Starting,
    /// Something it needs is unavailable.
    DependencyUnavailable,
}

/// A provider that is unavailable has no features to list, so a stub cannot claim any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Capability<T> {
    Available(T),
    Unavailable(UnavailableReason),
}

/// Whether a market-data provider supplies real or simulated data. Always declared,
/// even by a stub, because the data-mode policy needs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DataKind {
    Simulated,
    Real,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstrumentCapabilities {
    pub features: Capability<InstrumentFeatures>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstrumentFeatures {
    pub exchanges: Vec<Exchange>,
    pub instrument_types: Vec<InstrumentType>,
    pub incremental_sync: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoricalCapabilities {
    pub data_kind: DataKind,
    pub features: Capability<HistoricalFeatures>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoricalFeatures {
    pub intervals: Vec<IntervalSupport>,
    pub volume: bool,
    /// `None` for a provider without a limit.
    pub rate_limit: Option<RateLimit>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IntervalSupport {
    pub interval: Interval,
    pub max_lookback: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimit {
    pub requests: u32,
    pub per: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveCapabilities {
    pub data_kind: DataKind,
    pub features: Capability<LiveFeatures>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveFeatures {
    /// `None` if the provider has no quote channel.
    pub quotes: Option<QuoteFeatures>,
    /// `None` if the provider has no depth channel.
    pub depth: Option<DepthFeatures>,
    pub snapshots: bool,
    pub update_model: UpdateModel,
    /// `None` for a provider without a limit.
    pub max_subscriptions: Option<u32>,
    /// Zero for real-time and simulated data.
    pub delay_seconds: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuoteFeatures {
    /// Whether quotes include the best bid and ask, which paper trading needs.
    pub best_bid_ask: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DepthFeatures {
    pub levels: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UpdateModel {
    /// One update for every change.
    Tick,
    /// The latest state at a fixed interval.
    SnapshotInterval,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutionCapabilities {
    pub features: Capability<ExecutionFeatures>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutionFeatures {
    pub order_types: Vec<OrderType>,
    pub product_types: Vec<ProductType>,
    pub partial_fills: bool,
    pub model: ExecutionModel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExecutionModel {
    /// The outcome is known when the call returns.
    Synchronous,
    /// The outcome arrives later.
    Asynchronous,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountCapabilities {
    pub features: Capability<AccountFeatures>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountFeatures {
    pub account_kind: AccountKind,
    pub currency: Currency,
    pub max_active_portfolios: u32,
    pub portfolio_reset: bool,
}

/// There is deliberately no kind for real money.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AccountKind {
    Paper,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Currency {
    Inr,
}
